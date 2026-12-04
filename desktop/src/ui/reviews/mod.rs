// The Reviews screen: pull requests to review and the reviews kunai has made
// (the web's Home pull-request card, ReviewView.svelte and
// web/src/components/review/*, over /api/github/* and
// /api/sessions/{id}/review*). The shell renders it as a screen.
//
// Contract with the shell (do not change the signatures without changing the
// shell): `ReviewsView::new(client, cx)` builds it, the shell calls `refresh`
// each time the screen is opened, and the view emits `ReviewsEvent` for what
// the shell has to do.
//
//   list       the pull requests per repository, and the reviews on this machine
//   workspace  one review: the running screen, or the three-column workspace
//   deck       the pure arithmetic of what gets posted (unit-tested)
//   textbox    the filter and the finding editor's text fields

pub mod deck;
mod list;
pub mod textbox;
mod workspace;

use crate::api::Client;
use crate::api::reviews::{GitHubAppState, PullRequest};
use crate::api::wire::{HistoryEntry, Meta};
use crate::assets::icon;
use crate::theme;
use gpui::{
    Context, Entity, EventEmitter, FocusHandle, FontWeight, Hsla, IntoElement, Render, SharedString, Task, Window, deferred,
    div, prelude::*, px, svg,
};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use textbox::{TextBox, TextBoxEvent};
use workspace::Workspace;

pub enum ReviewsEvent {
    /// Open this session's conversation (a review is an ordinary session).
    OpenSession(String),
}

/// One pull request with the repository it was listed under.
pub(crate) struct Row {
    repo: String,
    label: String,
    pr: PullRequest,
}

impl Row {
    fn key(&self) -> String {
        format!("{}#{}", self.repo, self.pr.number)
    }
}

/// A failed action is a toast at the top centre, never a line at the end of
/// a scrolling column: the actions here are at the bottom and the top, and
/// an error is the answer to something somebody asked for.
struct Toast {
    error: bool,
    title: String,
    detail: String,
    at: Instant,
}

pub struct ReviewsView {
    client: Client,
    focus: FocusHandle,
    app: Option<Result<GitHubAppState, String>>,
    live: Vec<Meta>,
    history: Vec<HistoryEntry>,
    repos: Vec<(String, String)>,
    rows: Vec<Row>,
    list_error: Option<String>,
    loading: bool,
    show_drafts: bool,
    filter: Entity<TextBox>,
    /// The session a click just started, by row key, until the server's own
    /// listing knows about it.
    optimistic: HashMap<String, String>,
    /// Which row is being started, so one click cannot start two reviews.
    starting: Option<String>,
    ws: Option<Workspace>,
    toast: Option<Toast>,
    _list: Option<Task<()>>,
    _follow: Option<Task<()>>,
    _toast: Option<Task<()>>,
}

impl EventEmitter<ReviewsEvent> for ReviewsView {}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub(crate) fn ico(name: &str, size: f32, color: impl Into<Hsla>) -> impl IntoElement {
    svg().path(icon(name)).size(px(size)).flex_none().text_color(color)
}

