// The session lists (GET /api/sessions, GET /api/history) mapped into the
// sidebar, by the web sidebar's rules (web/src/components/Sidebar.svelte,
// web/src/lib/grouping.ts):
//
//   Pinned   pinned sessions, live or past, lifted out of everything below.
//   Working  only sessions actually doing something: a turn running, a
//            question waiting for you, agents still at work in the background,
//            or a loop. A resumed session reports `starting` until its first
//            prompt, so `starting` is never "working"; it would sit there
//            claiming work forever.
//   Recent   everything else that is live, then the newest RECENT_MAX past
//            sessions, grouped under the codebase they belong to. No folder
//            is hidden: folders fold, and each shows its newest few with the
//            rest one click away inside it (sessions.rs), so a link out to
//            "View all sessions" for whatever did not fit is not needed.
//            Older history than RECENT_MAX is in Search.

use super::chat::{display_title, project_name};
use super::wire::{HistoryEntry, Meta};
use crate::model::{SessionState, SessionSummary};
use std::collections::HashMap;

/// Past sessions the sidebar holds, across all folders. Each folder shows
/// only its newest few at first (sessions.rs), so this can be generous.
pub const RECENT_MAX: usize = 40;

pub fn state_of(s: &str) -> SessionState {
    match s {
        "running" => SessionState::Running,
        "awaiting_permission" => SessionState::AwaitingPermission,
        "idle" => SessionState::Idle,
        _ => SessionState::Starting,
    }
}

/// The codebase a session belongs to: the most specific claim first, as the
/// web's groupLabel does (repo, then project, then the folder it started in).
fn project_of(repo: &str, project: &str, cwd: &str) -> Option<String> {
    [repo, project, cwd].into_iter().find(|p| !p.is_empty()).and_then(project_name)
}

/// The heading a session sits under: a workspace name somebody chose wins,
/// else the codebase.
/// The folder a group's new sessions start in: the most specific codebase the
/// session belongs to, as the grouping itself prefers.
fn folder_of(repo: &str, project: &str, cwd: &str) -> String {
    [repo, project, cwd].into_iter().find(|p| !p.trim().is_empty()).unwrap_or_default().to_string()
}

pub fn group_label(workspace: &str, repo: &str, project: &str, cwd: &str) -> String {
    let named = workspace.trim();
    if !named.is_empty() {
        return named.to_string();
    }
    project_of(repo, project, cwd).unwrap_or_else(|| "session".into())
}

pub fn live_row(m: &Meta, machine: &str) -> SessionSummary {
    let state = state_of(&m.state);
    let note = match state {
        SessionState::AwaitingPermission => Some("Needs you".to_string()),
        SessionState::Running => None,
        _ => agents_note(m.running_agents),
    };
    let project = project_of(&m.repo, &m.project, &m.cwd);
    // An untitled session (the CLI has not named it yet) is called by its
    // folder, as the web's sidebar does.
    let title = match (&project, m.title.trim().is_empty()) {
        (Some(p), true) => p.clone(),
        _ => display_title(&m.title),
    };
    SessionSummary {
        id: m.id.as_str().into(),
        machine: machine.into(),
        title,
        project,
        state,
        turn_started_ms: (m.turn_started_at > 0).then_some(m.turn_started_at),
        note,
        account: m.cli.clone(),
    }
}

/// "1 agent", "3 agents": agents still working after the turn ended.
fn agents_note(n: i64) -> Option<String> {
    match n {
        1 => Some("1 agent".into()),
        n if n > 1 => Some(format!("{n} agents")),
        _ => None,
    }
}

pub fn recent_row(h: &HistoryEntry, machine: &str, now_ms: i64) -> SessionSummary {
    SessionSummary {
        id: h.id.as_str().into(),
        machine: machine.into(),
        title: display_title(&h.title),
        project: project_of(&h.repo, &h.project, &h.cwd),
        state: SessionState::Ended,
        turn_started_ms: None,
        note: parse_time_ms(&h.mtime).map(|t| short_ago(now_ms - t)).filter(|s| !s.is_empty()),
        account: h.cli.clone(),
    }
}

