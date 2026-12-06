// Where a picture goes, decided before the overlay opens so the card can
// name it: a destination that is a surprise is a message sent to the wrong
// conversation.
//
// The session open in the main window, since that is the one being worked
// in; else the live session on the chosen machine that was busy most
// recently; else a new session, started in the folder a new session from the
// home screen would use.

use crate::api::wire::Meta;

#[derive(Clone, Debug, PartialEq)]
pub enum Dest {
    /// A live session, by id, on `machine` ("" is the hub).
    Session { id: String, title: String, machine: String },
    /// No live session: start one in `folder` on `machine`.
    New { machine: String, folder: String },
    /// Nothing to send to and nowhere to start one.
    Nowhere,
}

impl Dest {
    /// The card's "To ..." line.
    pub fn line(&self) -> String {
        match self {
            Dest::Session { title, .. } => format!("To {title}"),
            Dest::New { folder, .. } => {
                let name = crate::api::chat::project_name(folder).unwrap_or_else(|| folder.clone());
                format!("To a new session in {name}")
            }
            Dest::Nowhere => "No session to send to: pick a folder in kunai first".into(),
        }
    }
}

/// When a session was last doing something, for "most recent".
fn last_active(m: &Meta) -> i64 {
    m.turn_ended_at.max(m.turn_started_at)
}

fn title_of(m: &Meta) -> String {
    let t = m.title.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() {
        crate::api::chat::project_name(&m.cwd).unwrap_or_else(|| "New session".into())
    } else {
        crate::api::chat::display_title(&t)
    }
}

/// Chooses the destination. `open` is the main window's session, `machine`
/// the one new sessions start on, `folder` where a new one would start.
pub fn choose(open: Option<&str>, live: &[Meta], machine: &str, folder: Option<&str>) -> Dest {
    // A review reads code and answers in findings; a picture is not for it.
    let usable = |m: &&Meta| !m.review;
    let to = |m: &Meta| Dest::Session { id: m.id.clone(), title: title_of(m), machine: m.machine.clone() };
    if let Some(m) = open.and_then(|id| live.iter().filter(usable).find(|m| m.id == id)) {
        return to(m);
    }
    // The newest wins; on a tie (nothing has run yet) the later in the list.
    if let Some(m) = live.iter().filter(usable).filter(|m| m.machine == machine).max_by_key(|m| last_active(m)) {
        return to(m);
    }
    match folder.filter(|f| !f.trim().is_empty()) {
        Some(f) => Dest::New { machine: machine.to_string(), folder: f.to_string() },
        None => Dest::Nowhere,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(id: &str, machine: &str, title: &str, at: i64) -> Meta {
        Meta { id: id.into(), machine: machine.into(), title: title.into(), turn_ended_at: at, cwd: "/home/me/kunai".into(), ..Default::default() }
    }

    #[test]
    fn the_open_session_wins() {
        let live = vec![m("a", "", "Older", 1), m("b", "", "Newer", 9)];
        assert_eq!(choose(Some("a"), &live, "", None), Dest::Session { id: "a".into(), title: "Older".into(), machine: "".into() });
    }

    #[test]
    fn else_the_most_recent_live_session_on_the_chosen_machine() {
        let live = vec![m("a", "", "Hub old", 1), m("b", "mac", "Mac new", 50), m("c", "", "Hub new", 9)];
        assert!(matches!(choose(None, &live, "", None), Dest::Session { id, .. } if id == "c"));
        assert!(matches!(choose(None, &live, "mac", None), Dest::Session { id, .. } if id == "b"));
        // An open id that is no longer live falls through to the same rule.
        assert!(matches!(choose(Some("gone"), &live, "", None), Dest::Session { id, .. } if id == "c"));
    }

    #[test]
    fn a_review_is_never_the_destination() {
        let mut r = m("r", "", "Review #7", 99);
        r.review = true;
        let live = vec![r, m("a", "", "Work", 1)];
        assert!(matches!(choose(Some("r"), &live, "", None), Dest::Session { id, .. } if id == "a"));
    }

    #[test]
    fn with_nothing_live_a_new_session_starts_in_the_default_folder() {
        let d = choose(None, &[m("b", "mac", "Mac", 5)], "", Some("/home/me/kunai"));
        assert_eq!(d, Dest::New { machine: "".into(), folder: "/home/me/kunai".into() });
        assert_eq!(d.line(), "To a new session in kunai");
        assert_eq!(choose(None, &[], "", None), Dest::Nowhere);
    }

    #[test]
    fn an_untitled_session_is_named_by_its_folder() {
        let d = choose(None, &[m("a", "", "  ", 1)], "", None);
        assert_eq!(d.line(), "To kunai");
    }
}
