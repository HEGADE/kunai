// The Usage screen: what the work cost and how full the quota windows are,
// as the web's Usage page shows it (web/src/components/Usage.svelte,
// GET /api/usage/stats). The shell renders it as a screen and never looks
// inside.
//
// Contract with the shell (do not change the signatures without changing the
// shell): `UsageView::new(client, cx)` builds it, the shell calls `refresh`
// each time the screen is opened, and the view emits nothing.
//
// The rules this screen keeps are the web's, and each was a real bug once:
// - The headline is NOT a bill. Everything runs on subscriptions, so it is
//   what the tokens would have cost at API rates, and the caption saying so is
//   part of the number.
// - A model with no published rate is "not priced", never folded in at a
//   neighbour's rate and never shown as free.
// - The comparison with the previous period is withheld unless the records
//   reach back through all of it, and a rise past ten-fold is a multiplier.
// - It reads the whole fleet, and a machine that did not answer is NAMED: a
//   total missing a machine is a floor, not a total.
// - It is a reading surface and follows nothing live. Reports are cached for a
//   minute (the server cannot produce anything newer sooner), re-reading is a
//   button labelled with an absolute time, and the only thing polled is a
//   first scan while the server says it is still scanning.

pub mod palette;
pub mod report;

use crate::api::Client;
use crate::api::usage::{Machine, UsageReport};
use crate::api::wire::{Usage, UsageWindow};
use crate::assets::icon;
use crate::theme::{self, Theme};
use crate::ui::conversation::spinner::Spinner;
use gpui::{
    AnyElement, ClickEvent, Context, FontWeight, Hsla, IntoElement, Render, Rgba, SharedString, Task, Window, deferred,
    div, prelude::*, px, svg,
};
use palette::agent_color;
use report::{Metric, PERIODS, compact, day_label, money, percent, signed_pct, tick, total_tokens};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long a machine's report is reused. The server rebuilds one at most
/// once a minute, so asking sooner cannot return anything newer.
const CACHE: Duration = Duration::from_secs(60);

/// Reports by machine id, kept across visits so leaving the screen and coming
/// back repaints from what is in hand instead of blanking to a spinner.
static REPORTS: Mutex<Option<HashMap<String, (UsageReport, Instant, i64)>>> = Mutex::new(None);

fn cached(id: &str) -> Option<(UsageReport, i64)> {
    let guard = REPORTS.lock().ok()?;
    let (r, at, read) = guard.as_ref()?.get(id)?;
    (at.elapsed() < CACHE).then(|| (r.clone(), *read))
}

fn remember(id: &str, r: &UsageReport, read: i64) {
    if let Ok(mut g) = REPORTS.lock() {
        g.get_or_insert_with(HashMap::new).insert(id.to_string(), (r.clone(), Instant::now(), read));
    }
}

/// The chart's height, and the ruler's gutter to its left.
const PLOT_H: f32 = 168.;
const GUTTER: f32 = 50.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Split {
    Model,
    Machine,
    Day,
}

/// Which machines are asked: the whole fleet, or one.
#[derive(Clone, PartialEq, Eq)]
enum Scope {
    All,
    One(String),
}

/// One machine asked. One that could not answer keeps its entry and carries
/// its reason, so the screen can name it.
#[derive(Clone)]
struct Source {
    label: String,
    report: Option<UsageReport>,
    error: String,
}

/// One account's quota on one machine.
#[derive(Clone)]
struct Quota {
    machine: String,
    account: String,
    usage: Result<Usage, String>,
}

pub struct UsageView {
    client: Client,
    machines: Vec<Machine>,
    /// None follows the fleet: all machines once there is more than one.
    picked: Option<Scope>,
    period: i64,
    metric: Metric,
    split: Split,
    sources: Vec<Source>,
    quotas: Vec<Quota>,
    loading: bool,
    /// When the oldest report on screen was read (unix ms), for the button.
    read_at: i64,
    hover: Option<usize>,
    menu: bool,
    /// Bumped by every load, so an answer to an older question is dropped.
    generation: u64,
    quota_generation: u64,
    _load: Option<Task<()>>,
    _quota: Option<Task<()>>,
    _poll: Option<Task<()>>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn ico(name: &str, size: f32, color: impl Into<Hsla>) -> impl IntoElement {
    svg().path(icon(name)).size(px(size)).flex_none().text_color(color)
}

/// "14:32", the time a reading was taken, in the machine's own zone.
fn clock_of(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(ms)
        .map(|ts| ts.to_zoned(jiff::tz::TimeZone::system()).strftime("%H:%M").to_string())
        .unwrap_or_default()
}

/// "2h 39m" until a unix-seconds instant.
fn until(secs: i64) -> String {
    let s = secs - now_ms() / 1000;
    if s <= 0 {
        return String::new();
    }
    let (d, h, m) = (s / 86400, s % 86400 / 3600, s % 3600 / 60);
    if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{}m", m.max(1))
    }
}

/// When a quota window frees up. An idle window carries no reset, which is
/// not "unknown": nothing has started its clock.
fn resets(w: &UsageWindow) -> String {
    if w.resets_at == 0 {
        return if w.percent > 0. { "reset time unknown".into() } else { "no usage this window".into() };
    }
    let left = until(w.resets_at);
    if left.is_empty() { "resetting".into() } else { format!("resets in {left}") }
}

impl UsageView {
    pub fn new(client: Client, _cx: &mut Context<Self>) -> Self {
        Self {
            client,
            machines: Vec::new(),
            picked: None,
            period: 30,
            metric: Metric::Cost,
            split: Split::Model,
            sources: Vec::new(),
            quotas: Vec::new(),
            loading: true,
            read_at: 0,
            hover: None,
            menu: false,
            generation: 0,
            quota_generation: 0,
            _load: None,
            _quota: None,
            _poll: None,
        }
    }