/// A live session as the sidebar sees it: the polled row, already corrected by
/// the open session's socket where it knows better, and whether a loop runs.
pub struct LiveRow<'a> {
    pub meta: &'a Meta,
    pub row: SessionSummary,
    pub looping: bool,
}

impl LiveRow<'_> {
    /// Doing something right now, or waiting on you.
    pub fn working(&self) -> bool {
        matches!(self.row.state, SessionState::Running | SessionState::AwaitingPermission)
            || self.meta.running_agents > 0
            || self.looping
    }
}

/// The folder that holds sessions with no codebase of their own.
pub const OTHER: &str = "Other";

/// A folder that holds codebases rather than being one: a home directory or
/// a temporary one. A session started there is not grouped under it.
pub fn is_container(path: &str) -> bool {
    let p = path.trim_end_matches('/');
    if p.is_empty() || p == "/root" || p == "/tmp" || p == "/private/tmp" {
        return true;
    }
    if p.starts_with("/tmp/") || p.starts_with("/private/tmp/") || p.starts_with("/var/folders/") {
        return true;
    }
    // /Users/<u> and /home/<u>, exactly: one segment under them.
    ["/Users/", "/home/"].iter().any(|h| p.strip_prefix(h).is_some_and(|rest| !rest.is_empty() && !rest.contains('/')))
}

/// Whether a session belongs in Other: nobody named its workspace, and it
/// has no codebase (the server found no checkout and no clear child folder),
/// or what it has is a container.
fn is_other(workspace: &str, repo: &str, project: &str, cwd: &str) -> bool {
    if !workspace.trim().is_empty() {
        return false;
    }
    if repo.trim().is_empty() && project.trim().is_empty() {
        return true;
    }
    is_container(&folder_of(repo, project, cwd))
}

pub struct Group {
    pub label: String,
    /// The Other folder, which always sits last.
    pub other: bool,
    /// Holds a session running, waiting on you, or with agents at work.
    pub working: bool,
    /// When anything in it last happened (unix ms), 0 when unknown.
    pub touched_ms: i64,
    /// The folder the group stands for, where a new session in it starts:
    /// its first session's codebase or working directory.
    pub path: String,
    /// A workspace somebody named, rather than a folder.
    pub named: bool,
    pub rows: Vec<SessionSummary>,
    pub live: bool,
}

#[derive(Default)]
pub struct Sidebar {
    pub pinned: Vec<SessionSummary>,
    pub working: Vec<SessionSummary>,
    pub groups: Vec<Group>,
    /// Folders the quiet-group limit is holding back.
    pub hidden_groups: usize,
    /// Past sessions not shown (beyond RECENT_MAX or in a hidden folder).
    pub more: bool,
    /// Parked until a time, or until they need you; each row's note is its
    /// return ticket ("in 3h").
    pub snoozed: Vec<SessionSummary>,
}

/// The note a row back from a snooze carries until it is opened.
pub const WOKE: &str = "Woke";

// --- snoozing (web lib/snooze.ts) ---
//
// A snooze is "not now", never "not even if you're stuck": a snoozed session
// that stops to ask permission, or finishes a turn after it was parked, has
// raised its hand and comes off the shelf early. A row back from a snooze and
// not yet visited says "Woke", since the shelf's sort is static and the row
// coming back is otherwise easy to miss. Opening it clears the snooze.

/// What the rules need to know, shared by live sessions and past ones (which
/// can never raise a hand).
#[derive(Clone, Copy, Default)]
pub struct Snooze {
    pub until: i64,
    pub at: i64,
    pub awaiting: bool,
    pub turn_ended_at: i64,
}

impl Snooze {
    pub fn raised_hand(&self) -> bool {
        self.awaiting || (self.turn_ended_at > 0 && self.at > 0 && self.turn_ended_at > self.at)
    }

