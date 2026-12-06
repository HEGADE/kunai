// The pull-request list: the open pull requests on the repositories this
// machine has checked out, grouped by repository, each with its review state
// as the SERVER reports it (web/src/components/PullRequests.svelte).
//
// The state comes from the server, never from what this view remembers: a
// row that knew about a review only while one window stayed open offered
// "Review" again after a restart, and clicking it spent a fresh quota on a
// review that already existed.

use super::{ReviewsView, Row, ico};
use crate::api::reviews::PullRequest;
use crate::api::wire::{HistoryEntry, Meta};
use crate::theme::{self, Theme};
use gpui::{AnyElement, ClickEvent, Context, FontWeight, IntoElement, SharedString, Window, div, prelude::*, px};

/// What a row says about its review.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    None,
    Running { session: String, started_ms: i64 },
    Ready { session: String, findings: i64 },
    Failed { session: String },
    Stopped { session: String },
    Posted { session: String },
}

/// The row's review state. `optimistic` is the session a click just started,
/// for the seconds before the server's own listing knows about it.
pub fn shown_for(pr: &PullRequest, optimistic: Option<&str>, live: &[Meta]) -> Shown {
    let Some(rev) = &pr.review else {
        return match optimistic {
            Some(id) => Shown::Running { session: id.to_string(), started_ms: 0 },
            None => Shown::None,
        };
    };
    let session = rev.session_id.clone();
    if rev.posted {
        return Shown::Posted { session };
    }
    // A review of an OLDER commit is not this pull request's review any more,
    // so the row offers a fresh reading rather than a stale draft.
    if rev.stale {
        return Shown::None;
    }
    if rev.running {
        let started_ms = live.iter().find(|m| m.id == session).map(|m| m.turn_started_at).unwrap_or(0);
        return Shown::Running { session, started_ms };
    }
    // Stopped, or caught by a restart mid-phase: neither running nor an answer.
    if rev.stopped {
        return Shown::Stopped { session };
    }
    if rev.failed {
        return Shown::Failed { session };
    }
    Shown::Ready { session, findings: rev.findings }
}

/// The repositories worth listing, from the sessions and history this machine
/// already has, most specific claim first (repo, then project, then cwd). A
/// review's own throwaway checkout is not a repository.
pub fn repos(live: &[Meta], history: &[HistoryEntry]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let dirs = live
        .iter()
        .map(|m| [m.repo.as_str(), m.project.as_str(), m.cwd.as_str()])
        .chain(history.iter().map(|h| [h.repo.as_str(), h.project.as_str(), h.cwd.as_str()]));
    for d in dirs {
        let Some(dir) = d.into_iter().find(|p| !p.is_empty()) else { continue };
        let dir = dir.trim_end_matches('/').to_string();
        if dir.is_empty() || out.iter().any(|(p, _)| *p == dir) || is_review_checkout(&dir) {
            continue;
        }
        let label = dir.rsplit('/').next().unwrap_or(&dir).to_string();
        out.push((dir, label));
    }
    out
}

/// `.../worktrees/<repo>/review/<n>`.
fn is_review_checkout(dir: &str) -> bool {
    let parts: Vec<&str> = dir.split('/').collect();
    let n = parts.len();
    n >= 4 && parts[n - 4] == "worktrees" && parts[n - 2] == "review" && !parts[n - 1].is_empty() && !parts[n - 3].is_empty()
}

/// "2h ago" for an RFC 3339 time.
pub fn short_ago(when: &str) -> String {
    let Ok(ts) = when.parse::<jiff::Timestamp>() else { return String::new() };
    let s = (jiff::Timestamp::now().as_second() - ts.as_second()).max(0);
    match s {
        0..60 => "just now".into(),
        60..3600 => format!("{}m ago", s / 60),
        3600..86400 => format!("{}h ago", s / 3600),
        _ => format!("{}d ago", s / 86400),
    }
}

