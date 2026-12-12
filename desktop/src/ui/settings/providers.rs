// Providers: a non-Claude model (Codex or Grok) behind the same agent, added
// with no terminal and no config: pick a provider, sign in once in the
// browser, pick a model. A Codex sign-in ends on a callback, finished
// hands-free when the browser is on this machine and pasted back otherwise; a
// Grok sign-in is approved on xAI's own page and kunai hears about it by
// itself, so there is nothing to paste and the row only waits (`approve`).
//
// GLM (z.ai) is the other shape: no sign-in, only an API key pasted into a
// masked field and a model per slot. The server says which kinds take a key
// and what their models and defaults are (/api/providers/kinds), so this
// screen and the web's cannot disagree. Once saved the key never comes back:
// a row says only whether one is set, and editing without retyping keeps it.
//
// The group lists every kind, added or not, so what can be added is visible
// at rest; the flow's rows (providers/flow.rs) open under the kind's row.

mod flow;

use super::look::look;
use super::rows::{self, Dot, Item};
use super::{SettingsView, fail};
use crate::api::settings::{Api, LoginStart, LoginStatus, Provider, ProviderKind, req};
use crate::ui::brand::{self, Brand};
use gpui::{AnyElement, Context, SharedString, Window, div, prelude::*};
use std::collections::HashMap;

/// The slots a keyed provider maps, in the order they are shown.
const SLOTS: [(&str, &str); 3] = [("opus", "Opus slot"), ("sonnet", "Sonnet slot"), ("haiku", "Haiku slot")];

/// A provider kind kunai can sign into. `id` is what its login is started
/// with, `provider_kind` what the server calls a saved one, and `pfx`
/// narrows the model list to its own models.
struct Kind {
    id: &'static str,
    provider_kind: &'static str,
    name: &'static str,
    pfx: &'static [&'static str],
}

const KINDS: [Kind; 2] = [
    Kind { id: "codex", provider_kind: "codex", name: "Codex", pfx: &["gpt", "codex", "o1", "o3", "o4"] },
    Kind { id: "xai", provider_kind: "grok", name: "Grok", pfx: &["grok"] },
];

/// Which kind a flow is about: one signed into (an index of KINDS) or one
/// set up with a key (an index of the server's kinds).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KindRef {
    SignIn(usize),
    Keyed(usize),
}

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
    pub(super) step: Step,
    /// The kind the open flow is about, so its rows open under that kind.
    active: Option<KindRef>,
    picked: Option<usize>,
    login_id: String,
    login_api: Option<Api>,
    url: String,
    /// A sign-in finished on the provider's page (Grok): nothing to paste.
    approve: bool,
    /// The code that page asks for.
    user_code: String,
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

/// The kind a saved provider belongs to. One saved before providers carried
/// a kind has none, so it is known by its name or its model, or it would sit
/// apart from its own kind's row, which would read "Not added" above it.
pub fn kind_of(pr: &Provider) -> String {
    if !pr.kind.is_empty() {
        return pr.kind.clone();
    }
    let model = pr.model().to_lowercase();
    KINDS
        .iter()
        .find(|k| k.name.eq_ignore_ascii_case(pr.name.trim()) || k.pfx.iter().any(|p| model.starts_with(p)))
        .map(|k| k.provider_kind.to_string())
        .unwrap_or_default()
}

/// A provider's outline icon in a Settings row.
fn line_of(b: Brand) -> &'static str {
    match b {
        Brand::Claude => "line-claude",
        Brand::OpenAi => "line-codex",
        Brand::Xai => "line-grok",
        Brand::Zai => "line-glm",
        Brand::Other => "line-chip",
    }
}

impl SettingsView {
    /// The fixture's providers (fixture.rs), as if the machine had answered.
    pub(super) fn seed_providers(&mut self, list: Vec<Provider>, kinds: Vec<ProviderKind>) {
        self.prov.loaded = true;
        self.prov.list = list;
        self.prov.kinds = kinds;
    }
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
        self.prov.active = Some(KindRef::Keyed(ix));
        self.prov.flow_error = None;
        self.prov.step = Step::Key;
        Self::set_text(&self.inputs.provider_key, "", cx);
        self.focus_next = Some(self.inputs.provider_key.clone());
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
        p.active = None;
        p.picked = None;
        p.login_id.clear();
        p.login_api = None;
        p.url.clear();
        p.approve = false;
        p.user_code.clear();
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

