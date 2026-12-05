// Providers: a non-Claude model (Codex, Grok, Kimi) behind the same agent,
// added with no terminal and no config: pick a provider, sign in once in the
// browser, pick a model. The only human step is the authorize page, bridged
// exactly like a Claude account login, and finished hands-free when the
// browser is on this machine.
//
// What kunai does with the login (its own proxy, or the downloaded sidecar) is
// deliberately not said: it is the server's business and has changed before.
//
// GLM (z.ai) is the other shape: no sign-in, only an API key pasted into a
// masked field and a model per slot. The server says which kinds take a key
// and what their models and defaults are (/api/providers/kinds), so this
// screen and the web's cannot disagree. Once saved the key never comes back:
// a row says only that one is set, and editing without retyping keeps it.

use super::{SettingsView, fail};
use super::widgets::{self, Weight, button, card, row};
use crate::api::settings::{Api, LoginStart, LoginStatus, Provider, ProviderKind, req};
use crate::theme;
use crate::ui::brand::{self, Brand};
use gpui::{AnyElement, Context, FontWeight, IntoElement, SharedString, div, prelude::*, px};
use std::collections::HashMap;

/// The slots a keyed provider maps, in the order they are shown.
const SLOTS: [(&str, &str); 3] = [("opus", "Opus slot"), ("sonnet", "Sonnet slot"), ("haiku", "Haiku slot")];

/// A provider kind kunai can sign into; `pfx` narrows the model list to its
/// own models.
struct Kind {
    id: &'static str,
    name: &'static str,
    hint: &'static str,
    pfx: &'static [&'static str],
}

const KINDS: [Kind; 3] = [
    Kind { id: "codex", name: "Codex", hint: "OpenAI / ChatGPT", pfx: &["gpt", "codex", "o1", "o3", "o4"] },
    Kind { id: "xai", name: "Grok", hint: "xAI", pfx: &["grok"] },
    Kind { id: "kimi", name: "Kimi", hint: "Moonshot", pfx: &["kimi", "moonshot"] },
];

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Step {
    #[default]
    Idle,
    Type,
    Link,
    Model,
    Saving,
    /// A keyed provider (GLM): the key and the model per slot.
    Key,
}

#[derive(Default)]
pub struct State {
    list: Vec<Provider>,
    loaded: bool,
    error: Option<String>,
    step: Step,
    picked: Option<usize>,
    login_id: String,
    login_api: Option<Api>,
    url: String,
    busy: bool,
    flow_error: Option<String>,
    models: Vec<String>,
    chosen: String,
    copied: bool,
    epoch: u64,
    polling: bool,
    /// The kinds set up with a pasted key, as the server lists them.
    kinds: Vec<ProviderKind>,
    /// Which of `kinds` the Key step is for.
    keyed: Option<usize>,
    /// The provider being edited; empty when adding one.
    editing: String,
    /// slot -> model for the Key step.
    slots: HashMap<String, String>,
}

/// The mark for a provider row or kind card, by the kind the server names.
fn brand_of_kind(kind: &str, name: &str, model: &str) -> Brand {
    brand::brand_of(name, (!kind.is_empty()).then_some(kind), (!model.is_empty()).then_some(model))
}

/// The slots a keyed provider starts with: its saved mapping over the kind's
/// defaults, so a slot the saved provider never set still has a model.
pub fn slots_for(kind: &ProviderKind, saved: Option<&HashMap<String, String>>) -> HashMap<String, String> {
    let mut out = kind.defaults.clone();
    if let Some(saved) = saved {
        for (slot, model) in saved {
            if !model.is_empty() {
                out.insert(slot.clone(), model.clone());
            }
        }
    }
    out
}

