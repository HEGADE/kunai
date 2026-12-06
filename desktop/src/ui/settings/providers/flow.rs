// Adding a provider, as rows inside the Other models group: a row of small
// choices (one per kind), then for a sign-in kind the wait row under its row
// and a Model row, and for a keyed kind (GLM) the key, its Add, and a model
// per slot. Only the presentation lives here, so a new design replaces this
// file alone.

use super::super::SettingsView;
use super::super::rows::{self, Item};
use super::{SLOTS, Step};
use gpui::{AnyElement, ClipboardItem, Context, Div, IntoElement, Window, div, prelude::*};

impl SettingsView {
    fn provider_cancel(&self, id: &'static str, cx: &mut Context<Self>) -> impl IntoElement {
        rows::cancel(id, cx.listener(|this, _, _, cx| {
            this.reset_provider_flow(cx);
            cx.notify();
        }))
    }

    pub(super) fn provider_flow_rows(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = &self.prov;
        match p.step {
            Step::Type => {
                let kinds = self.kind_rows();
                let opts: Vec<(String, String)> = kinds.iter().map(|(_, _, name, id)| (id.clone(), name.clone())).collect();
                let refs: Vec<(&str, &str)> = opts.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
                let pick = self.pick(cx, move |this, v, cx| {
                    if let Some((k, ..)) = kinds.iter().find(|(_, _, _, id)| *id == v) {
                        this.start_kind(*k, cx);
                    }
                });
                vec![rows::flow_row().child(rows::segmented("provider-kind", &refs, "", pick).flex_1()).child(self.provider_cancel("provider-cancel", cx)).into_any_element()]
            }
            Step::Link => {
                let what = if p.busy && p.url.is_empty() {
                    "Preparing the page\u{2026}"
                } else if p.busy {
                    "Signing in\u{2026}"
                } else if p.approve {
                    "Waiting for you to approve"
                } else {
                    "Waiting for browser"
                };
                let url = (!p.url.is_empty()).then(|| p.url.clone());
                let copy = p.url.clone();
                // Approved on the provider's page: nothing comes back to paste,
                // so the field's place holds the code that page asks for.
                let tail = if p.approve {
                    let code = (!p.user_code.is_empty()).then(|| format!("Code {}", p.user_code));
                    div().children(code.map(rows::value)).into_any_element()
                } else {
                    self.field(&self.inputs.provider_code, window, cx).into_any_element()
                };
                vec![
                    rows::wait_row(
                        "provider-wait",
                        what,
                        url,
                        p.copied,
                        tail,
                        cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                            this.prov.copied = true;
                            cx.notify();
                        }),
                        cx.listener(|this, _, _, cx| {
                            this.reset_provider_flow(cx);
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
                ]
            }
            Step::Model | Step::Saving => {
                let saving = p.step == Step::Saving;
                if p.busy && p.models.is_empty() && !saving {
                    return vec![
                        rows::flow_row()
                            .child(rows::spinner("provider-models"))
                            .child(rows::value("Reading the models\u{2026}").flex_1())
                            .child(self.provider_cancel("provider-cancel", cx))
                            .into_any_element(),
                    ];
                }
                if p.models.is_empty() {
                    return vec![
                        rows::flow_row()
                            .child(rows::value("No models reported yet. Try again in a moment.").flex_1())
                            .child(self.provider_cancel("provider-cancel", cx))
                            .into_any_element(),
                    ];
                }
                let entries = p.models.iter().map(|m| Item::new(m.clone(), m.clone())).collect();
                let chosen = p.chosen.clone();
                let can = !chosen.is_empty() && !saving;
                let picker = self.dropdown("provider-model", chosen.clone(), entries, &chosen, !saving, cx, |this, v, _| this.prov.chosen = v);
                vec![
                    rows::field_row("Model", picker).into_any_element(),
                    rows::flow_row()
                        .justify_end()
                        .child(rows::button("provider-add", if saving { "Adding\u{2026}" } else { "Add" }, can, cx.listener(|this, _, _, cx| this.save_provider(cx))))
                        .child(self.provider_cancel("provider-cancel", cx))
                        .into_any_element(),
                ]
            }
            Step::Key => {
                let Some(kind) = p.keyed.and_then(|i| p.kinds.get(i)).cloned() else { return Vec::new() };
                let editing = !p.editing.is_empty();
                let busy = p.busy;
                let typed = !self.text(&self.inputs.provider_key, cx).trim().is_empty();
                let can = !busy && (typed || editing);
                let label = if busy {
                    "Saving\u{2026}".to_string()
                } else if editing {
                    "Save".to_string()
                } else {
                    format!("Add {}", kind.name)
                };
                let mut out = vec![
                    rows::flow_row()
                        .child(self.field(&self.inputs.provider_key, window, cx).flex_1().min_w_0())
                        .child(rows::button("provider-save-key", label, can, cx.listener(|this, _, _, cx| this.save_keyed_provider(cx))))
                        .child(self.provider_cancel("provider-cancel", cx))
                        .into_any_element(),
                ];
                // A model per slot: the CLI decides which slot it spawns
                // under, so each needs one. The kind's defaults are filled in.
                for (slot, name) in SLOTS {
                    let current = self.prov.slots.get(slot).cloned().unwrap_or_default();
                    let entries = kind.models.iter().map(|m| Item::new(m.clone(), m.clone())).collect();
                    let s = slot.to_string();
                    let picker = self.dropdown(&format!("glm-slot-{slot}"), current.clone(), entries, &current, !busy, cx, move |this, v, _| {
                        this.prov.slots.insert(s.clone(), v);
                    });
                    out.push(rows::field_row(name, picker).into_any_element());
                }
                out
            }
            Step::Idle => Vec::new(),
        }
    }

    /// The one line under the group while a flow needs one.
    pub(super) fn provider_note(&self) -> Option<Div> {
        let p = &self.prov;
        match p.step {
            Step::Link if p.approve => Some(rows::note("Approve kunai on the page that opened. This moves on by itself once you have.", None)),
            Step::Link => Some(rows::note("On another computer, paste the address the page ends on.", None)),
            Step::Model => Some(rows::note("Every model slot maps to this one.", None)),
            Step::Key => {
                let kind = p.keyed.and_then(|i| p.kinds.get(i))?;
                let text = if p.editing.is_empty() { "The key stays on this machine and is never shown again." } else { "Leave the key empty to keep the saved one." };
                let url = kind.key_url.clone();
                let open = (!url.is_empty()).then(|| rows::link("provider-key-page", "Get a key", move |_, _, cx| cx.open_url(&url)).into_any_element());
                Some(rows::note(text, open))
            }
            _ => None,
        }
    }
}