impl ReviewsView {
    pub fn new(client: Client, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| TextBox::new("Filter", false, cx).with_size(12.5));
        cx.subscribe(&filter, |_, _, _: &TextBoxEvent, cx| cx.notify()).detach();
        Self {
            client,
            focus: cx.focus_handle(),
            app: None,
            live: Vec::new(),
            history: Vec::new(),
            repos: Vec::new(),
            rows: Vec::new(),
            list_error: None,
            loading: false,
            show_drafts: false,
            filter,
            optimistic: HashMap::new(),
            starting: None,
            ws: None,
            toast: None,
            _list: None,
            _follow: None,
            _toast: None,
        }
    }

    /// Called by the shell whenever the screen is shown: back to the list,
    /// read afresh.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.ws = None;
        self.load_list(cx);
    }

    /// Opens one review directly (the shell may route a review session here).
    pub fn open(&mut self, session: String, window: &mut Window, cx: &mut Context<Self>) {
        self.open_review(session, window, cx);
    }

    fn toast(&mut self, error: bool, title: impl Into<String>, detail: impl Into<String>, cx: &mut Context<Self>) {
        self.toast = Some(Toast { error, title: title.into(), detail: detail.into(), at: Instant::now() });
        cx.notify();
        // An error waits to be closed (it usually says what to do next);
        // anything else goes on its own.
        if !error {
            self._toast = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                let _ = this.update(cx, |this, cx| {
                    if this.toast.as_ref().is_some_and(|t| !t.error && t.at.elapsed() >= Duration::from_secs(5)) {
                        this.toast = None;
                        cx.notify();
                    }
                });
            }));
        }
    }

    fn load_list(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self.loading = true;
        cx.notify();
        self._list = Some(cx.spawn(async move |this, cx| {
            let c = client.clone();
            let (app, live, history) = cx
                .background_spawn(async move {
                    let app = c.github_app().map_err(|e| format!("{e:#}"));
                    (app, c.sessions().unwrap_or_default(), c.history(300).unwrap_or_default())
                })
                .await;
            let repos = list::repos(&live, &history);
            let configured = app.as_ref().is_ok_and(|a| a.configured);
            let _ = this.update(cx, |this, cx| {
                this.app = Some(app);
                this.live = live;
                this.history = history;
                this.repos = repos.clone();
                if !configured {
                    this.rows.clear();
                    this.loading = false;
                }
                cx.notify();
            });
            if !configured {
                return;
            }
            // Every repository at once, and one that fails is simply absent:
            // one repository without the App installed must not hide the
            // pull requests on the others.
            let jobs = repos.iter().map(|(dir, label)| {
                let (c, dir, label) = (client.clone(), dir.clone(), label.clone());
                cx.background_spawn(async move { (dir.clone(), label, c.pull_requests(&dir).map_err(|e| format!("{e:#}"))) })
            });
            let got = futures::future::join_all(jobs).await;
            let _ = this.update(cx, |this, cx| {
                let mut rows = Vec::new();
                let mut first_err = None;
                let failures = got.iter().filter(|g| g.2.is_err()).count();
                for (repo, label, res) in got {
                    match res {
                        Ok(prs) => rows.extend(prs.into_iter().map(|pr| Row { repo: repo.clone(), label: label.clone(), pr })),
                        Err(e) => {
                            first_err.get_or_insert(e);
                        }
                    }
                }
                this.list_error = if rows.is_empty() && failures > 0 && failures == this.repos.len() { first_err } else { None };
                // Retire the optimistic entries the server now knows about.
                let known: Vec<String> = rows.iter().filter(|r| r.pr.review.is_some()).map(|r| r.key()).collect();
                this.optimistic.retain(|k, _| !known.contains(k));
                this.rows = rows;
                this.loading = false;
                this.follow_list(cx);
                cx.notify();
            });
        }));
    }

    /// Follow a review while one is going, and stop the moment none is: the
    /// clock ticks each second, the list is re-read every five.
    fn follow_list(&mut self, cx: &mut Context<Self>) {
        let running = !self.optimistic.is_empty() || self.rows.iter().any(|r| r.pr.review.as_ref().is_some_and(|v| v.running));
        if !running {
            self._follow = None;
            return;
        }
        if self._follow.is_some() {
            return;
        }
        self._follow = Some(cx.spawn(async move |this, cx| {
            for tick in 1.. {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let alive = this
                    .update(cx, |this, cx| {
                        if this.ws.is_none() {
                            cx.notify();
                            if tick % 5 == 0 {
                                this.load_list(cx);
                            }
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        }));
    }

    fn start_review(&mut self, repo: String, number: i64, cx: &mut Context<Self>) {
        if self.starting.is_some() {
            return;
        }
        let key = format!("{repo}#{number}");
        self.starting = Some(key.clone());
        cx.notify();
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            // No GitHub handle is known on this device, so the review says
            // "requested via kunai" rather than naming somebody.
            let res = cx.background_spawn(async move { client.start_review(&repo, number, "") }).await;
            let _ = this.update(cx, |this, cx| {
                this.starting = None;
                match res {
                    Ok(meta) => {
                        this.optimistic.insert(key, meta.id);
                        this.load_list(cx);
                    }
                    Err(e) => this.toast(true, "Could not start the review", format!("{e:#}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_review(&mut self, session: String, window: &mut Window, cx: &mut Context<Self>) {
        self.ws = Some(Workspace::new(session));
        window.focus(&self.focus, cx);
        self.load_draft(cx);
        cx.notify();
    }

    fn back_to_list(&mut self, cx: &mut Context<Self>) {
        self.ws = None;
        self.load_list(cx);
    }

    fn render_toast(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let toast = self.toast.as_ref()?;
        let t = theme::calm();
        let (name, color) = if toast.error { ("shield-warning-fill", t.del) } else { ("check-circle-fill", t.ok) };
        Some(deferred(
            div().absolute().top(px(64.)).left(px(0.)).right(px(0.)).flex().justify_center().child(
                div()
                    .id("toast")
                    .max_w(px(560.))
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(12.))
                    .bg(t.box_bg)
                    .border_1()
                    .border_color(t.line_strong)
                    .shadow_lg()
                    .child(div().pt(px(1.)).child(ico(name, 16., color)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).child(toast.title.clone()))
                            .when(!toast.detail.is_empty(), |d| {
                                d.child(div().text_size(px(12.5)).text_color(theme::calm().text2).child(toast.detail.clone()))
                            }),
                    )
                    .when(toast.error, |d| {
                        d.child(
                            div()
                                .id("toast-close")
                                .p(px(2.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .hover(|s| s.bg(theme::calm().sunk))
                                .child(ico("x", 14., theme::calm().text3))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toast = None;
                                    cx.notify();
                                })),
                        )
                    }),
            ),
        ))
    }
}

impl Render for ReviewsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let body = if self.ws.is_some() { self.render_workspace(window, cx) } else { self.render_list(window, cx) };
        div()
            .id(SharedString::from("reviews"))
            .relative()
            .size_full()
            .bg(t.canvas)
            .text_color(t.text)
            .font_family(theme::SANS)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .child(body)
            .children(self.render_toast(cx))
    }
}