    /// On the shelf right now: snoozed, not yet due, and not raising its hand.
    pub fn shelved(&self, now_ms: i64) -> bool {
        self.until > now_ms && !self.raised_hand()
    }

    /// Came back (the time ran out or the hand went up) and not yet visited.
    pub fn woke(&self, now_ms: i64) -> bool {
        self.until > 0 && !self.shelved(now_ms)
    }
}

/// The countdown a shelved row shows, coarse because nobody reads a shelf to
/// the minute: "in 45m", "in 3h", "in 2d".
pub fn snooze_in(until_ms: i64, now_ms: i64) -> String {
    let mins = ((until_ms - now_ms) as f64 / 60_000.).round().max(1.) as i64;
    if mins < 60 {
        return format!("in {mins}m");
    }
    let hours = (mins as f64 / 60.).round() as i64;
    if hours < 24 {
        return format!("in {hours}h");
    }
    format!("in {}d", (hours as f64 / 24.).round() as i64)
}

/// The four times worth offering, resolved against `now` in its own time
/// zone (calendar days, so a DST change still lands on 9am). "This evening"
/// is left out when it is less than an hour away or already past.
pub fn snooze_presets(now: &jiff::Zoned) -> Vec<(&'static str, i64)> {
    let ms = |z: &jiff::Zoned| z.timestamp().as_millisecond();
    let at = |z: &jiff::Zoned, h: i8| z.with().hour(h).minute(0).second(0).subsec_nanosecond(0).build().ok();
    let plus_days = |n: i64| now.checked_add(jiff::Span::new().days(n)).ok();
    let mut out = vec![("In 1 hour", ms(now) + 3_600_000)];
    if let Some(evening) = at(now, 18)
        && ms(&evening) - ms(now) > 3_600_000
    {
        out.push(("This evening", ms(&evening)));
    }
    if let Some(t) = plus_days(1).and_then(|d| at(&d, 9)) {
        out.push(("Tomorrow 9am", ms(&t)));
    }
    // Days until next Monday; a Monday goes to the following one.
    let monday_one = now.weekday().to_monday_one_offset() as i64;
    let days = match (8 - monday_one) % 7 {
        0 => 7,
        d => d,
    };
    if let Some(t) = plus_days(days).and_then(|d| at(&d, 9)) {
        out.push(("Next week", ms(&t)));
    }
    out
}

fn live_snooze(l: &LiveRow) -> Snooze {
    Snooze {
        until: l.meta.snoozed_until,
        at: l.meta.snoozed_at,
        awaiting: l.row.state == SessionState::AwaitingPermission,
        turn_ended_at: l.meta.turn_ended_at,
    }
}

fn past_snooze(h: &HistoryEntry) -> Snooze {
    Snooze { until: h.snoozed_until, at: h.snoozed_at, ..Default::default() }
}

