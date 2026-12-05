// Adding a provider, step by step: choose a kind, sign in (or paste a key for
// a keyed kind like GLM), pick a model. Drawn as a flow under the list, set
// off by its left rule, so the page stays one surface while it is open.

use super::super::SettingsView;
use super::super::widgets::{self, Weight, button};
use super::{KINDS, SLOTS, Step, brand_of_kind};
use crate::theme;
use crate::ui::brand;
use gpui::{Context, FontWeight, IntoElement, SharedString, div, prelude::*, px};

impl SettingsView {
    pub(super) fn render_provider_flow(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let p = &self.prov;
        let name = p.picked.map(|i| KINDS[i].name).unwrap_or("");
        let cancel = |enabled: bool, cx: &mut Context<Self>| {
            button("provider-cancel", "Cancel", Weight::Ghost, enabled, cx.listener(|this, _, _, cx| {
                this.reset_provider_flow(cx);
                cx.notify();
            }))
        };
        let mut flow = widgets::flow();
        match p.step {
            Step::Type => {
                // The kinds as quiet choices on one line: a mark, a name, who
                // makes it. Picking one is the step's only action.
                let mut kinds = div().flex().flex_wrap().gap(px(8.));
                let busy = p.busy;
                let choice = |id: String, mark: brand::Brand, title: String, hint: String, on: bool| {
                    div()
                        .id(SharedString::from(format!("kind-{id}")))
                        .min_w(px(150.))
                        .flex_1()
                        .px(px(12.))
                        .py(px(10.))
                        .rounded(px(10.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .bg(if on { t.sunk } else { t.box_bg })
                        .border_1()
                        .border_color(t.line)
                        .when(!busy, |d| d.cursor_pointer().hover(|s| s.bg(theme::calm().sunk)))
                        .child(brand::mark(mark, 18.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).child(title))
                                .child(div().text_size(px(12.)).text_color(t.text3).child(hint)),
                        )
                };
                for (i, k) in KINDS.iter().enumerate() {
                    let on = busy && p.picked == Some(i);
                    kinds = kinds.child(
                        choice(k.id.into(), brand_of_kind(k.id, k.name, ""), k.name.into(), k.hint.into(), on)
                            .on_click(cx.listener(move |this, _, _, cx| this.begin_provider(i, cx))),
                    );
                }
                for (i, k) in p.kinds.iter().enumerate() {
                    kinds = kinds.child(
                        choice(k.id.clone(), brand_of_kind(&k.id, &k.name, ""), k.name.clone(), k.hint.clone(), false)
                            .on_click(cx.listener(move |this, _, _, cx| this.begin_keyed(i, None, cx))),
                    );
                }
                flow = flow
                    .child(widgets::flow_head("Choose a provider", None))
                    .child(kinds)
                    .children(p.flow_error.clone().map(|e| widgets::bad_text(e).mt(px(10.))))
                    .child(widgets::actions().child(cancel(true, cx)));
            }
            Step::Link => {
                let can = !p.busy && !self.text(&self.inputs.provider_code, cx).trim().is_empty();
                let (url, url2) = (p.url.clone(), p.url.clone());
                flow = flow
                    .child(widgets::flow_head(format!("Sign in to {name}"), None))
                    .child(widgets::lead("Open the sign-in page, authorize the account, then paste the URL it lands on back here."))
                    .child(widgets::sub_text(
                        "The link opens the provider, not kunai, so credentials never touch it. The page may end on a \"can't reach this site\" error; that is expected. Copy the whole address from the browser bar and paste it below.",
                    ).max_w(px(600.)))
                    .child(
                        widgets::actions()
                            .child(button("provider-open", "Open the sign-in page", Weight::Plain, !url.is_empty(), move |_, _, cx| cx.open_url(&url)))
                            .child(button(
                                "provider-copy",
                                if p.copied { "Copied" } else { "Copy link" },
                                Weight::Ghost,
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
                    .child(
                        widgets::actions()
                            .child(button(
                                "provider-continue",
                                if p.busy { "Signing in\u{2026}" } else { "Continue" },
                                Weight::Solid,
                                can,
                                cx.listener(|this, _, _, cx| this.finish_provider_login(cx)),
                            ))
                            .child(cancel(!p.busy, cx)),
                    );
            }
            Step::Model | Step::Saving => {
                let saving = p.step == Step::Saving;
                flow = flow.child(widgets::flow_head(format!("Pick a model for {name}"), None));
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
                        .child(div().max_w(px(360.)).child(picker))
                        .child(widgets::sub_text("Every in-app model slot maps to this, so any pick runs it.").mt(px(6.)));
                }
                let p = &self.prov;
                let can = !p.chosen.is_empty() && !saving;
                flow = flow.children(p.flow_error.clone().map(|e| widgets::bad_text(e).mt(px(10.)))).child(
                    widgets::actions()
                        .child(button(
                            "provider-add",
                            if saving { "Adding\u{2026}" } else { "Add provider" },
                            Weight::Solid,
                            can,
                            cx.listener(|this, _, _, cx| this.save_provider(cx)),
                        ))
                        .child(cancel(!saving, cx)),
                );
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
                            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(title)),
                    )
                    .child(widgets::lead(format!(
                        "The agent talks to {} directly with your API key, so nothing runs in between. The key stays on this machine and is never shown again.",
                        kind.name
                    )))
                    .child(
                        div()
                            .mt(px(8.))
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
                    .child(
                        widgets::actions()
                            .child(button(
                                "provider-save-key",
                                if busy {
                                    "Saving\u{2026}"
                                } else if editing.is_empty() {
                                    "Add provider"
                                } else {
                                    "Save"
                                },
                                Weight::Solid,
                                can,
                                cx.listener(|this, _, _, cx| this.save_keyed_provider(cx)),
                            ))
                            .child(cancel(!busy, cx)),
                    );
            }
            Step::Idle => {}
        }
        flow
    }
}