    /// Called by the shell whenever the screen is shown. Reads through the
    /// cache, so coming back inside a minute costs nothing.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self._load = Some(cx.spawn(async move |this, cx| {
            let machines = cx.background_spawn(async move { client.fleet() }).await;
            let _ = this.update(cx, |this, cx| {
                this.machines = machines.unwrap_or_default();
                this.load(false, cx);
            });
        }));
    }

    fn scope(&self) -> Scope {
        match &self.picked {
            Some(s) => s.clone(),
            None if self.machines.len() > 1 => Scope::All,
            None => Scope::One(self.machines.first().map(|m| m.id.clone()).unwrap_or_default()),
        }
    }

    /// The machine you are standing at is called that, not "127.".
    fn name_of(m: &Machine) -> String {
        if m.is_self { "this machine".into() } else { m.label.clone() }
    }

    /// (id, label, base URL) for every machine in scope. With no registry the
    /// server this window talks to is the one machine.
    fn targets(&self) -> Vec<(String, String, Client)> {
        if self.machines.is_empty() {
            return vec![(String::new(), "this machine".into(), self.client.clone())];
        }
        let scope = self.scope();
        self.machines
            .iter()
            .filter(|m| scope == Scope::All || scope == Scope::One(m.id.clone()))
            .map(|m| {
                // This machine is reached the way this window already reaches
                // it: its published URL is its tailnet name, which may not be
                // the address that works from here.
                let client = if m.is_self || m.url.is_empty() { self.client.clone() } else { Client::new(&m.url) };
                (m.id.clone(), Self::name_of(m), client)
            })
            .collect()
    }

    /// Reads the reports and the quota. `force` skips the cache (the Refresh
    /// button).
    fn load(&mut self, force: bool, cx: &mut Context<Self>) {
        self.load_reports(force, false, cx);
        self.load_quota(cx);
    }

    /// Reads the reports. A scan poll (`poll`) re-reads quietly: the screen
    /// keeps what it shows and the button does not flash "Reading" every two
    /// seconds, and the quota (a `claude /usage` shell per account on the
    /// server) is not asked again for a scan that has nothing to do with it.
    fn load_reports(&mut self, force: bool, poll: bool, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let targets = self.targets();
        if self.sources.is_empty() || (force && !poll) {
            self.loading = true;
        }
        cx.notify();
        self._load = Some(cx.spawn(async move |this, cx| {
            let jobs = targets.into_iter().map(|(id, label, client)| {
                let hit = if force { None } else { cached(&id) };
                cx.background_spawn(async move {
                    if let Some((r, read)) = hit {
                        return (id, label, Ok(r), read);
                    }
                    let res = client.usage_stats();
                    let read = now_ms();
                    if let Ok(r) = &res {
                        remember(&id, r, read);
                    }
                    (id, label, res.map_err(|e| format!("{e:#}")), read)
                })
            });
            let got = futures::future::join_all(jobs).await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                // The oldest reading on screen, since that is what "as of"
                // honestly means for a mix of cache hits and fresh reads.
                this.read_at = got.iter().filter(|g| g.2.is_ok()).map(|g| g.3).min().unwrap_or(0);
                this.sources = got
                    .into_iter()
                    .map(|(_, label, res, _)| match res {
                        Ok(r) => Source { label, report: Some(r), error: String::new() },
                        Err(e) => Source { label, report: None, error: e },
                    })
                    .collect();
                this.loading = false;
                this.follow_scan(cx);
                cx.notify();
            });
        }));
    }

    /// The one thing followed, and only while it is true: a first scan grows
    /// into place instead of sitting on a spinner, and polling stops the
    /// moment it does.
    fn follow_scan(&mut self, cx: &mut Context<Self>) {
        let scanning = self.sources.iter().any(|s| s.report.as_ref().is_some_and(|r| r.scanning));
        if !scanning {
            self._poll = None;
            return;
        }
        self._poll = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |this, cx| this.load_reports(true, true, cx));
        }));
    }

    fn load_quota(&mut self, cx: &mut Context<Self>) {
        let targets = self.targets();
        self.quota_generation += 1;
        let generation = self.quota_generation;
        self._quota = Some(cx.spawn(async move |this, cx| {
            let jobs = targets.into_iter().map(|(_, label, client)| {
                cx.background_spawn(async move {
                    // The account names come only when there is a real choice.
                    let accounts = client.stats_for_usage().map(|s| s.clis).unwrap_or_default();
                    let accounts = if accounts.is_empty() { vec![String::new()] } else { accounts };
                    accounts
                        .into_iter()
                        .map(|a| {
                            let usage = client.usage_for(&a).map_err(|e| format!("{e:#}"));
                            let account = match &usage {
                                Ok(u) if !u.cli.is_empty() => u.cli.clone(),
                                _ if a.is_empty() => "Claude".into(),
                                _ => a,
                            };
                            Quota { machine: label.clone(), account, usage }
                        })
                        .collect::<Vec<_>>()
                })
            });
            let got: Vec<Quota> = futures::future::join_all(jobs).await.into_iter().flatten().collect();
            let _ = this.update(cx, |this, cx| {
                if this.quota_generation == generation {
                    this.quotas = got;
                    cx.notify();
                }
            });
        }));
    }

    fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        self.picked = Some(scope);
        self.menu = false;
        self.sources.clear();
        self.quotas.clear();
        self.load(false, cx);
    }
}

/// What the screen shows, computed once per frame from the sources.
struct View {
    report: Option<UsageReport>,
    days: Vec<crate::api::usage::DayStat>,
    total: crate::api::usage::ModelStat,
}

