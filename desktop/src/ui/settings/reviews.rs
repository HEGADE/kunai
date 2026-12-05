// Reviews: the GitHub App this machine posts pull request reviews as, and
// which account and model a review runs on.
//
// The App is checked against GitHub before anything is saved
// (internal/server/githubverify.go), and the answer has three shapes that need
// three sentences: a pair GitHub refuses is refused here while the fields are
// still on screen; an App installed nowhere saves, with a link to install it;
// an unreachable GitHub saves too and says so. The private key is write-only:
// the server never returns it, so this shows whether one is configured and
// nothing about what it is, and the field is emptied once it is saved.
//
// The web also keeps "your handle" (who asked for a review) here; it lives in
// the browser, and nothing in this app reads it yet, so it is not offered.

use super::{SettingsView, fail};
use super::widgets::{self, Dot, Weight, button, card, dot, row};
use crate::api::settings::{GitHubAppState, ReviewConfig, req};
use crate::theme;
use gpui::{AnyElement, Context, FontWeight, IntoElement, div, prelude::*, px};

#[derive(Default)]
pub struct State {
    app: Option<GitHubAppState>,
    checking: bool,
    busy: bool,
    error: Option<String>,
    saved: bool,
    show_key: bool,
    cfg: ReviewConfig,
}

const MODELS: [&str; 4] = ["opus", "sonnet", "haiku", "fable"];

/// "opus" -> "Opus 5.5" with the version the machine reports, else "Opus".
pub fn model_label(id: &str, versions: &std::collections::HashMap<String, String>) -> String {
    let mut cap = id.to_string();
    if let Some(f) = cap.get_mut(0..1) {
        f.make_ascii_uppercase();
    }
    match versions.get(id) {
        Some(v) if !v.is_empty() => format!("{cap} {v}"),
        _ => cap,
    }
}

impl SettingsView {
    pub(super) fn load_reviews(&mut self, cx: &mut Context<Self>) {
        self.gh.checking = true;
        self.call(req::github_app(true), cx, |this, res: anyhow::Result<GitHubAppState>, _| {
            this.gh.checking = false;
            this.gh.app = Some(res.unwrap_or_default());
        });
        self.call(req::review_config(), cx, |this, res: anyhow::Result<ReviewConfig>, _| this.gh.cfg = res.unwrap_or_default());
    }

    fn save_app(&mut self, cx: &mut Context<Self>) {
        let id = self.text(&self.inputs.app_id, cx).trim().to_string();
        let key = self.text(&self.inputs.app_key, cx).trim().to_string();
        if self.gh.busy || id.is_empty() || key.is_empty() {
            return;
        }
        self.gh.busy = true;
        self.gh.error = None;
        self.gh.saved = false;
        self.call(req::set_github_app(&id, &key), cx, |this, res: anyhow::Result<GitHubAppState>, cx| {
            this.gh.busy = false;
            match res {
                Ok(s) => {
                    this.gh.app = Some(s);
                    // No reason to keep a private key in a text box, and
                    // leaving it there invites a screenshot.
                    Self::set_text(&this.inputs.app_id, "", cx);
                    Self::set_text(&this.inputs.app_key, "", cx);
                    this.gh.show_key = false;
                    this.gh.saved = true;
                }
                Err(e) => this.gh.error = Some(e.to_string()),
            }
        });
    }

    fn clear_app(&mut self, cx: &mut Context<Self>) {
        self.gh.busy = true;
        self.gh.error = None;
        self.call(req::clear_github_app(), cx, |this, res: anyhow::Result<GitHubAppState>, cx| {
            this.gh.busy = false;
            match res {
                Ok(s) => this.gh.app = Some(s),
                Err(e) => fail(cx, "Could not remove the App", e),
            }
        });
    }