pub fn build(live: &[LiveRow], history: &[HistoryEntry], machine: &str, now_ms: i64) -> Sidebar {
    let mut out = Sidebar::default();
    let is_live = |id: &str| live.iter().any(|l| l.meta.id == id);
    let mtime_of = |id: &str| history.iter().find(|h| h.id == id).and_then(|h| parse_time_ms(&h.mtime));

    // Snoozed rows leave every list for the shelf; a woken one says so.
    let mut live_rows: Vec<LiveRow> = Vec::new();
    for l in live {
        let s = live_snooze(l);
        let mut row = l.row.clone();
        if s.shelved(now_ms) {
            row.note = Some(snooze_in(s.until, now_ms));
            out.snoozed.push(row);
            continue;
        }
        if s.woke(now_ms) && !l.working() {
            row.note = Some(WOKE.into());
        }
        live_rows.push(LiveRow { meta: l.meta, row, looping: l.looping });
    }
    let live = &live_rows[..];
    let history: Vec<HistoryEntry> = history
        .iter()
        .filter(|h| {
            let s = past_snooze(h);
            if s.shelved(now_ms) && !is_live(&h.id) {
                let mut row = recent_row(h, machine, now_ms);
                row.note = Some(snooze_in(s.until, now_ms));
                out.snoozed.push(row);
                return false;
            }
            true
        })
        .cloned()
        .collect();
    let history = &history[..];
    let recent_row = |h: &HistoryEntry, machine: &str, now_ms: i64| {
        let mut row = recent_row(h, machine, now_ms);
        if past_snooze(h).woke(now_ms) {
            row.note = Some(WOKE.into());
        }
        row
    };

    for l in live {
        if l.meta.pinned {
            out.pinned.push(l.row.clone());
        }
    }
    for h in history.iter().filter(|h| h.pinned && !is_live(&h.id)) {
        out.pinned.push(recent_row(h, machine, now_ms));
    }

    // Grouped items, live ones first so the folders with something live in
    // them float to the top. A working session is in `working` (what the nav
    // and a folded machine count) AND in its folder, where it is shown.
    struct Item {
        label: String,
        named: bool,
        other: bool,
        row: SessionSummary,
        live: bool,
        working: bool,
        touched: i64,
        path: String,
    }
    let mut items: Vec<Item> = Vec::new();
    for l in live.iter().filter(|l| !l.meta.pinned) {
        let m = l.meta;
        let working = l.working();
        if working {
            out.working.push(l.row.clone());
        }
        let mut row = l.row.clone();
        let mtime = mtime_of(&m.id);
        if row.note.is_none() {
            row.note = mtime.map(|t| short_ago(now_ms - t)).filter(|s| !s.is_empty());
        }
        let other = is_other(&m.workspace, &m.repo, &m.project, &m.cwd);
        items.push(Item {
            label: if other { OTHER.into() } else { group_label(&m.workspace, &m.repo, &m.project, &m.cwd) },
            named: !m.workspace.trim().is_empty(),
            other,
            row,
            live: true,
            working,
            // A live session is being touched now.
            touched: now_ms,
            path: if other { String::new() } else { folder_of(&m.repo, &m.project, &m.cwd) },
        });
    }
    // A session whose folder is gone was a probe (a test's temp dir); a pin
    // is somebody's choice and stays.
    let past: Vec<&HistoryEntry> = history.iter().filter(|h| !h.pinned && !is_live(&h.id) && !h.cwd_gone).collect();
    out.more = past.len() > RECENT_MAX;
    for h in past.into_iter().take(RECENT_MAX) {
        let other = is_other(&h.workspace, &h.repo, &h.project, &h.cwd);
        items.push(Item {
            label: if other { OTHER.into() } else { group_label(&h.workspace, &h.repo, &h.project, &h.cwd) },
            named: !h.workspace.trim().is_empty(),
            other,
            row: recent_row(h, machine, now_ms),
            live: false,
            working: false,
            touched: parse_time_ms(&h.mtime).unwrap_or(0),
            path: if other { String::new() } else { folder_of(&h.repo, &h.project, &h.cwd) },
        });
    }
    let mut groups: Vec<Group> = Vec::new();
    for it in items {
        match groups.iter_mut().find(|g| g.label == it.label && g.other == it.other) {
            Some(g) => {
                g.rows.push(it.row);
                g.named |= it.named;
                g.live |= it.live;
                g.working |= it.working;
                g.touched_ms = g.touched_ms.max(it.touched);
            }
            None => groups.push(Group {
                label: it.label,
                named: it.named,
                other: it.other,
                working: it.working,
                touched_ms: it.touched,
                rows: vec![it.row],
                live: it.live,
                path: it.path,
            }),
        }
    }
    // Other last, whatever it holds.
    groups.sort_by_key(|g| g.other);
    out.groups = groups;
    out
}

