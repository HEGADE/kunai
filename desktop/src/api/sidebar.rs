// The session lists (GET /api/sessions, GET /api/history) mapped into sidebar
// rows: "Working" is every live session, "Recent" the transcripts that are not
// live any more.

use super::chat::{display_title, project_name};
use super::wire::{HistoryEntry, Meta};
use crate::model::{SessionState, SessionSummary};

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

pub fn live_row(m: &Meta, machine: &str) -> SessionSummary {
    let state = state_of(&m.state);
    let note = match state {
        SessionState::AwaitingPermission => Some("Needs you".to_string()),
        SessionState::Running => None,
        _ if m.running_agents == 1 => Some("1 agent".to_string()),
        _ if m.running_agents > 1 => Some(format!("{} agents", m.running_agents)),
        _ => None,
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

pub fn recent_row(h: &HistoryEntry, machine: &str) -> SessionSummary {
    SessionSummary {
        id: h.id.as_str().into(),
        machine: machine.into(),
        title: display_title(&h.title),
        project: project_of(&h.repo, &h.project, &h.cwd),
        state: SessionState::Ended,
        turn_started_ms: None,
        note: None,
    }
}

/// Recent without the sessions that are live (a live session's transcript is
/// in the history too), newest first as the server sends it.
pub fn recent_rows(history: &[HistoryEntry], live: &[Meta], machine: &str, limit: usize) -> Vec<SessionSummary> {
    history
        .iter()
        .filter(|h| !live.iter().any(|m| m.id == h.id))
        .take(limit)
        .map(|h| recent_row(h, machine))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows() {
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
        let hist = vec![
            HistoryEntry { id: "a".into(), ..Default::default() },
            HistoryEntry { id: "b".into(), title: "Old".into(), ..Default::default() },
        ];
        let rec = recent_rows(&hist, &live, "linux", 10);
        assert_eq!(rec.len(), 1);
        assert_eq!(rec[0].title, "Old");
    }
}