/// A display name nothing else on the machine has, so a second Codex does
/// not collide with the first.
pub fn unique_name(base: &str, taken: &[String]) -> String {
    let taken: Vec<String> = taken.iter().map(|t| t.to_lowercase()).collect();
    if !taken.contains(&base.to_lowercase()) {
        return base.to_string();
    }
    (2..100).map(|i| format!("{base} {i}")).find(|n| !taken.contains(&n.to_lowercase())).unwrap_or_else(|| base.to_string())
}

/// The provider's own models out of everything the proxy serves; all of them
/// when none match, rather than an empty picker.
pub fn models_for(all: Vec<String>, pfx: &[&str]) -> Vec<String> {
    let mine: Vec<String> = all.iter().filter(|m| pfx.iter().any(|p| m.to_lowercase().starts_with(p))).cloned().collect();
    if mine.is_empty() { all } else { mine }
}

impl SettingsView {
    pub(super) fn load_providers(&mut self, cx: &mut Context<Self>) {
        self.call(req::providers(), cx, |this, res: anyhow::Result<Vec<Provider>>, _| {
            this.prov.loaded = true;
            match res {
                Ok(l) => {
                    this.prov.list = l;
                    this.prov.error = None;
                }
                Err(e) => this.prov.error = Some(e.to_string()),
            }
        });
        // An older server has no keyed kinds: the screen offers the sign-in
        // kinds only, rather than a GLM card that cannot be saved.
        self.call(req::provider_kinds(), cx, |this, res: anyhow::Result<Vec<ProviderKind>>, _| {
            this.prov.kinds = res.unwrap_or_default();
        });
    }

    /// The Key step for a keyed kind: a new provider, or `existing` to edit.
    fn begin_keyed(&mut self, ix: usize, existing: Option<&Provider>, cx: &mut Context<Self>) {
        let Some(kind) = self.prov.kinds.get(ix) else { return };
        self.prov.slots = slots_for(kind, existing.map(|p| &p.models));
        self.prov.editing = existing.map(|p| p.name.clone()).unwrap_or_default();
        self.prov.keyed = Some(ix);
        self.prov.flow_error = None;
        self.prov.step = Step::Key;
        Self::set_text(&self.inputs.provider_key, "", cx);
        cx.notify();
    }

    pub(super) fn save_keyed_provider(&mut self, cx: &mut Context<Self>) {
        if self.prov.step != Step::Key || self.prov.busy {
            return;
        }
        let Some(kind) = self.prov.keyed.and_then(|i| self.prov.kinds.get(i)).cloned() else { return };
        let key = self.text(&self.inputs.provider_key, cx).trim().to_string();
        let editing = self.prov.editing.clone();
        if key.is_empty() && editing.is_empty() {
            self.prov.flow_error = Some(format!("Paste the API key from your {} account first.", kind.name));
            return cx.notify();
        }
        let taken: Vec<String> = self.prov.list.iter().map(|p| p.name.clone()).collect();
        let name = if editing.is_empty() { unique_name(&kind.name, &taken) } else { editing.clone() };
        self.prov.busy = true;
        self.prov.flow_error = None;
        let r = req::save_keyed_provider(&name, &kind.id, &key, &self.prov.slots);
        self.call(r, cx, move |this, res: anyhow::Result<serde_json::Value>, cx| match res {
            Ok(_) => {
                this.reset_provider_flow(cx);
                this.load_providers(cx);
                this.reload_stats(cx);
                let title = if editing.is_empty() { format!("{name} added") } else { format!("{name} saved") };
                crate::ui::shell::toast::success(cx, title, Some("The key stays on this machine.".into()));
            }
            Err(e) => {
                this.prov.busy = false;
                this.prov.flow_error = Some(e.to_string());
            }
        });
    }

