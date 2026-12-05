// The turn clock, kept live. The panel is handed when each running turn
// STARTED, never a finished "1:42": a string worked out when the snapshot was
// built is true for that instant only, and nothing rebuilds the snapshot just
// because time passed, so the clock used to sit on whatever it said when the
// panel opened. So the start is stored, the label is worked out at render,
// and a one-second beat re-renders the panel for as long as some turn on
// screen is running, and stops the moment none is.

use super::*;
use std::time::Duration;

/// How often a running clock moves.
const BEAT: Duration = Duration::from_secs(1);

/// The clock for a turn that started at `started` (epoch ms), as of `now`.
pub(super) fn label(started: Option<i64>, now: i64) -> Option<String> {
    started.map(|t| crate::api::chat::clock(now - t))
}

/// Whether anything on screen shows a running clock, so the beat is needed.
pub(super) fn needs_beat(sessions: &[QuickSession], focus: Option<&QuickFocus>) -> bool {
    let running = |s: Option<SessionState>, t: Option<i64>| s == Some(SessionState::Running) && t.is_some();
    sessions.iter().any(|s| running(Some(s.state), s.started_ms)) || focus.is_some_and(|f| running(f.state, f.started_ms))
}

pub(super) fn now() -> i64 {
    crate::ui::shell::now_ms()
}

impl QuickPanel {
    /// Starts the beat if a clock is running and it is not already going. It
    /// ends itself once nothing is running, or when the panel goes away.
    pub(super) fn keep_time(&mut self, cx: &mut Context<Self>) {
        if self.beating || !needs_beat(&self.sessions, self.focus.as_ref()) {
            return;
        }
        self.beating = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(BEAT).await;
                let go_on = this.update(cx, |this, cx| {
                    if needs_beat(&this.sessions, this.focus.as_ref()) {
                        cx.notify();
                        true
                    } else {
                        this.beating = false;
                        false
                    }
                });
                if !matches!(go_on, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(state: SessionState, started_ms: Option<i64>) -> QuickSession {
        QuickSession { id: "s".into(), title: "t".into(), project: None, state, activity: None, started_ms, last_ms: None }
    }

    #[test]
    fn the_clock_moves_with_time() {
        let start = 1_000_000;
        assert_eq!(label(Some(start), start + 53_000).as_deref(), Some("0:53"));
        assert_eq!(label(Some(start), start + 83_000).as_deref(), Some("1:23"));
        assert_eq!(label(Some(start), start + 3 * 60_000).as_deref(), Some("3:00"));
        assert_eq!(label(Some(start), start + 3_725_000).as_deref(), Some("1:02:05"));
        // A start a moment in the future (clocks a little apart) is zero, not negative.
        assert_eq!(label(Some(start), start - 2_000).as_deref(), Some("0:00"));
        assert_eq!(label(None, start), None);
    }

    #[test]
    fn the_beat_runs_only_while_a_clock_shows() {
        assert!(!needs_beat(&[], None));
        assert!(!needs_beat(&[row(SessionState::Idle, None), row(SessionState::AwaitingPermission, Some(5))], None));
        // Running but with no known start shows "Working" and no clock.
        assert!(!needs_beat(&[row(SessionState::Running, None)], None));
        assert!(needs_beat(&[row(SessionState::Idle, None), row(SessionState::Running, Some(5))], None));
        let f = QuickFocus { state: Some(SessionState::Running), started_ms: Some(5), ..Default::default() };
        assert!(needs_beat(&[], Some(&f)));
        let done = QuickFocus { state: Some(SessionState::Idle), started_ms: Some(5), ..Default::default() };
        assert!(!needs_beat(&[], Some(&done)));
    }
}