impl Render for UsageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let answered: Vec<&Source> = self.sources.iter().filter(|s| s.report.is_some()).collect();
        let reports: Vec<&UsageReport> = answered.iter().filter_map(|s| s.report.as_ref()).collect();
        let merged = (!reports.is_empty()).then(|| report::merge(&reports));
        let today = report::today();
        let days = report::window(merged.as_ref(), self.period, today);
        let total = report::totals(&days);
        let v = View { report: merged, days, total };

        let error = (!self.loading && !self.sources.is_empty() && answered.is_empty())
            .then(|| self.sources[0].error.clone())
            .map(|e| if e.is_empty() { "could not read usage".into() } else { e });
        let empty = !self.loading && error.is_none() && v.total.n == 0.;

        let mut body = div().w_full().max_w(px(940.)).mx_auto().px(px(24.)).pt(px(22.)).pb(px(48.)).flex().flex_col();
        if let Some(e) = error {
            body = body.child(div().my(px(24.)).text_size(px(13.)).text_color(t.del).child(e));
        } else if self.loading && v.report.is_none() {
            body = body.child(
                div()
                    .my(px(18.))
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .text_size(px(13.))
                    .text_color(t.text2)
                    .child(Spinner::new("usage-loading", t.line, t.text3))
                    .child("Reading transcripts\u{2026}"),
            );
        } else {
            if v.report.as_ref().is_some_and(|r| r.scanning) {
                body = body.child(
                    div()
                        .mb(px(18.))
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .text_size(px(13.))
                        .text_color(t.text2)
                        .child(Spinner::new("usage-scanning", t.line, t.text3))
                        .child("Still reading transcripts \u{2014} these numbers are still growing."),
                );
            }
            // A fleet total missing a machine is a floor, not a total, so the
            // machine is named rather than dropped.
            let missing: Vec<&str> = self.sources.iter().filter(|s| s.report.is_none()).map(|s| s.label.as_str()).collect();
            if !missing.is_empty() {
                let who = if missing.len() == 1 { "it" } else { "they" };
                body = body.child(
                    div()
                        .mb(px(16.))
                        .px(px(12.))
                        .py(px(9.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(t.line)
                        .border_l_2()
                        .border_color(t.ask)
                        .bg(t.box_bg)
                        .text_size(px(12.5))
                        .line_height(px(19.))
                        .text_color(t.text2)
                        .child(format!(
                            "{} did not answer, so nothing {who} ran is counted below. These totals are a floor.",
                            missing.join(", ")
                        )),
                );
            }
            body = body.child(self.quota_card(&t));
            if empty {
                body = body.child(
                    div()
                        .mt(px(50.))
                        .mx_auto()
                        .max_w(px(420.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(8.))
                        .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child("Nothing recorded yet"))
                        .child(
                            div().text_size(px(13.)).line_height(px(21.)).text_color(t.text2).text_center().child(format!(
                                "No work on {} in the last {} days. Every assistant reply carries its own token counts, so this page fills in on its own as soon as a session runs \u{2014} there is nothing to turn on.",
                                self.where_(&answered),
                                self.period
                            )),
                        ),
                );
            } else {
                body = body
                    .child(self.band(&v, today, &t))
                    .children(self.agents_card(&v, &t))
                    .child(self.chart_card(&v, &t, cx))
                    .child(self.tokens_card(&v, &t))
                    .child(self.breakdown_card(&v, &answered, today, &t, cx))
                    .child(self.quality_card(&v, &t))
                    .child(self.foot(&v, &answered, &t));
            }
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.canvas)
            .text_color(t.text)
            .font_family(theme::SANS)
            .child(self.header(&answered, &t, cx))
            .child(div().id("usage-scroll").flex_1().min_w_0().min_h_0().overflow_y_scroll().child(body))
    }
}

impl UsageView {
    /// "this machine", "3 machines", or the one machine's name.
    fn where_(&self, answered: &[&Source]) -> String {
        match self.scope() {
            Scope::All if answered.len() == 1 => answered[0].label.clone(),
            Scope::All => format!("{} machines", answered.len()),
            Scope::One(id) => {
                self.machines.iter().find(|m| m.id == id).map(Self::name_of).unwrap_or_else(|| "this machine".into())
            }
        }
    }