impl ReviewsView {
    pub(super) fn render_list(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let mut body = div().w_full().max_w(px(860.)).mx_auto().px(px(28.)).pt(px(22.)).pb(px(48.)).flex().flex_col();

        match &self.app {
            None => {
                body = body.child(div().text_size(px(13.)).text_color(t.text3).child("Asking whether this machine can review\u{2026}"));
            }
            Some(Err(e)) => {
                body = body.child(div().text_size(px(13.)).text_color(t.del).child(e.clone()));
            }
            Some(Ok(app)) if !app.configured => {
                body = body.child(not_configured(&t));
            }
            Some(Ok(app)) => {
                if !app.error.is_empty() {
                    body = body.child(note(&format!("GitHub refused this machine's App: {}", app.error), &t));
                }
                body = body.child(self.pull_list(&t, cx));
            }
        }
        body = body.child(self.past_reviews(&t, cx));

        div()
            .size_full()
            .flex()
            .flex_col()
            // The header shares the content's column, so the title and the
            // cards below start at the same left edge; only the rule under it
            // runs the full width.
            .child(
                div().flex_none().border_b_1().border_color(t.line).child(
                    div()
                        .w_full()
                        .max_w(px(860.))
                        .mx_auto()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .px(px(28.))
                        .h(px(58.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(div().text_size(px(17.)).font_weight(FontWeight::SEMIBOLD).child("Reviews"))
                                .child(div().text_size(px(12.)).text_color(t.text3).child("Pull requests on the repositories this machine has open")),
                        )
                        .children(self.header_tools(&t, cx)),
                ),
            )
            .child(div().id("reviews-scroll").flex_1().min_w_0().min_h_0().overflow_y_scroll().child(body))
            .into_any_element()
    }

    fn header_tools(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        // The filter earns its place only once the list is long enough.
        if self.rows.len() > 6 {
            out.push(div().w(px(180.)).child(self.filter.clone()).into_any_element());
        }
        let drafts = self.rows.iter().filter(|r| r.pr.draft).count();
        if drafts > 0 {
            let label = format!("{} {drafts} draft{}", if self.show_drafts { "Hide" } else { "Show" }, if drafts > 1 { "s" } else { "" });
            out.push(
                text_button("drafts", label, t)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.show_drafts = !this.show_drafts;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let label = if self.loading { "Reading\u{2026}".to_string() } else { "Read again".to_string() };
        out.push(
            text_button("pulls-reload", label, t)
                .child(ico("arrows-clockwise", 14., t.text3))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    if !this.loading {
                        this.load_list(cx);
                    }
                }))
                .into_any_element(),
        );
        out
    }

    fn pull_list(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let query = self.filter.read(cx).content.trim().to_lowercase();
        let matches: Vec<&Row> = self
            .rows
            .iter()
            .filter(|r| self.show_drafts || !r.pr.draft)
            .filter(|r| {
                query.is_empty()
                    || r.pr.title.to_lowercase().contains(&query)
                    || r.pr.author.to_lowercase().contains(&query)
                    || r.pr.number.to_string().contains(&query)
                    || r.label.to_lowercase().contains(&query)
            })
            .collect();
        let mut list = div().flex().flex_col();
        if let Some(e) = &self.list_error {
            list = list.child(div().mb(px(10.)).font_family(theme::MONO).text_size(px(12.)).text_color(t.del).child(e.clone()));
        }
        if self.rows.is_empty() && !self.loading && self.list_error.is_none() {
            let text = if self.repos.is_empty() {
                "No repositories yet. A repository shows up here once a session has worked in it, because a review reads the real tree at the pull request's head and needs a clone to read it from."
            } else {
                "No open pull requests on these repositories."
            };
            list = list.child(div().text_size(px(13.)).line_height(px(20.)).text_color(t.text3).child(text));
        } else if matches.is_empty() && !self.rows.is_empty() {
            let text = if query.is_empty() { "Only drafts are open here." } else { "No pull request matches that." };
            list = list.child(div().text_size(px(13.)).text_color(t.text3).child(text));
        }
        for (repo, label) in &self.repos {
            let items: Vec<&&Row> = matches.iter().filter(|r| &r.repo == repo).collect();
            if items.is_empty() {
                continue;
            }
            list = list.child(
                div().mt(px(14.)).mb(px(6.)).font_family(theme::MONO).text_size(px(12.)).text_color(t.text2).child(label.clone()),
            );
            let mut group = div().flex().flex_col().rounded(px(12.)).border_1().border_color(t.line).bg(t.box_bg);
            for (i, r) in items.into_iter().enumerate() {
                group = group.child(self.pull_row(r, i > 0, t, cx));
            }
            list = list.child(group);
        }
        div().flex().flex_col().child(section_head("Pull requests", t)).child(list).into_any_element()
    }

