// System notifications, as the web's push does for a phone: a session that
// stops to ask you something, or finishes a turn, says so through the
// operating system's notification center, but only while this window is not
// the one in front (if you are looking at the app, the app already says it).
// Clicking one brings the window forward on that session.
//
// Read off the same polled lists the sidebar uses, for every machine of the
// fleet, so a session nobody has open still reaches you. A notification is
// posted on a CHANGE only: the first sighting of a session is recorded, never
// announced, or starting the app would announce everything already waiting.
// A loop announces nothing per lap (it ends with its own message).
//
// This is a local notification, shown by the app on the person's own machine;
// it names the session. Web Push carries only a generic wake-up because it
// crosses a third party, which this does not.

use super::Shell;
use crate::api::wire::Meta;
use gpui::{AnyWindowHandle, App, Context, SharedString, SystemNotification, WeakEntity, Window};

/// What a session was doing when last seen: its state and the end of its
/// last turn.
pub(super) type Seen = std::collections::HashMap<String, (String, i64)>;

impl Shell {
    /// Keeps track of whether the window is in front, and routes a clicked
    /// notification back to its session.
    pub(super) fn watch_for_notifications(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.window_active = window.is_window_active();
        let sub = cx.observe_window_activation(window, |this, window, _| this.window_active = window.is_window_active());
        self._subscriptions.push(sub);
        let shell: WeakEntity<Self> = cx.entity().downgrade();
        let handle: AnyWindowHandle = window.window_handle();
        cx.on_system_notification_response(move |res, cx: &mut App| {
            let _ = handle.update(cx, |_, window, _| window.activate_window());
            // A power alert is about a machine, not a session: bringing the
            // window forward is the whole answer.
            if res.tag.starts_with("power/") {
                return;
            }
            if let Some(shell) = shell.upgrade() {
                // The tag is "<machine>/<session id>".
                let id = res.tag.rsplit('/').next().unwrap_or("").to_string();
                shell.update(cx, |this, cx| this.open_any(&id, cx));
            }
        });
    }

    /// Compares one machine's sessions with what was seen of them last.
    pub(super) fn notice_changes(&mut self, key: &str, live: &[Meta], cx: &mut Context<Self>) {
        let mut posts: Vec<SystemNotification> = Vec::new();
        for m in live {
            let tag = format!("{key}/{}", m.id);
            let before = self.seen.insert(tag.clone(), (m.state.clone(), m.turn_ended_at));
            let Some((was, ended)) = before else { continue };
            let looping = self.tab_session(&m.id).is_some_and(|o| o.chat.note().is_some());
            let what = change(&was, ended, m, looping);
            if let Some(body) = what
                && !self.window_active
            {
                let mut title = crate::api::sidebar::live_row(m, "").title;
                let elsewhere = self.machine_label(key);
                if !key.is_empty() && !elsewhere.is_empty() {
                    title = format!("{title} \u{b7} {elsewhere}");
                }
                posts.push(SystemNotification {
                    tag: SharedString::from(tag),
                    title: title.into(),
                    body: body.into(),
                    actions: Vec::new(),
                });
            }
        }
        // A session that is gone is forgotten, so coming back is a sighting.
        let prefix = format!("{key}/");
        self.seen.retain(|t, _| !t.starts_with(&prefix) || live.iter().any(|m| t[prefix.len()..] == *m.id));
        for n in posts {
            if std::env::var_os("KUNAI_DESKTOP_DEBUG").is_some() {
                eprintln!("[notify] {} | {} | {}", n.tag, n.title, n.body);
            }
            cx.show_system_notification(n);
        }
    }
}

/// What is worth announcing about a session that was `was` (its last turn
/// ending at `ended`) and is now `m`: it stopped to ask, or a turn ended.
fn change(was: &str, ended: i64, m: &Meta, looping: bool) -> Option<&'static str> {
    if m.state == "awaiting_permission" && was != "awaiting_permission" {
        Some("Needs you: it is waiting for your answer.")
    } else if m.turn_ended_at > ended && m.state != "running" && !looping {
        Some("Finished its turn.")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(state: &str, ended: i64) -> Meta {
        Meta { state: state.into(), turn_ended_at: ended, ..Default::default() }
    }

    #[test]
    fn only_a_change_is_announced() {
        assert_eq!(change("running", 0, &meta("awaiting_permission", 0), false), Some("Needs you: it is waiting for your answer."));
        // Still waiting on the same question: said once.
        assert_eq!(change("awaiting_permission", 0, &meta("awaiting_permission", 0), false), None);
        assert_eq!(change("running", 5, &meta("idle", 9), false), Some("Finished its turn."));
        // A loop's lap is not a finish.
        assert_eq!(change("running", 5, &meta("idle", 9), true), None);
        assert_eq!(change("idle", 9, &meta("idle", 9), false), None);
    }
}