/// "now", "9m", "3h", "2d", "4mo", "1y": the web's shortAgo.
pub fn short_ago(ms: i64) -> String {
    let s = ms / 1000;
    if s < 0 {
        return String::new();
    }
    const MIN: i64 = 60;
    const HOUR: i64 = 3600;
    const DAY: i64 = 86_400;
    const MONTH: i64 = 30 * DAY;
    const YEAR: i64 = 365 * DAY;
    match s {
        s if s < MIN => "now".into(),
        s if s < HOUR => format!("{}m", s / MIN),
        s if s < DAY => format!("{}h", s / HOUR),
        s if s < MONTH => format!("{}d", s / DAY),
        s if s < YEAR => format!("{}mo", s / MONTH),
        s => format!("{}y", s / YEAR),
    }
}

/// An RFC 3339 time as the server writes it ("2026-12-04T23:33:50.41+05:30")
/// to unix milliseconds.
pub fn parse_time_ms(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, sec) = (num(11..13)?, num(14..16)?, num(17..19)?);
    let mut i = 19;
    let mut frac_ms = 0;
    if b.get(i) == Some(&b'.') {
        i += 1;
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let digits = &s[start..i];
        let ms: String = digits.chars().chain("000".chars()).take(3).collect();
        frac_ms = ms.parse::<i64>().ok()?;
    }
    let offset_min = match b.get(i) {
        Some(b'Z') | None => 0,
        Some(&c) if c == b'+' || c == b'-' => {
            let oh = num(i + 1..i + 3)?;
            let om = num(i + 4..i + 6)?;
            let m = oh * 60 + om;
            if c == b'-' { -m } else { m }
        }
        _ => return None,
    };
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + h * 3600 + mi * 60 + sec - offset_min * 60;
    Some(secs * 1000 + frac_ms)
}