    fn pull_row(&self, r: &Row, rule: bool, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let pr = &r.pr;
        let key = r.key();
        let shown = shown_for(pr, self.optimistic.get(&key).map(|s| s.as_str()), &self.live);
        let busy = self.starting.as_deref() == Some(key.as_str());
        let row = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(14.))
            .py(px(10.))
            .when(rule, |d| d.border_t_1().border_color(theme::calm().line))
            .when(busy, |d| d.opacity(0.6))
            .child(div().flex_none().w(px(34.)).font_family(theme::MONO).text_size(px(12.5)).text_color(t.text3).child(format!("#{}", pr.number)))
            .child(
                div()
                    .flex_1().min_w_0()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(pr.title.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_size(px(12.))
                            .text_color(t.text3)
                            .child(pr.author.clone())
                            .child(
                                div()
                                    .flex()
                                    .gap(px(4.))
                                    .font_family(theme::MONO)
                                    .child(div().text_color(t.ok).child(format!("+{}", pr.additions)))
                                    .child(div().text_color(t.del).child(format!("-{}", pr.deletions))),
                            )
                            .when(pr.draft, |d| d.child(badge("draft", t)))
                            .when(pr.from_fork, |d| d.child(badge("fork", t))),
                    ),
            );
        let open = |session: String| {
            cx.listener(move |this: &mut ReviewsView, _: &ClickEvent, window: &mut Window, cx: &mut Context<ReviewsView>| {
                this.open_review(session.clone(), window, cx)
            })
        };
        let id = SharedString::from(format!("pr-{key}"));
        let action = match shown {
            Shown::Running { session, started_ms } => {
                let elapsed = if started_ms > 0 { super::deck::clock(super::now_ms() - started_ms) } else { String::new() };
                state_button(id, t)
                    .text_color(t.run)
                    .child(div().size(px(7.)).rounded_full().bg(t.run))
                    .child("Reviewing")
                    .when(!elapsed.is_empty(), |d| d.child(div().font_family(theme::MONO).child(elapsed)))
                    .on_click(open(session))
            }
            Shown::Ready { session, findings } => {
                let label = if findings > 0 {
                    format!("{findings} finding{} \u{2192}", if findings == 1 { "" } else { "s" })
                } else {
                    "Nothing found \u{2192}".into()
                };
                state_button(id, t).font_weight(FontWeight::MEDIUM).child(label).on_click(open(session))
            }
            Shown::Stopped { session } => state_button(id, t).text_color(t.text2).child("stopped \u{b7} pick it up \u{2192}").on_click(open(session)),
            Shown::Failed { session } => state_button(id, t).text_color(t.del).child("Review did not finish \u{2192}").on_click(open(session)),
            Shown::Posted { session } => state_button(id, t).text_color(t.text2).child("posted").on_click(open(session)),
            Shown::None => {
                let again = pr.reviewed_at.as_deref().filter(|s| !s.is_empty()).map(short_ago);
                let label = if busy {
                    "Starting\u{2026}".to_string()
                } else if let Some(ago) = again {
                    format!("reviewed {ago} \u{b7} Review again")
                } else {
                    "Review".into()
                };
                let (repo, number) = (r.repo.clone(), pr.number);
                state_button(id, t)
                    .when(pr.reviewed_at.is_none(), |d| d.bg(theme::calm().text).text_color(theme::calm().box_bg).border_color(theme::calm().text))
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.start_review(repo.clone(), number, cx)))
            }
        };
        row.child(action)
    }

    /// Every review this machine holds, live or past, whether or not its pull
    /// request is still open: Recent is where somebody looks for a finished one.
    fn past_reviews(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mut seen: Vec<&str> = Vec::new();
        let mut items: Vec<(String, String, bool)> = Vec::new();
        for m in self.live.iter().filter(|m| m.review) {
            seen.push(&m.id);
            items.push((m.id.clone(), m.title.clone(), true));
        }
        for h in self.history.iter().filter(|h| h.review) {
            if !seen.contains(&h.id.as_str()) {
                items.push((h.id.clone(), h.title.clone(), false));
            }
        }
        if items.is_empty() {
            return div().into_any_element();
        }
        let mut group = div().flex().flex_col().rounded(px(12.)).border_1().border_color(t.line).bg(t.box_bg);
        for (i, (id, title, live)) in items.into_iter().enumerate() {
            let session = id.clone();
            group = group.child(
                div()
                    .id(SharedString::from(format!("past-{id}")))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(14.))
                    .py(px(10.))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::calm().canvas))
                    .when(i > 0, |d| d.border_t_1().border_color(theme::calm().line))
                    .child(ico(if live { "circle-fill" } else { "clock-counter-clockwise" }, 12., if live { t.run } else { t.text3 }))
                    .child(
                        div()
                            .flex_1().min_w_0()
                            .min_w_0()
                            .text_size(px(13.5))
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(if title.is_empty() { id.clone() } else { title }),
                    )
                    .child(div().text_size(px(12.)).text_color(t.text3).child("Open \u{2192}"))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.open_review(session.clone(), window, cx))),
            );
        }
        div().mt(px(26.)).flex().flex_col().child(section_head("Reviews on this machine", t)).child(group).into_any_element()
    }
}