    /// A kind is picked and its login starts; the wait row opens under the
    /// kind's row at once, and the sign-in page opens once there is one.
    fn begin_provider(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.prov.busy {
            return;
        }
        let Some(m) = self.sel() else { return };
        let api = m.api.clone();
        self.prov.picked = Some(ix);
        self.prov.active = Some(KindRef::SignIn(ix));
        self.prov.step = Step::Link;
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
                    if !s.url.is_empty() {
                        cx.open_url(&s.url);
                    }
                    this.prov.login_id = s.login_id;
                    this.prov.url = s.url;
                    this.prov.approve = s.approve;
                    this.prov.user_code = s.code;
                    this.prov.login_api = Some(api);
                    this.prov.step = Step::Link;
                }
                Err(e) => {
                    let name = KINDS[ix].name;
                    this.reset_provider_flow(cx);
                    fail(cx, format!("Could not start signing in to {name}"), e);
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
            let Ok(s) = res else { return };
            if epoch != this.prov.epoch || this.prov.step != Step::Link || !s.done {
                return;
            }
            this.prov.login_id.clear(); // consumed on the server
            if !s.error.is_empty() {
                // Declined, expired or cancelled on the provider's page.
                let name = this.prov.picked.map(|i| KINDS[i].name).unwrap_or("the provider");
                this.reset_provider_flow(cx);
                fail(cx, format!("Could not sign in to {name}"), anyhow::anyhow!(s.error));
                return;
            }
            this.enter_model_step(cx);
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


    /// Starts adding a provider: the choice of kinds, inside the group.
    fn start_add_provider(&mut self, cx: &mut Context<Self>) {
        self.close_flows(cx);
        self.prov.step = Step::Type;
        cx.notify();
    }

    /// A kind's row was clicked while nothing of that kind is added: start it.
    pub(super) fn start_kind(&mut self, k: KindRef, cx: &mut Context<Self>) {
        self.close_flows(cx);
        match k {
            KindRef::SignIn(i) => self.begin_provider(i, cx),
            KindRef::Keyed(i) => self.begin_keyed(i, None, cx),
        }
    }

    /// The kinds in the order the group lists them: the sign-in kinds, then
    /// the keyed ones the server offers. (ref, provider kind, name, id)
    pub(super) fn kind_rows(&self) -> Vec<(KindRef, String, String, String)> {
        let mut out: Vec<(KindRef, String, String, String)> =
            KINDS.iter().enumerate().map(|(i, k)| (KindRef::SignIn(i), k.provider_kind.to_string(), k.name.to_string(), k.id.to_string())).collect();
        out.extend(self.prov.kinds.iter().enumerate().map(|(i, k)| (KindRef::Keyed(i), k.id.clone(), k.name.clone(), k.id.clone())));
        out
    }

    pub(super) fn render_providers(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut group = rows::group();
        if !self.prov.loaded {
            group = group.child(rows::row(true).child(rows::no_icon()).child(rows::quiet("Checking\u{2026}")));
        }
        let kinds = self.kind_rows();
        let list = self.prov.list.clone();
        let mut first = true;
        // A provider whose kind is none of the listed ones still gets a row.
        let known: Vec<String> = kinds.iter().map(|k| k.1.clone()).collect();
        let strays: Vec<(usize, Provider)> = list.iter().cloned().enumerate().filter(|(_, pr)| !known.contains(&kind_of(pr))).collect();
        for (kref, kind, name, id) in kinds.iter().cloned() {
            if !self.prov.loaded {
                break;
            }
            let mine: Vec<(usize, Provider)> = list.iter().cloned().enumerate().filter(|(_, pr)| kind_of(pr) == kind).collect();
            let active = self.prov.active == Some(kref) && self.prov.step != Step::Type;
            if mine.is_empty() || (active && self.prov.editing.is_empty()) {
                // A sign-in in flight says so; a key being typed is not yet anything.
                let status = match (active, self.prov.step) {
                    (true, Step::Key) if self.prov.busy => rows::value("Adding\u{2026}"),
                    (true, Step::Key) => rows::quiet("Not added"),
                    (true, _) => rows::value("Signing in\u{2026}"),
                    _ => rows::quiet("Not added"),
                };
                let idle = self.prov.step == Step::Idle;
                let el = rows::row(first)
                    .id(SharedString::from(format!("provider-kind-{id}")))
                    .child(rows::icon_cell(rows::line_icon(line_of(brand_of_kind(&kind, &name, "")))))
                    .child(rows::label(name.clone()))
                    .child(rows::col().child(status))
                    .when(idle && mine.is_empty(), |d| {
                        d.cursor_pointer().hover(|s| s.bg(look().flow_bg)).on_click(cx.listener(move |this, _, _, cx| this.start_kind(kref, cx)))
                    });
                if mine.is_empty() || active {
                    group = group.child(el);
                    first = false;
                }
            }
            for (i, pr) in mine {
                let editing = active && self.prov.editing == pr.name;
                group = group.child(self.provider_row(i, &pr, first, kref, cx));
                first = false;
                if editing {
                    group = group.children(self.provider_flow_rows(window, cx));
                }
            }
            if active && self.prov.editing.is_empty() {
                group = group.children(self.provider_flow_rows(window, cx));
            }
        }
        for (i, pr) in strays {
            group = group.child(self.provider_row(i, &pr, first, KindRef::SignIn(usize::MAX), cx));
            first = false;
        }
        if self.prov.step == Step::Type {
            group = group.children(self.provider_flow_rows(window, cx));
        }
        let mut body = div().flex().flex_col().child(group);
        if let Some(e) = self.prov.error.clone().or(self.prov.flow_error.clone()) {
            body = body.child(rows::bad_note(e));
        } else if let Some(n) = self.provider_note() {
            body = body.child(n);
        }
        let add = (self.prov.step == Step::Idle && self.prov.loaded).then(|| rows::add_action("add-provider", "Add", cx.listener(|this, _, _, cx| this.start_add_provider(cx))));
        rows::section("Other models", add, body).into_any_element()
    }

    /// One added provider: its model in the column; the row's menu edits a
    /// keyed one and removes any.
    fn provider_row(&mut self, i: usize, pr: &Provider, first: bool, kref: KindRef, cx: &mut Context<Self>) -> AnyElement {
        let key = format!("provider-{i}");
        let model = pr.model();
        let keyed = self.prov.kinds.iter().position(|k| k.id == pr.kind);
        let mut entries = Vec::new();
        if keyed.is_some() {
            entries.push(Item::new("edit", if pr.has_token { "Edit" } else { "Add the API key" }));
        }
        let mut remove = Item::new("remove", format!("Remove {}", pr.name)).danger();
        if keyed.is_some() {
            remove = remove.sep();
        }
        entries.push(remove);
        let (name, edit) = (pr.name.clone(), pr.clone());
        let menu = self.row_menu(&key, entries, cx, move |this, v, cx| match v.as_str() {
            "edit" => {
                if let Some(k) = keyed {
                    this.close_flows(cx);
                    this.prov.active = Some(kref);
                    this.begin_keyed(k, Some(&edit), cx);
                }
            }
            "remove" => this.remove_provider(name.clone(), cx),
            _ => {}
        });
        // A keyed provider without its key cannot run, and says so.
        let col = if keyed.is_some() && !pr.has_token {
            rows::col().child(rows::status(Dot::Warn, "No API key"))
        } else {
            rows::col().child(rows::value(if model.is_empty() { "Added".to_string() } else { model.clone() }).text_color(look().text))
        };
        // The row's own menu, offered where it can be seen.
        let open = self.menu.as_deref() == Some(key.as_str());
        let k = key.clone();
        let col = col.child(rows::more(SharedString::from(format!("{key}-more")), open, cx.listener(move |this, _, _, cx| this.toggle_menu(&k, cx))));
        let k = key.clone();
        rows::row(first)
            .id(SharedString::from(key))
            .relative()
            .cursor_pointer()
            .hover(|s| s.bg(look().flow_bg))
            .child(rows::icon_cell(rows::line_icon(line_of(brand_of_kind(&pr.kind, &pr.name, &model)))))
            .child(rows::label(pr.name.clone()))
            .child(col)
            .children(menu)
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_menu(&k, cx)))
            .into_any_element()
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    // A provider saved before kinds existed is still found under its kind.
    #[test]
    fn an_old_provider_is_known_by_its_name_or_model() {
        let p = |name: &str, kind: &str, model: &str| Provider {
            name: name.into(),
            kind: kind.into(),
            models: [("opus".to_string(), model.to_string())].into(),
            ..Default::default()
        };
        assert_eq!(kind_of(&p("Grok", "", "grok-4.5")), "grok");
        assert_eq!(kind_of(&p("Work models", "", "gpt-5.4")), "codex");
        assert_eq!(kind_of(&p("GLM", "glm", "glm-5.4")), "glm");
        assert_eq!(kind_of(&p("Mine", "", "llama-3")), "");
    }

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
