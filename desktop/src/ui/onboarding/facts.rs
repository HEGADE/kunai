// What the welcome deck says about this computer, read from the real thing:
// whether kunai's server answers and starts at login, which Claude Code and
// which accounts it drives, and whether the microphone and the screen are
// already allowed. Read once, off the UI thread, when the deck opens.
//
// Also the permission requests the deck makes (microphone, and on a Mac
// Screen Recording and Accessibility), and the restart a Screen Recording
// grant needs.

use crate::api::settings::{AccountInfo, Api, MachineStats, req};

/// Where a permission stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Grant {
    /// Not asked yet, or asked and not answered.
    #[default]
    NotYet,
    /// Asked, and the system is waiting on the person (Screen Recording is
    /// granted in System Settings, not in a prompt).
    Asking,
    Granted,
    /// Refused: the person has to change it in the system's settings.
    Denied,
}

/// One line of the deck's checks: ticked, or a plain sentence about what is
/// missing and what to do.
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub ok: bool,
    pub text: String,
}

impl Check {
    pub fn ok(text: impl Into<String>) -> Check {
        Check { ok: true, text: text.into() }
    }
    pub fn missing(text: impl Into<String>) -> Check {
        Check { ok: false, text: text.into() }
    }
}

/// Everything the deck shows about this computer.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// False until the first read finishes; the cards say "checking" till then.
    pub read: bool,
    /// Card 2: the server.
    pub server: Vec<Check>,
    /// Card 3: Claude Code and its accounts.
    pub claude: Vec<Check>,
    pub mic: Grant,
    /// None where there is no such permission (Linux, Windows).
    pub screen: Option<Grant>,
    /// Accessibility, which lets a key alone (Right Option) be seen from
    /// any app. None where there is no such permission.
    pub access: Option<Grant>,
}

impl Facts {
    /// What a picture of the deck shows: everything in order.
    pub fn fixture(granted: bool) -> Facts {
        let g = if granted { Grant::Granted } else { Grant::NotYet };
        Facts {
            read: true,
            server: vec![Check::ok("server running"), Check::ok(at_login_line())],
            claude: vec![Check::ok("claude 2.1.325"), Check::ok("signed in \u{b7} work, personal")],
            mic: g,
            screen: Some(g),
            access: Some(g),
        }
    }
}

/// Reads the facts against `server`. Blocking: call it off the UI thread.
pub fn read(server: &str) -> Facts {
    let api = Api::new(server);
    let stats: Result<MachineStats, _> = api.fetch(&req::stats());
    let local = is_loopback(server);
    let mut server_lines = Vec::new();
    let mut claude = Vec::new();
    match &stats {
        Ok(_) if local => server_lines.push(Check::ok("server running")),
        Ok(_) => server_lines.push(Check::ok(format!("server running at {}", host_of(server)))),
        Err(_) => server_lines.push(Check::missing(format!(
            "kunai's server is not answering at {}. Run install.sh, or set the server in Settings.",
            host_of(server)
        ))),
    }
    if local && stats.is_ok() {
        match starts_at_login() {
            Some(true) => server_lines.push(Check::ok(at_login_line())),
            Some(false) => server_lines.push(Check::missing("it does not start at login yet; install.sh sets that up")),
            None => {}
        }
    }
    if let Ok(s) = &stats {
        if s.claude_version.trim().is_empty() {
            claude.push(Check::missing("Claude Code is not installed on the server's machine. Install it, then reopen kunai."));
        } else {
            claude.push(Check::ok(format!("claude {}", version_only(&s.claude_version))));
        }
        let accounts: Vec<AccountInfo> = api.fetch(&req::accounts()).unwrap_or_default();
        let ready: Vec<&str> = accounts.iter().filter(|a| a.ready).map(|a| a.name.as_str()).collect();
        if ready.is_empty() {
            claude.push(Check::missing("no account is signed in. Run claude once to sign in, or add one in Settings > Accounts."));
        } else {
            claude.push(Check::ok(format!("signed in \u{b7} {}", ready.join(", ").to_lowercase())));
        }
    } else {
        claude.push(Check::missing("cannot tell until kunai's server answers"));
    }
    Facts { read: true, server: server_lines, claude, mic: mic_status(), screen: screen_status(), access: access_status() }
}

/// The tick for a server that starts when this person logs in.
fn at_login_line() -> &'static str {
    if cfg!(target_os = "macos") { "starts with your Mac" } else { "starts at login" }
}

/// "2.1.325 (Claude Code)" as "2.1.325".
fn version_only(v: &str) -> &str {
    v.split_whitespace().next().unwrap_or(v)
}

fn is_loopback(server: &str) -> bool {
    let h = host_of(server);
    let h = h.split(':').next().unwrap_or("");
    h == "localhost" || h.starts_with("127.") || h == "[::1]" || h.ends_with(".localhost")
}

fn host_of(server: &str) -> String {
    server.split("://").nth(1).unwrap_or(server).trim_end_matches('/').to_string()
}