/// What to do when this machine has no GitHub App, said plainly. A review
/// posts as a bot through an App rather than as whoever ran kunai, and the
/// App has no webhook: kunai exposes nothing inbound.
fn not_configured(t: &Theme) -> impl IntoElement {
    let step = |n: &str, text: &str| {
        div()
            .flex()
            .gap(px(10.))
            .child(div().flex_none().w(px(18.)).font_family(theme::MONO).text_size(px(12.5)).text_color(t.text3).child(n.to_string()))
            .child(div().flex_1().min_w_0().text_size(px(13.5)).line_height(px(21.)).text_color(t.text2).child(text.to_string()))
    };
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .p(px(20.))
        .rounded(px(14.))
        .border_1()
        .border_color(t.line)
        .bg(t.box_bg)
        .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child("This machine has no GitHub App yet"))
        .child(div().text_size(px(13.5)).line_height(px(21.)).text_color(t.text2).child(
            "Reviews are posted through a GitHub App, so they appear as a bot rather than under your own name. The App needs no webhook: kunai only ever calls GitHub, never the other way round.",
        ))
        .child(step("1", "Register a GitHub App with read access to contents and pull requests, and write access to pull-request reviews."))
        .child(step("2", "Install it on the organisations or repositories you want reviewed. Registering an App and installing it are separate steps, and the second is the one people miss."))
        .child(step("3", "Paste its App ID and private key into Settings > GitHub. kunai checks the pair against GitHub before saving."))
        .child(div().text_size(px(12.5)).text_color(t.text3).child("Then come back here: the open pull requests on your repositories will be listed, each one a click from a review."))
}

fn note(text: &str, t: &Theme) -> impl IntoElement {
    div()
        .mb(px(14.))
        .px(px(12.))
        .py(px(9.))
        .rounded(px(10.))
        .border_1()
        .border_color(t.ask)
        .text_size(px(12.5))
        .text_color(t.text2)
        .child(text.to_string())
}