    fn header(&self, answered: &[&Source], t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let mut filters = div().flex().items_center().gap(px(8.)).flex_none();
        if self.machines.len() > 1 {
            let label = match self.scope() {
                Scope::All => "All machines".to_string(),
                Scope::One(id) => self.machines.iter().find(|m| m.id == id).map(|m| m.label.clone()).unwrap_or_default(),
            };
            let mut pick = div()
                .id("usage-machine")
                .relative()
                .h(px(30.))
                .pl(px(11.))
                .pr(px(8.))
                .rounded(px(9.))
                .border_1()
                .border_color(t.line)
                .bg(t.box_bg)
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.5))
                .cursor_pointer()
                .hover(|s| s.bg(theme::calm().sunk))
                .child(ico("hard-drives", 14., t.text3))
                .child(label)
                .child(ico("caret-down", 12., t.text3))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.menu = !this.menu;
                    cx.notify();
                }));
            if self.menu {
                pick = pick.child(self.machine_menu(t, cx));
            }
            filters = filters.child(pick);
        }
        // The period as a segmented control: three choices, all visible.
        let mut seg = div().flex().items_center().gap(px(2.)).p(px(2.)).rounded(px(9.)).bg(t.sunk);
        for d in PERIODS {
            let on = self.period == d;
            seg = seg.child(
                div()
                    .id(SharedString::from(format!("period-{d}")))
                    .px(px(10.))
                    .py(px(4.))
                    .rounded(px(7.))
                    .text_size(px(12.))
                    .cursor_pointer()
                    .when(on, |s| s.bg(theme::calm().box_bg).text_color(theme::calm().text).shadow_sm())
                    .when(!on, |s| s.text_color(theme::calm().text2).hover(|s| s.text_color(theme::calm().text)))
                    .child(format!("Last {d} days"))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.period = d;
                        this.hover = None;
                        cx.notify();
                    })),
            );
        }
        filters = filters.child(seg);
        // Re-reading is an act, not a timer, and the label is an absolute
        // time: a relative one would have to tick to stay true.
        let label = if self.loading {
            "Reading\u{2026}".to_string()
        } else if self.read_at > 0 {
            format!("Read at {}", clock_of(self.read_at))
        } else {
            "Read again".to_string()
        };
        filters = filters.child(
            div()
                .id("usage-reload")
                .h(px(30.))
                .px(px(10.))
                .rounded(px(9.))
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.5))
                .text_color(t.text2)
                .font_family(theme::MONO)
                .cursor_pointer()
                .hover(|s| s.bg(theme::calm().sunk).text_color(theme::calm().text))
                .child(ico("arrows-clockwise", 14., t.text3))
                .child(label)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    if !this.loading {
                        this.load(true, cx);
                    }
                })),
        );

        // The header shares the content's column (the same width and padding
        // as the body), so the title lines up with the cards; only the rule
        // under it runs the full width.
        let row = div()
            .w_full()
            .max_w(px(940.))
            .mx_auto()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(24.))
            .h(px(58.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().text_size(px(17.)).font_weight(FontWeight::SEMIBOLD).child("Usage"))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(t.text3)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(self.where_(answered)),
                    ),
            )
            .child(filters);
        div().flex_none().border_b_1().border_color(t.line).child(row)
    }

    fn machine_menu(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let scope = self.scope();
        let mut items: Vec<(Scope, String)> = vec![(Scope::All, "All machines".into())];
        for m in &self.machines {
            let label = if m.is_self { format!("{} \u{b7} this machine", m.label) } else { m.label.clone() };
            items.push((Scope::One(m.id.clone()), label));
        }
        let mut list = div()
            .absolute()
            .top(px(34.))
            .left(px(0.))
            .w(px(230.))
            .p(px(4.))
            .rounded(px(12.))
            .bg(t.box_bg)
            .border_1()
            .border_color(t.line)
            .shadow_lg()
            .flex()
            .flex_col()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.menu = false;
                cx.notify();
            }));
        for (i, (s, label)) in items.into_iter().enumerate() {
            let on = s == scope;
            list = list.child(
                div()
                    .id(SharedString::from(format!("machine-{i}")))
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .text_size(px(13.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(theme::calm().sunk))
                    .hover(|d| d.bg(theme::calm().sunk))
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_scope(s.clone(), cx))),
            );
        }
        deferred(list).priority(1)
    }

    /// The quota windows, the other half of the question: the numbers below
    /// say what was spent, these say whether you can keep going.
    fn quota_card(&self, t: &Theme) -> impl IntoElement {
        let many_machines = self.quotas.iter().map(|q| &q.machine).collect::<std::collections::HashSet<_>>().len() > 1;
        let mut rows = div().flex().flex_col().gap(px(12.));
        if self.quotas.is_empty() {
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.5))
                    .text_color(t.text3)
                    .child(Spinner::new("quota-loading", t.line, t.text3))
                    .child("Asking each account\u{2026}"),
            );
        }
        for (i, q) in self.quotas.iter().enumerate() {
            let name = if many_machines { format!("{} \u{b7} {}", q.account, q.machine) } else { q.account.clone() };
            let mut row = div()
                .flex()
                .items_start()
                .gap(px(16.))
                .child(div().w(px(170.)).flex_none().pt(px(2.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(name));
            match &q.usage {
                Ok(u) if u.session.is_some() || u.weekly.is_some() => {
                    let mut meters = div().flex_1().min_w_0().flex().gap(px(18.));
                    for (label, w) in [("5-hour session", &u.session), ("Weekly", &u.weekly)] {
                        if let Some(w) = w {
                            meters = meters.child(meter(&format!("q{i}-{label}"), label, w, t));
                        }
                    }
                    row = row.child(meters);
                }
                Ok(u) => {
                    // Why it cannot be read, said to the person rather than the
                    // log: "no quota" alone reads as "this has none to show".
                    let why = if u.unavailable.is_empty() { "no quota reported".to_string() } else { u.unavailable.clone() };
                    row = row.child(div().flex_1().min_w_0().text_size(px(12.5)).text_color(t.text3).child(why));
                }
                Err(e) => {
                    row = row.child(div().flex_1().min_w_0().text_size(px(12.5)).text_color(t.text3).child(e.clone()));
                }
            }
            rows = rows.child(row);
        }
        card(t).child(card_head("Quota", Some("how full the subscription windows are"), t)).child(rows)
    }

    fn band(&self, v: &View, today: jiff::civil::Date, t: &Theme) -> impl IntoElement {
        let before = report::totals(&report::prior_window(v.report.as_ref(), self.period, today));
        let fair = report::comparable(v.report.as_ref(), self.period, today);
        let d_cost = if fair { report::delta_pct(v.total.cost, before.cost) } else { None };
        let d_work = if fair { report::delta_pct(total_tokens(&v.total), total_tokens(&before)) } else { None };
        let since = report::first_day(v.report.as_ref());

        let delta = match d_cost {
            // Not green-good and red-bad: spending more is not a failure. The
            // arrow states the direction and stops there.
            Some(d) => {
                let arrow = if d > 0.005 {
                    "\u{2191}"
                } else if d < -0.005 {
                    "\u{2193}"
                } else {
                    "\u{b7}"
                };
                Some(
                    div()
                        .mt(px(9.))
                        .flex()
                        .items_baseline()
                        .gap(px(5.))
                        .font_family(theme::MONO)
                        .text_size(px(12.5))
                        .text_color(t.text2)
                        .child(div().text_color(t.text3).child(arrow))
                        .child(signed_pct(d))
                        .child(div().text_color(t.text3).child(format!("vs previous {} days", self.period))),
                )
            }
            None => since.map(|s| {
                div().mt(px(9.)).font_family(theme::MONO).text_size(px(12.5)).text_color(t.text3).child(format!(
                    "Records begin {}",
                    day_label(&s)
                ))
            }),
        };

        let hero = card(t)
            .mb(px(0.))
            .flex_1().min_w_0()
            .min_w_0()
            .child(
                div()
                    .font_family(theme::MONO)
                    .text_size(px(10.5))
                    .text_color(t.text3)
                    .child("RAW TOKEN COST"),
            )
            .child(
                div().mt(px(8.)).font_family(theme::MONO).text_size(px(42.)).line_height(px(46.)).child(money(v.total.cost)),
            )
            .children(delta)
            .child(div().flex_1().min_w_0().min_h(px(12.)))
            .child(
                div()
                    .mt(px(14.))
                    .max_w(px(400.))
                    .text_size(px(12.5))
                    .line_height(px(19.))
                    .text_color(t.text2)
                    .child("What these tokens would have cost at API rates. Not what you were billed \u{2014} this work ran on subscriptions."),
            );

        let work = match d_work {
            Some(d) => format!("{} vs previous", signed_pct(d)),
            None => format!("across {} replies", compact(v.total.n)),
        };
        let tiles = div()
            .w(px(330.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(tile("Tokens processed", compact(total_tokens(&v.total)), work, t))
            .child(tile("Saved by caching", money(v.total.savings), "not spent re-reading context".into(), t));

        div().flex().gap(px(14.)).mb(px(14.)).child(hero).child(tiles)
    }

    /// Which brain the work went on, as TOKEN share: an unpriced agent adds
    /// no cost, so a cost bar would erase exactly the comparison this makes.
    /// Shown only when there is more than one agent to compare.
    fn agents_card(&self, v: &View, t: &Theme) -> Option<impl IntoElement> {
        let agents = report::by_agent(&v.days);
        if agents.len() < 2 {
            return None;
        }
        let work = total_tokens(&v.total);
        let mut bar = div().flex().gap(px(2.)).h(px(9.)).mb(px(15.));
        let mut legend = div().flex().flex_wrap().gap(px(30.));
        for a in &agents {
            let share = if work > 0. { total_tokens(a) / work } else { 0. };
            bar = bar.child(
                div().h_full().rounded(px(5.)).bg(agent_color(&a.agent)).flex_basis(gpui::relative(share.max(0.015) as f32)),
            );
            legend = legend.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .text_size(px(12.5))
                            .text_color(t.text2)
                            .child(div().size(px(9.)).rounded(px(3.)).bg(agent_color(&a.agent)))
                            .child(a.agent.clone()),
                    )
                    .child(
                        div()
                            .font_family(theme::MONO)
                            .text_size(px(18.))
                            .child(report::cost_label(a)),
                    )
                    .child(div().font_family(theme::MONO).text_size(px(11.)).text_color(t.text3).child(format!(
                        "{} tokens{}",
                        compact(total_tokens(a)),
                        if work > 0. { format!(" \u{b7} {}", percent(total_tokens(a) / work)) } else { String::new() }
                    ))),
            );
        }
        Some(card(t).child(card_head("Where the work went", Some("share of tokens"), t)).child(bar).child(legend))
    }

    fn chart_card(&self, v: &View, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let metric = self.metric;
        let columns = report::stack(&v.days, metric);
        let peak = columns.iter().map(|c| c.total).fold(0., f64::max);
        let scale = report::nice_max(peak);
        let busiest = columns.iter().fold(None::<&report::DayStack>, |best, c| match best {
            Some(b) if b.total >= c.total => Some(b),
            _ => Some(c),
        });
        let fmt = |x: f64| if metric == Metric::Cost { money(x) } else { compact(x) };

        let toggle = seg_toggle(
            "metric",
            &[("Cost", metric == Metric::Cost), ("Tokens", metric == Metric::Tokens)],
            cx.listener(|this, i: &usize, _, cx| {
                this.metric = if *i == 0 { Metric::Cost } else { Metric::Tokens };
                cx.notify();
            }),
            t,
        );

        // The ruler: two hairlines and their labels in a gutter of their own,
        // so a label can never land on the bar a reader is looking at.
        let ruler = div()
            .absolute()
            .left(px(0.))
            .top(px(0.))
            .w_full()
            .h(px(PLOT_H))
            .child(rule(0., &tick(scale, metric), t, 1.))
            .child(rule(PLOT_H / 2., &tick(scale / 2., metric), t, 0.6));

        let n = columns.len();
        let mut cols = div().absolute().left(px(GUTTER)).right(px(0.)).top(px(0.)).h(px(PLOT_H)).flex().items_end().gap(px(2.));
        for (i, c) in columns.iter().enumerate() {
            let dim = self.hover.is_some_and(|h| h != i);
            let mut col = div()
                .id(SharedString::from(format!("col-{i}")))
                .relative()
                .flex_1().min_w_0()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .justify_end()
                .items_center()
                .on_hover(cx.listener(move |this, h: &bool, _, cx| {
                    if *h {
                        this.hover = Some(i);
                    } else if this.hover == Some(i) {
                        this.hover = None;
                    }
                    cx.notify();
                }));
            if c.total > 0. {
                let h = ((c.total / scale) as f32 * PLOT_H).max(1.5);
                let gaps = 2. * (c.parts.len().saturating_sub(1)) as f32;
                let mut stk = div()
                    .w_full()
                    .max_w(px(22.))
                    .h(px(h))
                    .flex()
                    .flex_col_reverse()
                    .gap(px(2.))
                    .rounded_t(px(4.))
                    .overflow_hidden()
                    .when(dim, |s| s.opacity(0.35));
                for (agent, value) in &c.parts {
                    let seg = ((h - gaps).max(0.) * (*value / c.total) as f32).max(2.);
                    stk = stk.child(div().w_full().h(px(seg)).flex_none().bg(agent_color(agent)));
                }
                col = col.child(stk);
            } else {
                // Measured and empty, not missing: a hairline.
                col = col.child(div().w_full().max_w(px(22.)).h(px(1.5)).bg(t.line_strong).when(dim, |s| s.opacity(0.35)));
            }
            if self.hover == Some(i) {
                col = col.child(tooltip(c, i, n, &fmt, t));
            }
            cols = cols.child(col);
        }

        let plot = div().relative().w_full().h(px(PLOT_H)).child(ruler).child(cols);
        let axis = div()
            .mt(px(8.))
            .pl(px(GUTTER))
            .flex()
            .justify_between()
            .font_family(theme::MONO)
            .text_size(px(10.))
            .text_color(t.text3)
            .child(v.days.first().map(|d| day_label(&d.day)).unwrap_or_default())
            .child(if v.days.len() > 2 { day_label(&v.days[v.days.len() / 2].day) } else { String::new() })
            .child(v.days.last().map(|d| day_label(&d.day)).unwrap_or_default());

        let mut caption = Vec::new();
        if let Some(b) = busiest.filter(|b| b.total > 0.) {
            caption.push(format!("Busiest day was {} at {}.", day_label(&b.day), fmt(b.total)));
        }
        if metric == Metric::Cost && report::priced_share(&v.days) < 1. {
            caption.push("Unpriced models add nothing to these bars \u{2014} switch to Tokens to see all the work.".into());
        }
        // The legend, in the fixed order, naming only who appears.
        let mut present: Vec<String> = Vec::new();
        for c in &columns {
            for p in &c.parts {
                if !present.contains(&p.0) {
                    present.push(p.0.clone());
                }
            }
        }
        present.sort_by_key(|a| palette::agent_rank(a));
        let mut legend = div().mt(px(10.)).flex().flex_wrap().gap(px(16.));
        for a in present {
            legend = legend.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(11.5))
                    .text_color(t.text2)
                    .child(div().w(px(10.)).h(px(3.)).rounded(px(2.)).bg(agent_color(&a)))
                    .child(a),
            );
        }

        card(t)
            .child(
                div()
                    .flex()
                    .items_center()
                    .mb(px(15.))
                    .child(
                        div()
                            .flex_1().min_w_0()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text2)
                            .child(if metric == Metric::Cost { "Daily cost" } else { "Daily tokens" }),
                    )
                    .child(toggle),
            )
            .child(plot)
            .child(axis)
            .child(legend)
            .when(!caption.is_empty(), |c| {
                c.child(div().mt(px(8.)).text_size(px(12.)).line_height(px(18.)).text_color(t.text3).child(caption.join(" ")))
            })
    }

    fn tokens_card(&self, v: &View, t: &Theme) -> impl IntoElement {
        let tt = &v.total;
        let stats = [
            ("Processed", compact(total_tokens(tt))),
            ("Cached in", compact(tt.r)),
            ("Cache writes", compact(report::cache_write(tt))),
            ("Uncached in", compact(tt.input)),
            ("Output", compact(tt.out)),
            ("Responses", compact(tt.n)),
        ];
        let mut row = div().flex().gap(px(10.));
        for (label, value) in stats {
            row = row.child(
                div()
                    .flex_1().min_w_0()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(div().text_size(px(11.5)).text_color(t.text3).child(label))
                    .child(div().font_family(theme::MONO).text_size(px(16.)).child(value)),
            );
        }
        card(t).child(card_head("Tokens", Some("what the money was made of"), t)).child(row)
    }

    fn breakdown_card(
        &self,
        v: &View,
        answered: &[&Source],
        today: jiff::civil::Date,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // Machine only when there is a fleet to split: on one machine that axis
        // is a single row restating the headline.
        let fleet = answered.len() > 1;
        let split = if self.split == Split::Machine && !fleet { Split::Model } else { self.split };
        let mut opts: Vec<(&str, bool)> = vec![("Model", split == Split::Model)];
        if fleet {
            opts.push(("Machine", split == Split::Machine));
        }
        opts.push(("Day", split == Split::Day));
        let toggle = seg_toggle(
            "split",
            &opts,
            cx.listener(move |this, i: &usize, _, cx| {
                this.split = match (*i, fleet) {
                    (0, _) => Split::Model,
                    (1, true) => Split::Machine,
                    _ => Split::Day,
                };
                cx.notify();
            }),
            t,
        );
        let total_cost = v.total.cost;
        let share = |cost: f64| if total_cost > 0. { cost / total_cost } else { 0. };
        // (name, swatch, cost text, share, share text, tokens)
        let mut rows: Vec<(String, Option<Rgba>, String, f64, String, String)> = Vec::new();
        match split {
            Split::Model => {
                for m in report::by_model(&v.days) {
                    let f = if m.priced { share(m.cost) } else { 0. };
                    let pct = if m.priced && total_cost > 0. { percent(f) } else { "\u{2014}".into() };
                    let cost = report::cost_label(&m);
                    rows.push((m.model.clone(), Some(agent_color(&m.agent)), cost, f, pct, compact(total_tokens(&m))));
                }
            }
            Split::Machine => {
                // The fleet's own audit: each machine's report through the same
                // window, so two machines claiming an identical figure (a synced
                // ~/.claude counted twice) is visible rather than buried.
                let mut per: Vec<(String, crate::api::usage::ModelStat)> = answered
                    .iter()
                    .map(|s| (s.label.clone(), report::totals(&report::window(s.report.as_ref(), self.period, today))))
                    .collect();
                per.sort_by(|a, b| b.1.cost.partial_cmp(&a.1.cost).unwrap_or(std::cmp::Ordering::Equal));
                for (label, tt) in per {
                    let pct = if total_cost > 0. { percent(share(tt.cost)) } else { "\u{2014}".into() };
                    let cost = report::cost_label(&tt);
                    rows.push((label, None, cost, share(tt.cost), pct, compact(total_tokens(&tt))));
                }
            }
            Split::Day => {
                // Newest first: a table is read from the top and the day you
                // care about is today.
                for d in v.days.iter().rev().filter(|d| !d.models.is_empty()) {
                    let tt = report::totals(std::slice::from_ref(d));
                    let pct = if total_cost > 0. { percent(share(tt.cost)) } else { "\u{2014}".into() };
                    rows.push((day_label(&d.day), None, money(tt.cost), share(tt.cost), pct, compact(total_tokens(&tt))));
                }
            }
        }
        let head = match split {
            Split::Model => "MODEL",
            Split::Machine => "MACHINE",
            Split::Day => "DAY",
        };
        let mut table = div().flex().flex_col().child(table_row(
            div().child(head),
            "COST".into(),
            None,
            "SHARE".into(),
            "TOKENS".into(),
            true,
            t,
        ));
        for (name, swatch, cost, f, pct, tokens) in rows {
            let name_el = div()
                .flex()
                .items_center()
                .gap(px(7.))
                .min_w_0()
                .children(swatch.map(|c| div().size(px(7.)).flex_none().rounded(px(2.)).bg(c)))
                .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(name));
            let fill = swatch.unwrap_or(t.text3);
            table = table.child(table_row(name_el, cost, Some((f, fill)), pct, tokens, false, t));
        }
        card(t)
            .child(
                div()
                    .flex()
                    .items_center()
                    .mb(px(12.))
                    .child(div().flex_1().min_w_0().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text2).child("Breakdown"))
                    .child(toggle),
            )
            .child(table)
    }

    /// How much of this to believe: a cost covering 98% of the tokens is a
    /// different claim from one covering all of them.
    fn quality_card(&self, v: &View, t: &Theme) -> impl IntoElement {
        let priced = report::priced_share(&v.days);
        card(t)
            .child(card_head("Cost quality", Some("how much of this is measured"), t))
            .child(
                div()
                    .h(px(8.))
                    .w_full()
                    .rounded(px(4.))
                    .bg(t.sunk)
                    .overflow_hidden()
                    .child(div().h_full().w(gpui::relative(priced as f32)).bg(t.text2)),
            )
            .child(
                div()
                    .mt(px(9.))
                    .flex()
                    .gap(px(18.))
                    .font_family(theme::MONO)
                    .text_size(px(11.5))
                    .text_color(t.text2)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(div().size(px(8.)).rounded(px(2.)).bg(t.text2))
                            .child(format!("Priced {}", percent(priced))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(div().size(px(8.)).rounded(px(2.)).bg(t.sunk).border_1().border_color(t.line_strong))
                            .child(format!("Unpriced {}", percent(1. - priced))),
                    ),
            )
            .child(
                div().mt(px(10.)).text_size(px(12.)).line_height(px(18.)).text_color(t.text3).child(
                    "Unpriced tokens are counted but not costed \u{2014} kunai has no published rate for that model, and guessing one would put a confident figure on a guess. Add one in pricing.json and it joins the total.",
                ),
            )
    }

    fn foot(&self, v: &View, answered: &[&Source], t: &Theme) -> impl IntoElement {
        let files = v.report.as_ref().map(|r| r.files).unwrap_or(0);
        let mut text = format!(
            "Read from {files} transcript{} across every account on {}.",
            if files == 1 { "" } else { "s" },
            self.where_(answered)
        );
        if answered.len() > 1 {
            text.push_str(" Each machine scans only its own transcripts, so these add up \u{2014} unless you sync ~/.claude between them, in which case the shared sessions are counted once per machine. The Machine breakdown is where that would show.");
        }
        div().mt(px(4.)).px(px(2.)).text_size(px(12.)).line_height(px(18.)).text_color(t.text3).child(text)
    }
}