/// Whether kunai's server is set to start when this person logs in: the
/// app's own background agent or install.sh's on a Mac, a systemd user
/// service on Linux. None where there is nothing to look at.
fn starts_at_login() -> Option<bool> {
    let home = crate::userdirs::home()?;
    if cfg!(target_os = "macos") {
        let app = crate::local::appservice::status() == crate::local::appservice::Status::Enabled;
        let paths = crate::local::paths()?;
        Some(app || paths.old_plist().exists() || paths.fallback_plist().exists())
    } else if cfg!(target_os = "linux") {
        let wants = home.join(".config/systemd/user/default.target.wants");
        Some(["kunai.service", "kunai-nightly.service"].iter().any(|s| wants.join(s).exists()))
    } else {
        None
    }
}

/// Screen Recording, where it exists (a Mac).
pub fn screen_status() -> Option<Grant> {
    if !cfg!(target_os = "macos") && std::env::var_os("KUNAI_ONBOARDING_SCREEN").is_none() {
        return None;
    }
    Some(match kunai_capture::access() {
        kunai_capture::Access::Granted => Grant::Granted,
        kunai_capture::Access::Denied => Grant::Asking,
        kunai_capture::Access::Undetermined => Grant::NotYet,
    })
}

/// Asks for Screen Recording (the system shows its prompt once, then sends
/// the person to System Settings). Blocking.
pub fn request_screen() -> Grant {
    match kunai_capture::request_access() {
        kunai_capture::Access::Granted => Grant::Granted,
        _ => Grant::Asking,
    }
}

/// Accessibility, where it exists (a Mac). Never Denied: macOS only says
/// whether it is on.
pub fn access_status() -> Option<Grant> {
    #[cfg(target_os = "macos")]
    {
        Some(if crate::hotkey::modwatch::trusted() { Grant::Granted } else { Grant::NotYet })
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// Asks for Accessibility: the system's prompt the first time, and kunai
/// listed in the pane either way. Blocking.
pub fn request_access() -> Grant {
    #[cfg(target_os = "macos")]
    {
        if crate::hotkey::modwatch::ask_trust() { Grant::Granted } else { Grant::Asking }
    }
    #[cfg(not(target_os = "macos"))]
    {
        Grant::NotYet
    }
}

/// The microphone as the system has it. Only a Mac can say without opening
/// the device; elsewhere it is NotYet until the deck has opened it once.
pub fn mic_status() -> Grant {
    #[cfg(target_os = "macos")]
    {
        mac::mic_status()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Grant::NotYet
    }
}

/// Opens the microphone for a moment, which is what makes a Mac ask, and on
/// any system proves it opens. Blocking.
pub fn request_mic() -> Result<Grant, String> {
    use crate::voice::mic::{Capture, system};
    match Capture::start(system()) {
        Ok((mut cap, _chunks)) => {
            cap.stop();
            // On a Mac the device opens before the person answers the prompt,
            // so the answer is read from the system, and polled after.
            Ok(if cfg!(target_os = "macos") { mic_status() } else { Grant::Granted })
        }
        Err(crate::voice::VoiceError::MicDenied) => Ok(Grant::Denied),
        Err(e) => Err(e.explain().0),
    }
}

/// Starts this app again (a Screen Recording grant takes effect only in a
/// new process), the way an update restarts it.
pub fn restart(cx: &mut gpui::App) {
    let target = std::env::current_exe()
        .ok()
        .and_then(|exe| crate::update::install::plan(&exe, std::env::consts::OS).map(|p| p.target().to_path_buf()));
    match target.map(|t| crate::update::relaunch::spawn(&t)) {
        Some(Ok(())) => cx.quit(),
        _ => eprintln!("kunai: could not restart; quit and open kunai again"),
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::Grant;
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};

    #[link(name = "AVFoundation", kind = "framework")]
    unsafe extern "C" {
        static AVMediaTypeAudio: *const AnyObject;
    }

    /// `[AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio]`:
    /// 0 not determined, 1 restricted, 2 denied, 3 authorized.
    pub fn mic_status() -> Grant {
        let Some(cls) = AnyClass::get(c"AVCaptureDevice") else { return Grant::NotYet };
        // SAFETY: a class method taking the framework's own media type
        // constant and returning an NSInteger.
        let raw: isize = unsafe { msg_send![cls, authorizationStatusForMediaType: AVMediaTypeAudio] };
        match raw {
            3 => Grant::Granted,
            1 | 2 => Grant::Denied,
            _ => Grant::NotYet,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_loopback_server_is_this_computer() {
        assert!(is_loopback("http://127.0.0.1:8443"));
        assert!(is_loopback("http://kunai.localhost:8443/"));
        assert!(!is_loopback("https://hub.example.ts.net:8443"));
        assert_eq!(host_of("https://hub.example.ts.net:8443/"), "hub.example.ts.net:8443");
        assert_eq!(version_only("2.1.325 (Claude Code)"), "2.1.325");
    }
}