    pub(super) fn reset_provider_flow(&mut self, cx: &mut Context<Self>) {
        self.prov.epoch += 1;
        if !self.prov.login_id.is_empty()
            && let Some(api) = self.prov.login_api.clone()
        {
            let id = std::mem::take(&mut self.prov.login_id);
            self.spawn(cx, move || api.send(&req::cancel_provider_login(&id)), |_, _, _| {});
        }
        let p = &mut self.prov;
        p.step = Step::Idle;
        p.picked = None;
        p.login_id.clear();
        p.login_api = None;
        p.url.clear();
        p.busy = false;
        p.flow_error = None;
        p.models.clear();
        p.chosen.clear();
        p.copied = false;
        p.keyed = None;
        p.editing.clear();
        p.slots.clear();
        Self::set_text(&self.inputs.provider_code, "", cx);
        // The key is not left sitting in a hidden field.
        Self::set_text(&self.inputs.provider_key, "", cx);
    }

    /// Step 1 -> 2: a kind is picked and its login starts.
    fn begin_provider(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.prov.busy {
            return;
        }
        let Some(m) = self.sel() else { return };
        let api = m.api.clone();
        self.prov.picked = Some(ix);
        self.prov.busy = true;
        self.prov.flow_error = None;
        let epoch = self.prov.epoch;
        let kind = KINDS[ix].id;
        let worker = api.clone();
        self.spawn(cx, move || worker.fetch::<LoginStart>(&req::start_provider_login(kind)), move |this, res, cx| {
            if epoch != this.prov.epoch {
                if let Ok(s) = res {
                    this.spawn(cx, move || api.send(&req::cancel_provider_login(&s.login_id)), |_, _, _| {});
                }
                return;
            }
            this.prov.busy = false;
            match res {
                Ok(s) => {
                    this.prov.login_id = s.login_id;
                    this.prov.url = s.url;
                    this.prov.login_api = Some(api);
                    this.prov.step = Step::Link;
                }
                Err(e) => {
                    this.prov.flow_error = Some(e.to_string());
                    this.prov.step = Step::Type;
                }
            }
        });
    }

    pub(super) fn finish_provider_login(&mut self, cx: &mut Context<Self>) {
        let code = self.text(&self.inputs.provider_code, cx).trim().to_string();
        if self.prov.step != Step::Link || code.is_empty() || self.prov.busy {
            return;
        }
        let Some(api) = self.prov.login_api.clone() else { return };
        self.prov.busy = true;
        self.prov.flow_error = None;
        let (epoch, id) = (self.prov.epoch, self.prov.login_id.clone());
        self.spawn(cx, move || api.send(&req::finish_provider_login(&id, &code)), move |this, res, cx| {
            if epoch != this.prov.epoch {
                return;
            }
            this.prov.busy = false;
            match res {
                Ok(_) => {
                    this.prov.login_id.clear();
                    this.enter_model_step(cx);
                }
                Err(e) => this.prov.flow_error = Some(e.to_string()),
            }
        });
    }

    pub(super) fn poll_provider_login(&mut self, cx: &mut Context<Self>) {
        if self.prov.step != Step::Link || self.prov.login_id.is_empty() || self.prov.polling {
            return;
        }
        let Some(api) = self.prov.login_api.clone() else { return };
        self.prov.polling = true;
        let (epoch, id) = (self.prov.epoch, self.prov.login_id.clone());
        self.spawn(cx, move || api.fetch::<LoginStatus>(&req::provider_login_status(&id)), move |this, res, cx| {
            this.prov.polling = false;
            if epoch == this.prov.epoch && this.prov.step == Step::Link && res.is_ok_and(|s| s.done) {
                this.prov.login_id.clear(); // consumed on the server
                this.enter_model_step(cx);
            }
        });
    }

    fn enter_model_step(&mut self, cx: &mut Context<Self>) {
        self.prov.step = Step::Model;
        self.prov.busy = true;
        let epoch = self.prov.epoch;
        let pfx = self.prov.picked.map(|i| KINDS[i].pfx).unwrap_or(&[]);
        self.call(req::provider_models(), cx, move |this, res: anyhow::Result<Vec<String>>, _| {
            if epoch != this.prov.epoch {
                return;
            }
            this.prov.busy = false;
            this.prov.models = res.map(|all| models_for(all, pfx)).unwrap_or_default();
            this.prov.chosen = this.prov.models.first().cloned().unwrap_or_default();
        });
    }