/// Every delegated session right after the session that delegated it, when
/// that parent is in the same list; anything else keeps its place. `parent`
/// answers a row's parent id ("" for none). The twin of the web's
/// nestDelegates (web/src/lib/delegate.ts).
pub fn nest_delegates(rows: Vec<SessionSummary>, parent: impl Fn(&str) -> String) -> Vec<SessionSummary> {
    let present: std::collections::HashSet<String> = rows.iter().map(|r| r.id.to_string()).collect();
    let mut kids: HashMap<String, Vec<SessionSummary>> = HashMap::new();
    let mut top = Vec::new();
    for r in rows {
        let p = parent(&r.id);
        if !p.is_empty() && p != *r.id && present.contains(&p) {
            kids.entry(p).or_default().push(r);
        } else {
            top.push(r);
        }
    }
    let mut out = Vec::new();
    for r in top {
        let id = r.id.to_string();
        out.push(r);
        out.extend(kids.remove(&id).unwrap_or_default());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live(id: &str, state: &str, cwd: &str) -> Meta {
        Meta { id: id.into(), cwd: cwd.into(), project: cwd.into(), state: state.into(), ..Default::default() }
    }

    fn past(id: &str, cwd: &str) -> HistoryEntry {
        HistoryEntry { id: id.into(), cwd: cwd.into(), project: cwd.into(), title: id.into(), ..Default::default() }
    }

    fn rows<'a>(metas: &'a [Meta]) -> Vec<LiveRow<'a>> {
        metas.iter().map(|m| LiveRow { meta: m, row: live_row(m, "linux"), looping: false }).collect()
    }

    #[test]
    fn live_rows_say_what_they_are() {
        let live = vec![Meta {
            id: "a".into(),
            cwd: "/home/x/coding".into(),
            project: "/home/x/coding/kunai".into(),
            state: "awaiting_permission".into(),
            ..Default::default()
        }];
        let r = live_row(&live[0], "linux");
        assert_eq!(r.project.as_deref(), Some("kunai"));
        assert_eq!(r.note.as_deref(), Some("Needs you"));
        assert_eq!(r.title, "kunai");
    }

    #[test]
    fn working_holds_only_sessions_doing_something() {
        let metas = vec![
            live("run", "running", "/a"),
            live("ask", "awaiting_permission", "/a"),
            live("resumed", "starting", "/a"),
            live("idle", "idle", "/a"),
            Meta { running_agents: 2, ..live("bg", "idle", "/a") },
        ];
        let mut lr = rows(&metas);
        lr[3].looping = true; // a loop is work even between turns
        let sb = build(&lr, &[], "linux", 0);
        let ids: Vec<&str> = sb.working.iter().map(|r| &*r.id).collect();
        assert_eq!(ids, ["run", "ask", "idle", "bg"]);
        // Working sessions also sit in their folder, where they are shown.
        assert_eq!(sb.groups.len(), 1);
        let grouped: Vec<&str> = sb.groups[0].rows.iter().map(|r| &*r.id).collect();
        assert_eq!(grouped, ["run", "ask", "resumed", "idle", "bg"]);
        assert!(sb.groups[0].working);
    }

    #[test]
    fn recent_is_capped_grouped_and_pins_lifted() {
        let mut hist: Vec<HistoryEntry> = (0..RECENT_MAX + 4).map(|i| past(&format!("h{i}"), "/c/kunai")).collect();
        hist[2].pinned = true;
        hist.push(past("live", "/c/kunai"));
        let metas = vec![live("live", "idle", "/c/kunai")];
        let sb = build(&rows(&metas), &hist, "linux", 0);
        assert_eq!(sb.pinned.len(), 1);
        assert_eq!(&*sb.pinned[0].id, "h2");
        // one live + RECENT_MAX past, one folder
        assert_eq!(sb.groups.len(), 1);
        assert_eq!(sb.groups[0].rows.len(), 1 + RECENT_MAX);
        assert!(sb.more);
    }

    #[test]
    fn no_folder_is_hidden_and_live_ones_come_first() {
        let hist: Vec<HistoryEntry> = ["/p/a", "/p/b", "/p/c", "/p/d", "/p/e"].iter().enumerate().map(|(i, c)| past(&format!("h{i}"), c)).collect();
        let metas = vec![live("l", "idle", "/p/z")];
        let sb = build(&rows(&metas), &hist, "linux", 0);
        let labels: Vec<&str> = sb.groups.iter().map(|g| g.label.as_str()).collect();
        assert_eq!(labels, ["z", "a", "b", "c", "d", "e"]);
        assert_eq!(sb.hidden_groups, 0);
    }

    #[test]
    fn containers_go_to_other_last_and_gone_folders_are_hidden() {
        let mut hist = vec![
            past("home", "/Users/me"),
            past("tmp", "/tmp/x/y"),
            past("bare", "/home/me/coding"),
            past("k", "/home/me/coding/kunai"),
            past("gone", "/home/me/coding/old"),
        ];
        hist[2].project = String::new(); // no checkout: a container
        hist[4].cwd_gone = true;
        let sb = build(&[], &hist, "linux", 0);
        let labels: Vec<(&str, usize)> = sb.groups.iter().map(|g| (g.label.as_str(), g.rows.len())).collect();
        assert_eq!(labels, [("kunai", 1), (OTHER, 3)]);
        assert!(sb.groups[1].other && sb.groups[1].path.is_empty());
        assert!(is_container("/home/me") && is_container("/root") && is_container("/private/tmp/a"));
        assert!(!is_container("/home/me/kunai") && !is_container("/Users/me/code/x"));
    }

    #[test]
    fn a_named_workspace_wins() {
        assert_eq!(group_label(" hiring ", "/r", "/p", "/c"), "hiring");
        assert_eq!(group_label("", "", "/home/x/kunai", "/home/x"), "kunai");
    }

    #[test]
    fn times() {
        assert_eq!(parse_time_ms("1970-01-01T00:00:01Z"), Some(1000));
        assert_eq!(parse_time_ms("1970-01-01T05:30:00.250+05:30"), Some(250));
        assert_eq!(parse_time_ms("2026-12-04T23:33:50.418908572+05:30"), Some(1_796_407_430_418));
        assert_eq!(short_ago(30_000), "now");
        assert_eq!(short_ago(3 * 3600_000), "3h");
        assert_eq!(short_ago(2 * 86_400_000), "2d");
    }

    #[test]
    fn snoozed_rows_go_to_the_shelf_and_come_back_when_they_need_you() {
        let now = 10 * 3_600_000;
        let metas = vec![
            Meta { snoozed_until: now + 3 * 3_600_000, snoozed_at: now - 1000, ..live("parked", "idle", "/a") },
            // Asked for permission while parked: off the shelf at once.
            Meta { snoozed_until: now + 3_600_000, snoozed_at: now - 1000, ..live("stuck", "awaiting_permission", "/a") },
            // Finished a turn after it was parked: back, and says so.
            Meta { snoozed_until: now + 3_600_000, snoozed_at: now - 5000, turn_ended_at: now - 10, ..live("done", "idle", "/a") },
            // Its time ran out.
            Meta { snoozed_until: now - 1, snoozed_at: now - 9000, ..live("due", "idle", "/a") },
        ];
        let past = vec![HistoryEntry { snoozed_until: now + 2 * 86_400_000, snoozed_at: now, ..past("old", "/b") }];
        let sb = build(&rows(&metas), &past, "linux", now);
        let shelf: Vec<(&str, &str)> = sb.snoozed.iter().map(|r| (&*r.id, r.note.as_deref().unwrap_or(""))).collect();
        assert_eq!(shelf, [("parked", "in 3h"), ("old", "in 2d")]);
        let note = |id: &str| {
            sb.working.iter().chain(sb.groups.iter().flat_map(|g| g.rows.iter())).find(|r| &*r.id == id).map(|r| r.note.clone())
        };
        assert_eq!(note("stuck"), Some(Some("Needs you".into())));
        assert_eq!(note("done"), Some(Some(WOKE.into())));
        assert_eq!(note("due"), Some(Some(WOKE.into())));
        assert_eq!(note("parked"), None);
    }

    #[test]
    fn snooze_times() {
        assert_eq!(snooze_in(60_000 * 45, 0), "in 45m");
        assert_eq!(snooze_in(0, 0), "in 1m");
        let tz = jiff::tz::TimeZone::get("Asia/Kolkata").unwrap();
        // A Friday at 10:00: this evening is offered, next week is Monday.
        let fri = jiff::civil::date(2026, 12, 4).at(10, 0, 0, 0).to_zoned(tz.clone()).unwrap();
        let p = snooze_presets(&fri);
        let labels: Vec<&str> = p.iter().map(|x| x.0).collect();
        assert_eq!(labels, ["In 1 hour", "This evening", "Tomorrow 9am", "Next week"]);
        let monday = jiff::civil::date(2026, 12, 7).at(9, 0, 0, 0).to_zoned(tz.clone()).unwrap();
        assert_eq!(p[3].1, monday.timestamp().as_millisecond());
        // At 17:30 the evening is under an hour away and is left out.
        let late = jiff::civil::date(2026, 12, 4).at(17, 30, 0, 0).to_zoned(tz).unwrap();
        assert!(!snooze_presets(&late).iter().any(|x| x.0 == "This evening"));
    }

    #[test]
    fn a_delegate_sits_right_after_its_parent() {
        let row = |id: &str| SessionSummary {
            id: id.into(),
            machine: "m".into(),
            title: String::new(),
            project: None,
            state: SessionState::Idle,
            turn_started_ms: None,
            note: None,
            account: String::new(),
        };
        let parents: HashMap<&str, &str> = [("c1", "p"), ("c2", "p"), ("orphan", "gone")].into_iter().collect();
        let got = nest_delegates(vec![row("c1"), row("x"), row("p"), row("c2"), row("orphan")], |id| parents.get(id).unwrap_or(&"").to_string());
        let ids: Vec<&str> = got.iter().map(|r| &*r.id).collect();
        assert_eq!(ids, ["x", "p", "c1", "c2", "orphan"]);
    }
}