    fn save_review_cfg(&mut self, cli: Option<String>, model: Option<String>, cx: &mut Context<Self>) {
        if let Some(c) = cli {
            self.gh.cfg.cli = c;
        }
        if let Some(m) = model {
            self.gh.cfg.model = m;
        }
        let (cli, model) = (self.gh.cfg.cli.clone(), self.gh.cfg.model.clone());
        self.call(req::set_review_config(&cli, &model), cx, |this, res: anyhow::Result<ReviewConfig>, cx| match res {
            Ok(c) => {
                this.gh.cfg = c;
                this.gh.saved = true;
            }
            Err(e) => {
                fail(cx, "Could not change what reviews run on", e);
                this.load_reviews(cx);
            }
        });
    }

    pub(super) fn render_reviews(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let g = &self.gh;
        let Some(app) = g.app.clone() else {
            return widgets::sub_text("Checking with GitHub\u{2026}").into_any_element();
        };
        let busy = g.busy;
        let mut c = card();
        if app.configured {
            let check = app.check.clone().unwrap_or_default();
            let installed = !check.orgs.is_empty();
            let (d, name) = if g.checking {
                (Dot::Checking, "Checking with GitHub\u{2026}")
            } else if !app.error.is_empty() {
                (Dot::Bad, "Not working")
            } else if installed {
                (Dot::On, "Working")
            } else {
                (Dot::Warn, "Not finished")
            };
            let sub = if !app.error.is_empty() {
                Some(widgets::bad_text(app.error.clone()))
            } else if installed {
                let mut s = String::new();
                if !check.name.is_empty() {
                    s.push_str(&format!("{} \u{b7} ", check.name));
                }
                s.push_str(&format!("installed on {}", check.orgs.join(", ")));
                if !app.app_id.is_empty() {
                    s.push_str(&format!(" \u{b7} App {}", app.app_id));
                }
                Some(widgets::sub_text(s))
            } else if !app.app_id.is_empty() {
                Some(widgets::sub_text(format!("App {}", app.app_id)))
            } else {
                None
            };
            c = c.child(
                row(true)
                    .child(dot(d))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(name))
                            .children(sub),
                    )
                    .child(button("app-remove", "Remove", Weight::Danger, !busy, cx.listener(|this, _, _, cx| this.clear_app(cx)))),
            );
            if !check.warning.is_empty() || check.partial {
                let text = if !check.warning.is_empty() {
                    check.warning.clone()
                } else {
                    "This App covers only selected repositories on at least one organisation. A repository that was not ticked will refuse, even though everything here looks right.".into()
                };
                let url = check.install_url.clone();
                c = c.child(
                    row(false)
                        .child(dot(Dot::Warn))
                        .child(div().flex_1().min_w_0().child(widgets::warn_text(text)))
                        .when(!url.is_empty(), |d| {
                            d.child(button(
                                "app-install",
                                if check.warning.is_empty() { "Change" } else { "Install it" },
                                Weight::Plain,
                                true,
                                move |_, _, cx| cx.open_url(&url),
                            ))
                        }),
                );
            }
        } else {
            c = c.child(
                row(true)
                    .child(dot(Dot::Off))
                    .child(widgets::label("No App yet", Some("Reviews cannot be posted until this machine has one.".into()))),
            );
        }

        if !app.configured || g.show_key {
            let can = !busy && !self.text(&self.inputs.app_id, cx).trim().is_empty() && !self.text(&self.inputs.app_key, cx).trim().is_empty();
            c = c.child(
                div()
                    .px(px(16.))
                    .py(px(14.))
                    .border_t_1()
                    .border_color(t.line)
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(div().child(widgets::field_label("App id")).child(div().w(px(220.)).child(self.inputs.app_id.clone())))
                    .child(
                        div()
                            .child(widgets::field_label("Private key"))
                            .child(self.inputs.app_key.clone())
                            .child(widgets::sub_text("Paste the whole .pem file, BEGIN and END lines included.").mt(px(6.))),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(button(
                                "app-save",
                                if busy {
                                    "Checking with GitHub\u{2026}"
                                } else if app.configured {
                                    "Replace key"
                                } else {
                                    "Save and check"
                                },
                                Weight::Solid,
                                can,
                                cx.listener(|this, _, _, cx| this.save_app(cx)),
                            ))
                            .when(app.configured, |d| {
                                d.child(button("app-key-cancel", "Cancel", Weight::Ghost, true, cx.listener(|this, _, _, cx| {
                                    this.gh.show_key = false;
                                    this.gh.error = None;
                                    cx.notify();
                                })))
                            }),
                    )
                    // A refused pair is answered beside the two fields it is
                    // about, while they are still there to correct.
                    .children(self.gh.error.clone().map(widgets::bad_text)),
            );
        } else {
            c = c.child(
                row(false)
                    .child(widgets::label(
                        "Private key",
                        Some("Give each machine its own. An App holds several and revokes them one at a time, so a lost laptop costs one key rather than a redistribution.".into()),
                    ))
                    .child(button("app-replace", "Replace", Weight::Plain, true, cx.listener(|this, _, window, cx| {
                        this.gh.show_key = true;
                        this.inputs.app_id.update(cx, |i, cx| i.focus(window, cx));
                        cx.notify();
                    }))),
            );
        }

        let mut out = div().flex().flex_col().child(c);
        if app.configured {
            let stats = self.sel_stats().cloned().unwrap_or_default();
            let accounts = stats.clis.clone();
            let first = accounts.first().cloned();
            let mut acc_items = vec![(String::new(), match &first {
                Some(f) => format!("Default ({f})"),
                None => "Default".into(),
            })];
            acc_items.extend(accounts.iter().map(|a| (a.clone(), a.clone())));
            let mut model_items = vec![(String::new(), "Default".to_string())];
            model_items.extend(MODELS.iter().map(|m| (m.to_string(), model_label(m, &stats.model_versions))));
            let cli = self.gh.cfg.cli.clone();
            let model = self.gh.cfg.model.clone();
            let cli_label = acc_items.iter().find(|(v, _)| *v == cli).map(|(_, l)| l.clone()).unwrap_or(cli.clone());
            let model_label_now = model_items.iter().find(|(v, _)| *v == model).map(|(_, l)| l.clone()).unwrap_or(model.clone());
            let acc_picker = self.menu_field("review-account", cli_label, acc_items, &cli, cx, |this, v, cx| this.save_review_cfg(Some(v), None, cx));
            let model_picker = self.menu_field("review-model", model_label_now, model_items, &model, cx, |this, v, cx| this.save_review_cfg(None, Some(v), cx));
            out = out
                .child(widgets::subhead("Reviews run on"))
                .child(widgets::sub_text(
                    "A review is long and arrives when a colleague opens a pull request, not when you are ready for it. Point it at a second account or a provider and it can never spend the window you are working in.",
                ).max_w(px(600.)))
                .child(
                    div()
                        .mt(px(12.))
                        .flex()
                        .gap(px(12.))
                        .child(div().flex_1().child(widgets::field_label("Account")).child(acc_picker))
                        .child(div().flex_1().child(widgets::field_label("Model")).child(model_picker)),
                );
        } else {
            out = out.child(widgets::note(
                "Reviews post as a bot rather than under your own account, which is what the App is for. Register one with pull requests read and write, contents read and metadata read, and leave webhooks off: kunai only ever calls out. Both fields are checked against GitHub before they are saved, so a mismatched pair is refused here rather than at your first review.",
            ));
        }
        if self.gh.saved {
            out = out.child(div().mt(px(10.)).text_size(px(12.5)).text_color(t.ok).child("Saved"));
        }
        out.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_labels_carry_the_machines_version() {
        let mut v = std::collections::HashMap::new();
        v.insert("opus".to_string(), "5.5".to_string());
        assert_eq!(model_label("opus", &v), "Opus 5.5");
        assert_eq!(model_label("fable", &v), "Fable");
    }
}