    fn save_provider(&mut self, cx: &mut Context<Self>) {
        if self.prov.chosen.is_empty() || self.prov.busy {
            return;
        }
        let taken: Vec<String> = self.prov.list.iter().map(|p| p.name.clone()).collect();
        let name = unique_name(self.prov.picked.map(|i| KINDS[i].name).unwrap_or("Provider"), &taken);
        self.prov.busy = true;
        self.prov.flow_error = None;
        self.prov.step = Step::Saving;
        let model = self.prov.chosen.clone();
        self.call(req::save_provider(&name, &model), cx, |this, res: anyhow::Result<serde_json::Value>, cx| match res {
            Ok(_) => {
                this.reset_provider_flow(cx);
                this.load_providers(cx);
                this.reload_stats(cx);
            }
            Err(e) => {
                this.prov.flow_error = Some(e.to_string());
                this.prov.step = Step::Model;
                this.prov.busy = false;
            }
        });
    }

    fn remove_provider(&mut self, name: String, cx: &mut Context<Self>) {
        let title = format!("Could not remove {name}");
        self.call(req::remove_provider(&name), cx, move |this, res: anyhow::Result<serde_json::Value>, cx| match res {
            Ok(_) => {
                this.load_providers(cx);
                this.reload_stats(cx);
            }
            Err(e) => fail(cx, title, e),
        });
    }