fn card(t: &Theme) -> gpui::Div {
    div().flex().flex_col().mb(px(14.)).px(px(18.)).pt(px(15.)).pb(px(16.)).rounded(px(14.)).border_1().border_color(t.line).bg(t.box_bg)
}

fn card_head(title: &str, hint: Option<&str>, t: &Theme) -> impl IntoElement {
    div()
        .flex()
        .items_baseline()
        .gap(px(10.))
        .mb(px(14.))
        .child(div().flex_1().min_w_0().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text2).child(title.to_string()))
        .children(hint.map(|h| div().text_size(px(11.5)).text_color(t.text3).child(h.to_string())))
}

fn tile(label: &str, value: String, detail: String, t: &Theme) -> impl IntoElement {
    div()
        .flex_1().min_w_0()
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(4.))
        .px(px(16.))
        .py(px(14.))
        .rounded(px(14.))
        .border_1()
        .border_color(t.line)
        .bg(t.box_bg)
        .child(div().text_size(px(12.)).text_color(t.text3).child(label.to_string()))
        .child(div().font_family(theme::MONO).text_size(px(22.)).child(value))
        .child(div().text_size(px(11.5)).text_color(t.text3).child(detail))
}

fn meter(id: &str, label: &str, w: &UsageWindow, t: &Theme) -> impl IntoElement {
    let pct = w.percent.clamp(0., 100.);
    // Near the wall is the one place this meter earns a colour.
    let fill = if pct >= 90. { t.del } else if pct >= 70. { t.ask } else { t.text2 };
    div()
        .id(SharedString::from(id.to_string()))
        .flex_1().min_w_0()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(5.))
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(8.))
                .child(div().text_size(px(12.)).text_color(t.text2).child(label.to_string()))
                .child(div().ml_auto().font_family(theme::MONO).text_size(px(13.)).child(format!("{pct:.0}%"))),
        )
        .child(
            div()
                .h(px(6.))
                .w_full()
                .rounded(px(3.))
                .bg(t.sunk)
                .overflow_hidden()
                .child(div().h_full().w(gpui::relative((pct / 100.) as f32)).bg(fill)),
        )
        .child(div().text_size(px(11.5)).text_color(t.text3).child(resets(w)))
}

