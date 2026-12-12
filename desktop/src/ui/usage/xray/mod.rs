// X-ray: where an agent's tokens went, and what to change. A tab of the Usage
// screen, sharing its header: the period, the machine picker and the Read
// button all drive this view through `show`.
//
// The summary (GET /api/xray?days=N) is read from every machine in scope and
// folded into one (fold::merge), the same fan-out the Usage report does, and
// for the same reason: three machines on one account are one bill. A finding
// or a top session opens its drill-down (GET /api/xray/session/{id}) on the
// machine that holds its transcript. That read can take ten seconds on a big
// transcript, so it runs in the background behind a loading state and is
// kept for a few minutes once read.
//
// The rules are the Usage screen's: every dollar is the API-rate
// counterfactual and the caption says so; a machine that did not answer is
// named; nothing is followed live except a first scan, and only while the
// server says it is still scanning.

pub(crate) mod fold;
mod session;
mod summary;

use crate::api::Client;
use crate::api::xray::{SessionXray, XrayReport};
use crate::theme::{self, Theme};
use crate::ui::conversation::spinner::Spinner;
use gpui::{Context, IntoElement, Render, Task, Window, div, prelude::*, px};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long a summary is reused: the server rebuilds its index at most this
/// often, so asking sooner cannot return anything newer.
const CACHE: Duration = Duration::from_secs(60);
/// A drill-down is a whole transcript re-read; a session that has finished
/// does not change, and one still running is close enough for a few minutes.
const SESSION_CACHE: Duration = Duration::from_secs(300);

type ReportCache = HashMap<(String, i64), (XrayReport, Instant, i64)>;
static REPORTS: Mutex<Option<ReportCache>> = Mutex::new(None);
static SESSIONS: Mutex<Option<HashMap<(String, String), (SessionXray, Instant)>>> = Mutex::new(None);

fn cached(id: &str, days: i64) -> Option<(XrayReport, i64)> {
    let g = REPORTS.lock().ok()?;
    let (r, at, read) = g.as_ref()?.get(&(id.to_string(), days))?;
    (at.elapsed() < CACHE).then(|| (r.clone(), *read))
}

fn remember(id: &str, days: i64, r: &XrayReport, read: i64) {
    if let Ok(mut g) = REPORTS.lock() {
        g.get_or_insert_with(HashMap::new).insert((id.to_string(), days), (r.clone(), Instant::now(), read));
    }
}

fn cached_session(machine: &str, id: &str) -> Option<SessionXray> {
    let g = SESSIONS.lock().ok()?;
    let (s, at) = g.as_ref()?.get(&(machine.to_string(), id.to_string()))?;
    (at.elapsed() < SESSION_CACHE).then(|| s.clone())
}