fn section_head(text: &str, t: &Theme) -> impl IntoElement {
    div()
        .mb(px(4.))
        .font_family(theme::MONO)
        .text_size(px(11.))
        .text_color(t.text3)
        .child(text.to_uppercase())
}

fn badge(text: &str, t: &Theme) -> impl IntoElement {
    div()
        .px(px(6.))
        .rounded(px(5.))
        .border_1()
        .border_color(t.line_strong)
        .font_family(theme::MONO)
        .text_size(px(10.5))
        .text_color(t.text2)
        .child(text.to_string())
}

fn state_button(id: SharedString, t: &Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_none()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(30.))
        .px(px(12.))
        .rounded(px(9.))
        .border_1()
        .border_color(t.line)
        .text_size(px(12.5))
        .cursor_pointer()
        .hover(|s| s.border_color(theme::calm().line_strong))
        .active(|s| s.opacity(crate::ui::motion::press::DIM))
}

pub(super) fn text_button(id: &str, label: String, t: &Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(id.to_string()))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(30.))
        .px(px(10.))
        .rounded(px(9.))
        .text_size(px(12.5))
        .text_color(t.text2)
        .cursor_pointer()
        .hover(|s| s.bg(theme::calm().sunk).text_color(theme::calm().text))
        .active(|s| s.opacity(crate::ui::motion::press::DIM))
        .child(label)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::reviews::PullRequestReview;

    fn pr(review: Option<PullRequestReview>) -> PullRequest {
        PullRequest { number: 7, review, ..Default::default() }
    }

    fn rev() -> PullRequestReview {
        PullRequestReview { session_id: "s".into(), ..Default::default() }
    }

    #[test]
    fn the_row_reads_the_servers_answer() {
        assert_eq!(shown_for(&pr(None), None, &[]), Shown::None);
        assert_eq!(shown_for(&pr(None), Some("x"), &[]), Shown::Running { session: "x".into(), started_ms: 0 });
        assert_eq!(shown_for(&pr(Some(PullRequestReview { findings: 3, ..rev() })), None, &[]), Shown::Ready { session: "s".into(), findings: 3 });
        assert_eq!(shown_for(&pr(Some(PullRequestReview { stopped: true, ..rev() })), None, &[]), Shown::Stopped { session: "s".into() });
        assert_eq!(shown_for(&pr(Some(PullRequestReview { failed: true, ..rev() })), None, &[]), Shown::Failed { session: "s".into() });
        assert_eq!(shown_for(&pr(Some(PullRequestReview { posted: true, stale: true, ..rev() })), None, &[]), Shown::Posted { session: "s".into() });
        // A review of an older commit offers a fresh reading.
        assert_eq!(shown_for(&pr(Some(PullRequestReview { stale: true, findings: 2, ..rev() })), None, &[]), Shown::None);
        let live = vec![Meta { id: "s".into(), turn_started_at: 42, ..Default::default() }];
        assert_eq!(
            shown_for(&pr(Some(PullRequestReview { running: true, ..rev() })), None, &live),
            Shown::Running { session: "s".into(), started_ms: 42 }
        );
    }

    #[test]
    fn repositories_come_from_sessions_and_skip_review_checkouts() {
        let live = vec![
            Meta { cwd: "/home/me/coding".into(), repo: "/home/me/coding/kunai/".into(), ..Default::default() },
            Meta { cwd: "/home/me/.kunai/worktrees/kunai/review/6".into(), ..Default::default() },
        ];
        let history = vec![HistoryEntry { cwd: "/tmp/x".into(), project: "/home/me/other".into(), ..Default::default() }];
        assert_eq!(
            repos(&live, &history),
            vec![("/home/me/coding/kunai".to_string(), "kunai".to_string()), ("/home/me/other".to_string(), "other".to_string())]
        );
    }
}