fn rule(top: f32, label: &str, t: &Theme, strength: f32) -> impl IntoElement {
    div()
        .absolute()
        .left(px(0.))
        .right(px(0.))
        .top(px(top))
        .flex()
        .items_center()
        .child(
            div()
                .w(px(GUTTER - 8.))
                .flex_none()
                .flex()
                .justify_end()
                .pr(px(4.))
                .font_family(theme::MONO)
                .text_size(px(9.5))
                .text_color(t.text3)
                .child(label.to_string()),
        )
        .child(div().ml(px(8.)).flex_1().min_w_0().h(px(1.)).bg(t.line).opacity(strength))
}

/// The day under the pointer, inside the plot rather than floating above it.
/// Anchored to the column's left on the left half and its right on the right
/// half, so it never leaves the card.
fn tooltip(c: &report::DayStack, i: usize, n: usize, fmt: &dyn Fn(f64) -> String, t: &Theme) -> impl IntoElement {
    let mut tip = div()
        .absolute()
        .top(px(4.))
        .w(px(176.))
        .px(px(11.))
        .pt(px(9.))
        .pb(px(10.))
        .rounded(px(10.))
        .bg(t.box_bg)
        .border_1()
        .border_color(t.line_strong)
        .shadow_lg()
        .child(div().text_size(px(11.)).text_color(t.text3).child(day_label(&c.day)))
        .child(div().font_family(theme::MONO).text_size(px(17.)).mt(px(2.)).mb(px(7.)).child(fmt(c.total)));
    tip = if i * 2 < n { tip.left(px(0.)) } else { tip.right(px(0.)) };
    for (agent, value) in &c.parts {
        tip = tip.child(
            div()
                .flex()
                .items_center()
                .gap(px(7.))
                .py(px(1.5))
                .text_size(px(12.))
                .text_color(t.text2)
                .child(div().w(px(10.)).h(px(2.)).rounded(px(2.)).flex_none().bg(agent_color(agent)))
                .child(div().flex_1().min_w_0().child(agent.clone()))
                .child(div().font_family(theme::MONO).child(fmt(*value))),
        );
    }
    if c.parts.is_empty() {
        tip = tip.child(div().text_size(px(12.)).text_color(t.text3).child("nothing recorded"));
    }
    deferred(tip).priority(2)
}