fn remember_session(machine: &str, s: &SessionXray) {
    if let Ok(mut g) = SESSIONS.lock() {
        g.get_or_insert_with(HashMap::new).insert((machine.to_string(), s.head.id.clone()), (s.clone(), Instant::now()));
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// A machine to ask: its registry id, its name on screen, how to reach it.
#[derive(Clone)]
pub struct Target {
    pub id: String,
    pub label: String,
    pub client: Client,
}

/// One machine asked. One that could not answer keeps its entry and its
/// reason, so the screen can name it.
#[derive(Clone)]
struct Source {
    target: Target,
    report: Option<XrayReport>,
    error: String,
    /// It answered, but with a kunai too old to have X-ray.
    older: bool,
}

enum DrillState {
    Loading,
    Ready(Box<SessionXray>),
    Failed(String),
}

/// The session being looked at, and on which machine.
struct Drill {
    source: usize,
    id: String,
    /// The name it had in the list, shown while its own answer loads.
    title: String,
    state: DrillState,
    hover: Option<usize>,
}

pub struct XrayView {
    targets: Vec<Target>,
    period: i64,
    sources: Vec<Source>,
    loading: bool,
    read_at: i64,
    generation: u64,
    drill: Option<Drill>,
    by: summary::By,
    _load: Option<Task<()>>,
    _poll: Option<Task<()>>,
    _drill: Option<Task<()>>,
}

impl XrayView {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        Self {
            targets: Vec::new(),
            period: 30,
            sources: Vec::new(),
            loading: true,
            read_at: 0,
            generation: 0,
            drill: None,
            by: summary::By::default(),
            _load: None,
            _poll: None,
            _drill: None,
        }
    }

    pub fn loading(&self) -> bool {
        self.loading
    }

    /// When the oldest report on screen was read (unix ms), for the header's
    /// Read button.
    pub fn read_at(&self) -> i64 {
        self.read_at
    }

    /// Show `period` days over `targets`. `force` skips the cache. A change of
    /// scope or period leaves an open drill-down alone: a session is the same
    /// session whatever the summary's period.
    pub fn show(&mut self, targets: Vec<Target>, period: i64, force: bool, cx: &mut Context<Self>) {
        let same_scope = self.targets.iter().map(|t| &t.id).eq(targets.iter().map(|t| &t.id));
        if !same_scope {
            self.sources.clear();
            self.drill = None;
        }
        self.targets = targets;
        self.period = period;
        self.load(force, false, cx);
        if force && let Some(d) = &self.drill {
            let (source, id, title) = (d.source, d.id.clone(), d.title.clone());
            self.open_session(source, id, title, true, cx);
        }
    }

    fn load(&mut self, force: bool, poll: bool, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let period = self.period;
        let targets = self.targets.clone();
        if !poll {
            self.loading = true;
        }
        cx.notify();
        self._load = Some(cx.spawn(async move |this, cx| {
            let jobs = targets.into_iter().map(|target| {
                let hit = if force { None } else { cached(&target.id, period) };
                cx.background_spawn(async move {
                    if let Some((r, read)) = hit {
                        return (target, Ok(r), read);
                    }
                    let res = target.client.xray(period);
                    let read = now_ms();
                    if let Ok(r) = &res {
                        remember(&target.id, period, r, read);
                    }
                    (target, res.map_err(|e| (format!("{e:#}"), crate::api::rest::is_older(&e))), read)
                })
            });
            let got = futures::future::join_all(jobs).await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                this.read_at = got.iter().filter(|g| g.1.is_ok()).map(|g| g.2).min().unwrap_or(0);
                this.sources = got
                    .into_iter()
                    .map(|(target, res, _)| match res {
                        Ok(r) => Source { target, report: Some(r), error: String::new(), older: false },
                        Err((e, older)) => Source { target, report: None, error: e, older },
                    })
                    .collect();
                this.loading = false;
                this.follow_scan(cx);
                cx.notify();
            });
        }));
    }

    /// A first scan is the one thing followed, and only while it runs.
    fn follow_scan(&mut self, cx: &mut Context<Self>) {
        let scanning = self.sources.iter().any(|s| s.report.as_ref().is_some_and(|r| r.scanning));
        if !scanning {
            self._poll = None;
            return;
        }
        self._poll = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |this, cx| this.load(true, true, cx));
        }));
    }

    /// Opens a session's drill-down, read from the machine `source`.
    fn open_session(&mut self, source: usize, id: String, title: String, force: bool, cx: &mut Context<Self>) {
        let Some(target) = self.sources.get(source).map(|s| s.target.clone()) else { return };
        if !force && let Some(s) = cached_session(&target.id, &id) {
            self.drill = Some(Drill { source, id, title, state: DrillState::Ready(Box::new(s)), hover: None });
            cx.notify();
            return;
        }
        self.drill = Some(Drill { source, id: id.clone(), title, state: DrillState::Loading, hover: None });
        cx.notify();
        self._drill = Some(cx.spawn(async move |this, cx| {
            let machine = target.id.clone();
            let want = id.clone();
            let res = cx.background_spawn(async move { target.client.xray_session(&want) }).await;
            let _ = this.update(cx, |this, cx| {
                let Some(d) = this.drill.as_mut().filter(|d| d.id == id) else { return };
                d.state = match res {
                    Ok(s) => {
                        remember_session(&machine, &s);
                        DrillState::Ready(Box::new(s))
                    }
                    Err(e) => DrillState::Failed(session_error(&format!("{e:#}"))),
                };
                cx.notify();
            });
        }));
    }

    fn close_session(&mut self, cx: &mut Context<Self>) {
        self.drill = None;
        self._drill = None;
        cx.notify();
    }
}

/// A 404 means the index has not reached the session yet, which is a
/// sentence a person can act on; anything else is the server's own words.
fn session_error(e: &str) -> String {
    if e.contains("404") || e.to_lowercase().contains("not found") {
        "This session is not in the index yet. It is added on the next scan; try again in a minute.".into()
    } else {
        e.to_string()
    }
}

impl Render for XrayView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let body = if self.drill.is_some() { self.session_body(&t, cx).into_any_element() } else { self.summary_body(&t, cx).into_any_element() };
        // Two scroll areas, so coming back from a session lands where the
        // summary was left.
        let id = if self.drill.is_some() { "xray-session-scroll" } else { "xray-scroll" };
        div().id(id).size_full().overflow_y_scroll().child(body)
    }
}

/// The column every X-ray page is laid out in: the Usage report's.
fn column() -> gpui::Div {
    div().w_full().max_w(px(940.)).mx_auto().px(px(24.)).pt(px(22.)).pb(px(48.)).flex().flex_col()
}

fn waiting(id: &'static str, text: String, t: &Theme) -> impl IntoElement {
    div()
        .my(px(18.))
        .flex()
        .items_center()
        .gap(px(9.))
        .text_size(px(13.))
        .text_color(t.text2)
        .child(Spinner::new(id, t.line, t.text3))
        .child(text)
}
