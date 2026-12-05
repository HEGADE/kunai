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
//            sessions, grouped under the codebase they belong to. A single
//            group needs no heading, and at most QUIET_GROUP_MAX folders that
//            hold only past work are shown; the rest is behind "View all
//            sessions", which says how many folders it is holding back.

use super::chat::{display_title, project_name};
use super::wire::{HistoryEntry, Meta};
use crate::model::{SessionState, SessionSummary};

/// The web's RECENT_MAX: past sessions shown in the sidebar.
pub const RECENT_MAX: usize = 8;
/// The web's QUIET_GROUP_MAX: folders of only past work shown.
pub const QUIET_GROUP_MAX: usize = 3;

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

pub struct Group {
    pub label: String,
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
}

pub fn build(live: &[LiveRow], history: &[HistoryEntry], machine: &str, now_ms: i64) -> Sidebar {
    let mut out = Sidebar::default();
    let is_live = |id: &str| live.iter().any(|l| l.meta.id == id);
    let mtime_of = |id: &str| history.iter().find(|h| h.id == id).and_then(|h| parse_time_ms(&h.mtime));

    for l in live {
        if l.meta.pinned {
            out.pinned.push(l.row.clone());
        }
    }
    for h in history.iter().filter(|h| h.pinned && !is_live(&h.id)) {
        out.pinned.push(recent_row(h, machine, now_ms));
    }

    // Grouped items: (label, named, row, live), live ones first so the folders
    // with something live in them float to the top.
    let mut items: Vec<(String, bool, SessionSummary, bool)> = Vec::new();
    for l in live.iter().filter(|l| !l.meta.pinned) {
        if l.working() {
            out.working.push(l.row.clone());
            continue;
        }
        let m = l.meta;
        let mut row = l.row.clone();
        if row.note.is_none() {
            row.note = mtime_of(&m.id).map(|t| short_ago(now_ms - t)).filter(|s| !s.is_empty());
        }
        items.push((group_label(&m.workspace, &m.repo, &m.project, &m.cwd), !m.workspace.trim().is_empty(), row, true));
    }
    let past: Vec<&HistoryEntry> = history.iter().filter(|h| !h.pinned && !is_live(&h.id)).collect();
    out.more = past.len() > RECENT_MAX;
    for h in past.into_iter().take(RECENT_MAX) {
        items.push((
            group_label(&h.workspace, &h.repo, &h.project, &h.cwd),
            !h.workspace.trim().is_empty(),
            recent_row(h, machine, now_ms),
            false,
        ));
    }
    let mut groups: Vec<Group> = Vec::new();
    for (label, named, row, live) in items {
        match groups.iter_mut().find(|g| g.label == label) {
            Some(g) => {
                g.rows.push(row);
                g.named |= named;
                g.live |= live;
            }
            None => groups.push(Group { label, named, rows: vec![row], live }),
        }
    }
    // A folder with something live in it is never hidden; only quiet ones count.
    let mut quiet = 0;
    let total = groups.len();
    groups.retain(|g| {
        if g.live {
            return true;
        }
        quiet += 1;
        quiet <= QUIET_GROUP_MAX
    });
    out.hidden_groups = total - groups.len();
    out.more |= out.hidden_groups > 0;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn live(id: &str, state: &str, cwd: &str) -> Meta {
        Meta { id: id.into(), cwd: cwd.into(), state: state.into(), ..Default::default() }
    }

    fn past(id: &str, cwd: &str) -> HistoryEntry {
        HistoryEntry { id: id.into(), cwd: cwd.into(), title: id.into(), ..Default::default() }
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
        assert_eq!(sb.groups.len(), 1);
        assert_eq!(&*sb.groups[0].rows[0].id, "resumed");
    }

    #[test]
    fn recent_is_capped_grouped_and_pins_lifted() {
        let mut hist: Vec<HistoryEntry> = (0..12).map(|i| past(&format!("h{i}"), "/c/kunai")).collect();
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
    fn quiet_folders_are_limited_but_live_ones_never_hidden() {
        let hist: Vec<HistoryEntry> = ["/p/a", "/p/b", "/p/c", "/p/d", "/p/e"].iter().enumerate().map(|(i, c)| past(&format!("h{i}"), c)).collect();
        let metas = vec![live("l", "idle", "/p/z")];
        let sb = build(&rows(&metas), &hist, "linux", 0);
        let labels: Vec<&str> = sb.groups.iter().map(|g| g.label.as_str()).collect();
        assert_eq!(labels, ["z", "a", "b", "c"]);
        assert_eq!(sb.hidden_groups, 2);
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
}