fn table_row(
    name: gpui::Div,
    cost: String,
    share: Option<(f64, Rgba)>,
    pct: String,
    tokens: String,
    head: bool,
    t: &Theme,
) -> impl IntoElement {
    let text = if head { t.text3 } else { t.text };
    let size = if head { 10.5 } else { 12.5 };
    let mut share_el = div().w(px(170.)).flex_none().flex().items_center().gap(px(8.));
    if let Some((f, fill)) = share {
        share_el = share_el.child(
            div()
                .flex_1().min_w_0()
                .h(px(5.))
                .rounded(px(3.))
                .bg(t.sunk)
                .overflow_hidden()
                .child(div().h_full().w(gpui::relative(f.clamp(0., 1.) as f32)).bg(fill)),
        );
    }
    share_el = share_el.child(div().w(px(52.)).flex_none().flex().justify_end().child(pct));
    div()
        .flex()
        .items_center()
        .gap(px(14.))
        .py(px(if head { 0. } else { 7. }))
        .pb(px(8.))
        .when(!head, |d| d.border_t_1().border_color(theme::calm().line))
        .font_family(if head { theme::MONO } else { theme::SANS })
        .text_size(px(size))
        .text_color(text)
        .child(name.flex_1().min_w_0().when(!head, |d| d.font_family(theme::MONO)))
        .child(div().w(px(100.)).flex_none().flex().justify_end().font_family(theme::MONO).child(cost))
        .child(share_el.font_family(theme::MONO).text_color(if head { t.text3 } else { t.text2 }))
        .child(div().w(px(80.)).flex_none().flex().justify_end().font_family(theme::MONO).text_color(t.text3).child(tokens))
}

/// A row of mutually exclusive choices; `on` reports the index clicked.
pub(crate) fn seg_toggle(
    id: &str,
    opts: &[(&str, bool)],
    on: impl Fn(&usize, &mut Window, &mut gpui::App) + 'static,
    t: &Theme,
) -> AnyElement {
    let on = std::rc::Rc::new(on);
    let mut row = div().flex().items_center().gap(px(2.)).p(px(2.)).rounded(px(9.)).bg(t.sunk);
    for (i, (label, active)) in opts.iter().enumerate() {
        let on = on.clone();
        row = row.child(
            div()
                .id(SharedString::from(format!("{id}-{i}")))
                .px(px(11.))
                .py(px(3.))
                .rounded(px(7.))
                .text_size(px(12.))
                .cursor_pointer()
                .when(*active, |s| s.bg(theme::calm().box_bg).text_color(theme::calm().text).shadow_sm())
                .when(!*active, |s| s.text_color(theme::calm().text2).hover(|s| s.text_color(theme::calm().text)))
                .child(label.to_string())
                .on_click(move |_, window, cx| on(&i, window, cx)),
        );
    }
    row.into_any_element()
}