    pub(super) fn render_providers(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let p = &self.prov;
        let mut out = div().flex().flex_col().child(
            div().mb(px(14.)).text_size(px(13.5)).line_height(px(20.)).text_color(t.text2).max_w(px(600.)).child(
                "Sign in once and kunai talks to the provider for you. Tools, edits and commands work exactly as they do on Claude; only the model behind them changes.",
            ),
        );
        if let Some(e) = &p.error {
            out = out.child(widgets::bad_text(e.clone()).mb(px(10.)));
        }
        let mut list = card();
        if !p.loaded {
            list = list.child(row(true).child(widgets::sub_text("Checking\u{2026}")));
        }
        for (i, pr) in p.list.iter().enumerate() {
            let name = pr.name.clone();
            let model = pr.model();
            let keyed = p.kinds.iter().position(|k| k.id == pr.kind);
            // A keyed provider says whether its key is there, never what it is.
            let sub = keyed.map(|_| SharedString::from(if pr.has_token { "API key saved" } else { "No API key: edit to add one" }));
            let edit = keyed.map(|k| {
                let pr = pr.clone();
                button(SharedString::from(format!("edit-provider-{i}")), "Edit", Weight::Ghost, true, cx.listener(move |this, _, _, cx| {
                    this.reset_provider_flow(cx);
                    this.begin_keyed(k, Some(&pr), cx);
                }))
            });
            list = list.child(
                row(i == 0)
                    .child(brand::mark(brand_of_kind(&pr.kind, &pr.name, &model), 16.))
                    .child(widgets::label(pr.name.clone(), sub))
                    .when(!model.is_empty(), |d| d.child(widgets::mono_text(model)))
                    .children(edit)
                    .child(button(
                        SharedString::from(format!("remove-provider-{i}")),
                        "Remove",
                        Weight::Danger,
                        true,
                        cx.listener(move |this, _, _, cx| this.remove_provider(name.clone(), cx)),
                    )),
            );
        }
        if p.step == Step::Idle {
            list = list.child(
                row(p.list.is_empty() && p.loaded)
                    .id("add-provider")
                    .cursor_pointer()
                    .hover(|d| d.bg(theme::calm().canvas))
                    .child(div().size(px(22.)).rounded_full().bg(t.sunk).flex().items_center().justify_center().child(widgets::ico("plus", 13., t.text2)))
                    .child(widgets::label(
                        "Add provider",
                        Some(if p.kinds.is_empty() { "Sign in to Codex, Grok or Kimi" } else { "Sign in to Codex, Grok or Kimi, or paste a GLM key" }.into()),
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.prov.step = Step::Type;
                        cx.notify();
                    })),
            );
        }
        out = out.child(list);
        if p.step != Step::Idle {
            out = out.child(self.render_provider_flow(cx));
        }
        out.into_any_element()
    }

    fn render_provider_flow(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let p = &self.prov;
        let name = p.picked.map(|i| KINDS[i].name).unwrap_or("");
        let head = |s: String| div().mb(px(10.)).text_size(px(14.5)).font_weight(FontWeight::SEMIBOLD).child(s);
        let cancel = |enabled: bool, cx: &mut Context<Self>| {
            button("provider-cancel", "Cancel", Weight::Ghost, enabled, cx.listener(|this, _, _, cx| {
                this.reset_provider_flow(cx);
                cx.notify();
            }))
        };
        let mut flow = card().mt(px(14.)).p(px(18.));
        match p.step {
            Step::Type => {
                let mut kinds = div().flex().gap(px(10.));
                for (i, k) in KINDS.iter().enumerate() {
                    let busy = p.busy;
                    kinds = kinds.child(
                        div()
                            .id(SharedString::from(format!("kind-{}", k.id)))
                            .flex_1()
                            .p(px(14.))
                            .rounded(px(10.))
                            .border_1()
                            .border_color(t.line_strong)
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .when(busy && p.picked == Some(i), |d| d.bg(t.sunk))
                            .when(!busy, |d| d.cursor_pointer().hover(|s| s.bg(theme::calm().canvas)))
                            .child(div().mb(px(6.)).child(brand::mark(brand_of_kind(k.id, k.name, ""), 18.)))
                            .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(k.name))
                            .child(widgets::sub_text(k.hint))
                            .on_click(cx.listener(move |this, _, _, cx| this.begin_provider(i, cx))),
                    );
                }
                for (i, k) in p.kinds.iter().enumerate() {
                    let busy = p.busy;
                    kinds = kinds.child(
                        div()
                            .id(SharedString::from(format!("kind-{}", k.id)))
                            .flex_1()
                            .p(px(14.))
                            .rounded(px(10.))
                            .border_1()
                            .border_color(t.line_strong)
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .when(!busy, |d| d.cursor_pointer().hover(|s| s.bg(theme::calm().canvas)))
                            .child(div().mb(px(6.)).child(brand::mark(brand_of_kind(&k.id, &k.name, ""), 18.)))
                            .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(k.name.clone()))
                            .child(widgets::sub_text(k.hint.clone()))
                            .on_click(cx.listener(move |this, _, _, cx| this.begin_keyed(i, None, cx))),
                    );
                }
                flow = flow
                    .child(head("Choose a provider".into()))
                    .child(kinds)
                    .children(p.flow_error.clone().map(|e| widgets::bad_text(e).mt(px(10.))))
                    .child(div().mt(px(14.)).flex().justify_end().child(cancel(true, cx)));
            }
            Step::Link => {
                let can = !p.busy && !self.text(&self.inputs.provider_code, cx).trim().is_empty();
                let (url, url2) = (p.url.clone(), p.url.clone());
                flow = flow
                    .child(head(format!("Sign in to {name}")))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .line_height(px(20.))
                            .text_color(t.text2)
                            .mb(px(8.))
                            .child("Open the sign-in page, authorize the account, then paste the URL it lands on back here."),
                    )
                    .child(widgets::sub_text(
                        "The link opens the provider, not kunai, so credentials never touch it. The page may end on a \"can't reach this site\" error; that is expected. Copy the whole address from the browser bar and paste it below.",
                    ))
                    .child(
                        div()
                            .mt(px(14.))
                            .flex()
                            .gap(px(8.))
                            .child(button("provider-open", "Open the sign-in page", Weight::Solid, !url.is_empty(), move |_, _, cx| cx.open_url(&url)))
                            .child(button(
                                "provider-copy",
                                if p.copied { "Copied" } else { "Copy link" },
                                Weight::Plain,
                                !url2.is_empty(),
                                cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(url2.clone()));
                                    this.prov.copied = true;
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(div().mt(px(16.)).child(widgets::field_label("Paste the callback URL or code")).child(self.inputs.provider_code.clone()))
                    .children(p.flow_error.clone().map(|e| widgets::bad_text(e).mt(px(10.))))
                    .child(div().mt(px(14.)).flex().justify_end().gap(px(8.)).child(cancel(!p.busy, cx)).child(button(
                        "provider-continue",
                        if p.busy { "Signing in\u{2026}" } else { "Continue" },
                        Weight::Solid,
                        can,
                        cx.listener(|this, _, _, cx| this.finish_provider_login(cx)),
                    )));
            }
            Step::Model | Step::Saving => {
                let saving = p.step == Step::Saving;
                flow = flow.child(head(format!("Pick a model for {name}")));
                if p.busy && p.models.is_empty() && !saving {
                    flow = flow.child(widgets::sub_text("Reading the models\u{2026}"));
                } else if p.models.is_empty() {
                    flow = flow.child(widgets::sub_text("No models reported yet. The sign-in may still be settling; cancel and try again in a moment."));
                } else {
                    let items: Vec<(String, String)> = p.models.iter().map(|m| (m.clone(), m.clone())).collect();
                    let chosen = p.chosen.clone();
                    let picker = self.menu_field("provider-model", chosen.clone(), items, &chosen, cx, |this, v, _| this.prov.chosen = v);
                    flow = flow
                        .child(widgets::field_label("Model"))
                        .child(picker)
                        .child(widgets::sub_text("Every in-app model slot maps to this, so any pick runs it.").mt(px(6.)));
                }
                let p = &self.prov;
                let can = !p.chosen.is_empty() && !saving;
                flow = flow
                    .children(p.flow_error.clone().map(|e| widgets::bad_text(e).mt(px(10.))))
                    .child(div().mt(px(14.)).flex().justify_end().gap(px(8.)).child(cancel(!saving, cx)).child(button(
                        "provider-add",
                        if saving { "Adding\u{2026}" } else { "Add provider" },
                        Weight::Solid,
                        can,
                        cx.listener(|this, _, _, cx| this.save_provider(cx)),
                    )));
            }
            Step::Key => {
                let Some(kind) = p.keyed.and_then(|i| p.kinds.get(i)).cloned() else { return flow };
                let editing = p.editing.clone();
                let busy = p.busy;
                let typed = !self.text(&self.inputs.provider_key, cx).trim().is_empty();
                let title = if editing.is_empty() { format!("Add {}", kind.name) } else { format!("Edit {editing}") };
                let key_url = kind.key_url.clone();
                flow = flow
                    .child(
                        div()
                            .mb(px(10.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(brand::mark(brand_of_kind(&kind.id, &kind.name, ""), 18.))
                            .child(div().text_size(px(14.5)).font_weight(FontWeight::SEMIBOLD).child(title)),
                    )
                    .child(div().text_size(px(13.5)).line_height(px(20.)).text_color(t.text2).max_w(px(600.)).child(format!(
                        "The agent talks to {} directly with your API key, so nothing runs in between. The key stays on this machine and is never shown again.",
                        kind.name
                    )))
                    .child(
                        div()
                            .mt(px(16.))
                            .child(widgets::field_label("API key"))
                            .child(self.inputs.provider_key.clone())
                            .child(
                                div()
                                    .mt(px(6.))
                                    .flex()
                                    .gap(px(6.))
                                    .items_center()
                                    .child(widgets::sub_text(if editing.is_empty() {
                                        "From your z.ai account's API keys page.".to_string()
                                    } else {
                                        "Leave it empty to keep the saved key.".to_string()
                                    }))
                                    .when(!key_url.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .id("provider-key-page")
                                                .text_size(px(12.5))
                                                .text_color(t.accent)
                                                .cursor_pointer()
                                                .hover(|s| s.underline())
                                                .child("Open it")
                                                .on_click(move |_, _, cx| cx.open_url(&key_url)),
                                        )
                                    }),
                            ),
                    );
                // One picker per slot, side by side: the CLI decides which
                // slot it spawns under, so each needs a model.
                let mut pickers = div().mt(px(16.)).flex().gap(px(10.));
                for (slot, label) in SLOTS {
                    let current = self.prov.slots.get(slot).cloned().unwrap_or_default();
                    let items: Vec<(String, String)> = kind.models.iter().map(|m| (m.clone(), m.clone())).collect();
                    let s = slot.to_string();
                    let picker = self.menu_field(&format!("glm-slot-{slot}"), current.clone(), items, &current, cx, move |this, v, _| {
                        this.prov.slots.insert(s.clone(), v);
                    });
                    pickers = pickers.child(div().flex_1().min_w_0().child(widgets::field_label(label)).child(picker));
                }
                let can = !busy && (typed || !editing.is_empty());
                flow = flow
                    .child(pickers)
                    .child(widgets::sub_text("A model ending in [1m] has the 1M-token context window; z.ai's defaults are filled in.").mt(px(8.)))
                    .children(self.prov.flow_error.clone().map(|e| widgets::bad_text(e).mt(px(10.))))
                    .child(div().mt(px(14.)).flex().justify_end().gap(px(8.)).child(cancel(!busy, cx)).child(button(
                        "provider-save-key",
                        if busy { "Saving\u{2026}" } else if editing.is_empty() { "Add provider" } else { "Save" },
                        Weight::Solid,
                        can,
                        cx.listener(|this, _, _, cx| this.save_keyed_provider(cx)),
                    )));
            }
            Step::Idle => {}
        }
        flow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_do_not_collide() {
        assert_eq!(unique_name("Codex", &[]), "Codex");
        assert_eq!(unique_name("Codex", &["codex".into()]), "Codex 2");
        assert_eq!(unique_name("Codex", &["Codex".into(), "Codex 2".into()]), "Codex 3");
    }

    // Editing keeps what was saved and fills any slot it never set from the
    // kind's defaults, so every slot has a model.
    #[test]
    fn slots_start_from_the_saved_mapping_over_the_defaults() {
        let kind = ProviderKind {
            id: "glm".into(),
            defaults: [("opus", "glm-5.4[1m]"), ("sonnet", "glm-5.4[1m]"), ("haiku", "glm-5.3-flash[1m]")]
                .into_iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
            ..Default::default()
        };
        assert_eq!(slots_for(&kind, None)["haiku"], "glm-5.3-flash[1m]");
        let saved: HashMap<String, String> = [("opus".to_string(), "glm-5.4".to_string()), ("haiku".to_string(), String::new())].into();
        let s = slots_for(&kind, Some(&saved));
        assert_eq!((s["opus"].as_str(), s["sonnet"].as_str(), s["haiku"].as_str()), ("glm-5.4", "glm-5.4[1m]", "glm-5.3-flash[1m]"));
    }

    #[test]
    fn models_narrow_to_the_provider() {
        let all = vec!["gpt-5.4".to_string(), "grok-4.5".into(), "o3".into()];
        assert_eq!(models_for(all.clone(), &["grok"]), vec!["grok-4.5".to_string()]);
        assert_eq!(models_for(all.clone(), &["gpt", "o3"]), vec!["gpt-5.4".to_string(), "o3".into()]);
        assert_eq!(models_for(all.clone(), &["kimi"]), all);
    }
}
