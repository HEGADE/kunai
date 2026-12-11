// GitHub: the GitHub App this machine posts pull request reviews as, and
// which account and model a review runs on.
//
// The App is checked against GitHub before anything is saved
// (internal/server/githubverify.go), and the answer has three shapes that need
// three sentences: a pair GitHub refuses is refused here while the fields are
// still on screen; an App installed nowhere saves, with a link to install it;
// an unreachable GitHub saves too and says so. The private key is write-only:
// the server never returns it, so this shows whether one is configured and
// nothing about what it is, and the field is emptied once it is saved. It can
// be pasted or chosen as a file.

use super::look;
use super::rows::{self, Dot, Item};
use super::{SettingsView, fail};
use crate::api::settings::{GitHubAppState, ReviewConfig, req};
use gpui::{AnyElement, Context, PathPromptOptions, Window, div, prelude::*, px};

#[derive(Default)]
pub struct State {
    app: Option<GitHubAppState>,
    checking: bool,
    busy: bool,
    pub(super) error: Option<String>,
    pub(super) show_key: bool,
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

    pub(super) fn save_app(&mut self, cx: &mut Context<Self>) {
        let id = self.text(&self.inputs.app_id, cx).trim().to_string();
        let key = self.text(&self.inputs.app_key, cx).trim().to_string();
        if self.gh.busy || id.is_empty() || key.is_empty() {
            return;
        }
        self.gh.busy = true;
        self.gh.error = None;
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
                    crate::ui::shell::toast::success(cx, "GitHub App saved", None);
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

    /// Reads a .pem the person picked into the key field.
    fn choose_key(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Use this key".into()) });
        cx.spawn(async move |this, cx| {
            let paths = match rx.await {
                Ok(Ok(Some(paths))) => paths,
                // No picker on this system: say so, since pasting still works.
                Ok(Err(e)) => {
                    let _ = this.update(cx, |_, cx| {
                        crate::ui::shell::toast::error(cx, "Could not open the file picker", Some(format!("{e:#}. Paste the key instead.")))
                    });
                    return;
                }
                _ => return,
            };
            let Some(path) = paths.first().cloned() else { return };
            let read = cx.background_spawn(async move { std::fs::read_to_string(&path) }).await;
            let _ = this.update(cx, |this, cx| match read {
                Ok(text) => {
                    Self::set_text(&this.inputs.app_key, text.trim(), cx);
                    cx.notify();
                }
                Err(e) => fail(cx, "Could not read the key", e.into()),
            });
        })
        .detach();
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
            Ok(c) => this.gh.cfg = c,
            Err(e) => {
                fail(cx, "Could not change what reviews run on", e);
                this.load_reviews(cx);
            }
        });
    }

    pub(super) fn render_reviews(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(app) = self.gh.app.clone() else {
            return vec![rows::section("App", None, rows::group().child(rows::row(true).child(rows::no_icon()).child(rows::quiet("Checking with GitHub\u{2026}")))).into_any_element()];
        };
        let busy = self.gh.busy;
        let check = app.check.clone().unwrap_or_default();
        let installed = !check.orgs.is_empty();
        let status = if self.gh.checking {
            rows::quiet("Checking\u{2026}").into_any_element()
        } else if !app.configured {
            rows::status(Dot::Off, "No App yet").into_any_element()
        } else if !app.error.is_empty() {
            rows::status(Dot::Bad, "Not working").into_any_element()
        } else if installed {
            rows::status(Dot::On, "Working").into_any_element()
        } else {
            rows::status(Dot::Warn, "Not installed").into_any_element()
        };
        let mut status_col = rows::col().child(status);
        if app.configured {
            status_col = status_col.child(div().ml_auto().child(if busy {
                rows::idle_link("app-remove", "Remove").into_any_element()
            } else {
                rows::danger_link("app-remove", "Remove", cx.listener(|this, _, _, cx| this.clear_app(cx))).into_any_element()
            }));
        }
        let mut group = rows::group().child(rows::irow(true, "line-check").child(rows::label("Status")).child(status_col));
        if app.configured {
            let name = if check.name.is_empty() { format!("App {}", app.app_id) } else { check.name.clone() };
            group = group.child(rows::irow(false, "line-branch").child(rows::label("App")).child(rows::col().child(rows::value(name))));
            if installed {
                group = group.child(rows::irow(false, "line-user").child(rows::label("Installed on")).child(rows::col().child(rows::value(check.orgs.join(", ")))));
            }
            if !check.install_url.is_empty() && (!installed || check.partial || !check.warning.is_empty()) {
                let url = check.install_url.clone();
                let what = if installed { "Change" } else { "Install it" };
                group = group.child(
                    rows::irow(false, "line-folder")
                        .child(rows::label(if installed { "Repositories" } else { "Installation" }))
                        .child(rows::col().child(rows::value(if check.partial { "Some" } else { "None" })).child(div().ml_auto().child(rows::link("app-install", what, move |_, _, cx| cx.open_url(&url))))),
                );
            }
        }
        let form = !app.configured || self.gh.show_key;
        if form {
            let choose = rows::link("app-key-choose", "Choose file", cx.listener(|this, _, _, cx| this.choose_key(cx))).text_size(px(look::SMALL));
            group = group
                .child(rows::irow(false, "line-key").child(rows::label("App id")).child(rows::col().child(self.col_field(&self.inputs.app_id, window, cx))))
                .child(
                    rows::irow(false, "line-lock")
                        .child(div().flex_1().min_w_0().flex().items_center().gap(px(8.)).child("Private key").child(choose))
                        .child(rows::col().child(self.col_field(&self.inputs.app_key, window, cx))),
                );
        } else {
            group = group.child(
                rows::irow(false, "line-lock")
                    .child(rows::label("Private key"))
                    .child(rows::col().child(rows::value("Saved")).child(div().ml_auto().child(rows::link("app-replace", "Replace", cx.listener(|this, _, window, cx| {
                        this.close_flows(cx);
                        this.gh.show_key = true;
                        Self::focus(&this.inputs.app_id, window, cx);
                        cx.notify();
                    }))))),
            );
        }
        // A refused pair is answered beside the two fields it is about, while
        // they are still there to correct.
        let note = if let Some(e) = self.gh.error.clone().filter(|_| form) {
            rows::bad_note(e)
        } else if !app.error.is_empty() {
            rows::bad_note(app.error.clone())
        } else if !check.warning.is_empty() {
            rows::warn_note(check.warning.clone())
        } else if form {
            let can = !busy && !self.text(&self.inputs.app_id, cx).trim().is_empty() && !self.text(&self.inputs.app_key, cx).trim().is_empty();
            let save = if busy {
                rows::idle_link("app-save", "Checking\u{2026}").into_any_element()
            } else if can {
                rows::link("app-save", if app.configured { "Replace key" } else { "Save and check" }, cx.listener(|this, _, _, cx| this.save_app(cx))).into_any_element()
            } else {
                rows::idle_link("app-save", if app.configured { "Replace key" } else { "Save and check" }).into_any_element()
            };
            let actions = div()
                .flex()
                .gap(px(14.))
                .text_size(px(look::LABEL))
                .when(app.configured, |d| {
                    d.child(rows::cancel("app-key-cancel", cx.listener(|this, _, _, cx| {
                        this.gh.show_key = false;
                        this.gh.error = None;
                        cx.notify();
                    })))
                })
                .child(save);
            rows::note("Reviews post as this bot, not as you.", Some(actions.into_any_element()))
        } else {
            rows::note("Give each machine its own key: a lost laptop then costs one key.", None)
        };
        let mut out = vec![rows::section("App", None, div().flex().flex_col().child(group).child(note)).into_any_element()];

        // What reviews run on: a review arrives when a colleague opens a pull
        // request, so pointing it at another account keeps it out of the
        // window you are working in.
        let stats = self.sel_stats().cloned().unwrap_or_default();
        let first = stats.clis.first().cloned();
        let mut accounts = vec![Item::new("", match &first {
            Some(f) => format!("Default ({f})"),
            None => "Default".into(),
        })];
        accounts.extend(stats.clis.iter().map(|a| Item::new(a.clone(), a.clone())));
        let mut models = vec![Item::new("", "Default")];
        models.extend(MODELS.iter().map(|m| Item::new(*m, model_label(m, &stats.model_versions))));
        let (cli, model) = (self.gh.cfg.cli.clone(), self.gh.cfg.model.clone());
        let cli_label = accounts.iter().find(|i| i.value == cli).map(|i| i.label.clone()).unwrap_or(cli.clone());
        let model_now = models.iter().find(|i| i.value == model).map(|i| i.label.clone()).unwrap_or(model.clone());
        let acc_pick = self.dropdown("review-account", cli_label, accounts, &cli, true, cx, |this, v, cx| this.save_review_cfg(Some(v), None, cx));
        let model_pick = self.dropdown("review-model", model_now, models, &model, true, cx, |this, v, cx| this.save_review_cfg(None, Some(v), cx));
        let group = rows::group()
            .child(rows::irow(true, "line-user").child(rows::label("Account")).child(rows::col().child(acc_pick)))
            .child(rows::irow(false, "line-chip").child(rows::label("Model")).child(rows::col().child(model_pick)));
        out.push(
            rows::section("Reviews run on", None, div().flex().flex_col().child(group).child(rows::note("Another account keeps reviews out of your window.", None)))
                .into_any_element(),
        );
        out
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
