// The Mac app carries kunai's server (Contents/MacOS/kunai-server) and is
// its updater (src/local/). Replacing the app replaces that file, but the
// server already running keeps the old one open: the system's KeepAlive only
// starts it again when it stops, which on a laptop that never reboots is
// never. So an app update leaves a note, and the server is restarted from the
// new app the first time nobody is in the middle of anything: restarting it
// ends every running session, so a turn in progress waits for the next
// check (every fifteen minutes) rather than being cut off.

use std::path::{Path, PathBuf};

fn note(work: &Path) -> PathBuf {
    work.join("server-restart-pending")
}

pub fn mark_pending(work: &Path) {
    let _ = std::fs::create_dir_all(work);
    let _ = std::fs::write(note(work), b"the app was updated; its server still runs the old build\n");
}

/// What to do about a pending restart, from what the server says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// No note: nothing to do.
    Nothing,
    /// The server on this Mac is not the app's (or none answers): the note
    /// is about nothing and goes.
    Forget,
    /// Sessions are working; ask again later.
    Wait,
    Restart,
}

pub fn decide(pending: bool, stats: Option<&str>, working: Option<usize>) -> Act {
    if !pending {
        return Act::Nothing;
    }
    match stats {
        Some(body) if crate::local::handover::is_app_answer(body) => match working {
            Some(0) => Act::Restart,
            _ => Act::Wait,
        },
        // Not answering may be a restart already under way: KeepAlive starts
        // the new file, which is the point.
        _ => Act::Forget,
    }
}

/// Restarts the app's server if an update is waiting for it and nothing is
/// working. Returns what it did, for the log.
pub fn move_forward(work: &Path) -> Act {
    let pending = note(work).exists();
    if !pending || !cfg!(target_os = "macos") || crate::local::bundled_server().is_none() {
        if pending {
            let _ = std::fs::remove_file(note(work));
        }
        return Act::Nothing;
    }
    let port = crate::local::PORT;
    let stats = crate::local::system::get(&crate::local::stats_url(port));
    let working = crate::api::rest::Client::new(&format!("http://127.0.0.1:{port}"))
        .sessions()
        .ok()
        .map(|m| crate::local::state::working(m.iter().map(|s| s.state.as_str())));
    let act = decide(true, stats.as_deref(), working);
    match act {
        Act::Restart => {
            let Some(paths) = crate::local::paths() else { return Act::Wait };
            match crate::local::system::launchctl(&["kickstart", "-k", &paths.service_target(crate::local::LABEL)]) {
                Ok(()) => {
                    let _ = std::fs::remove_file(note(work));
                    eprintln!("kunai: restarted the server on the updated app's build");
                }
                Err(e) => eprintln!("kunai: could not restart the server after the update: {e}"),
            }
        }
        Act::Forget => {
            let _ = std::fs::remove_file(note(work));
        }
        Act::Wait | Act::Nothing => {}
    }
    act
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: &str = r#"{"kunai_version":"v1","updated_by":"app"}"#;

    #[test]
    fn the_server_moves_forward_only_when_nothing_is_working() {
        assert_eq!(decide(false, Some(APP), Some(0)), Act::Nothing);
        assert_eq!(decide(true, Some(APP), Some(0)), Act::Restart);
        assert_eq!(decide(true, Some(APP), Some(2)), Act::Wait, "a turn in progress is never cut off");
        assert_eq!(decide(true, Some(APP), None), Act::Wait, "cannot tell: ask again later");
        assert_eq!(decide(true, Some(r#"{"kunai_version":"v1"}"#), Some(0)), Act::Forget, "somebody else's server is left alone");
        assert_eq!(decide(true, None, None), Act::Forget);
    }
}
