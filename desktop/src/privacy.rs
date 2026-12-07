// The Privacy & Security panes of a Mac's System Settings, opened from one
// place: Settings > Voice, the welcome deck, the shortcut watcher's note,
// the capture notice and the mic's error line all call `open`, so they all
// behave the same.
//
// Apple documents none of these addresses. macOS 13 renamed System
// Preferences to System Settings and gave Privacy & Security a new
// identifier (`com.apple.settings.PrivacySecurity.extension`); the old one
// (`com.apple.preference.security`) has been redirected since, but nothing
// promises it still is on the release a person runs. So each pane is tried
// in the form this release's own settings app was built for first (the new
// one from macOS 13), then the other form, then Privacy & Security itself,
// then System Settings, with `/usr/bin/open`, which exits non-zero for an
// address nothing on this Mac handles. The first that opens wins.
//
// Off a Mac there is nothing to open, and `open` does nothing.

/// A pane under Privacy & Security.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Microphone,
    ScreenRecording,
    Accessibility,
}

/// Privacy & Security since macOS 13 (System Settings).
const NEW: &str = "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension";
/// Security & Privacy before it (System Preferences), still redirected.
const OLD: &str = "x-apple.systempreferences:com.apple.preference.security";
/// System Settings itself, the last resort.
const SETTINGS: &str = "x-apple.systempreferences:";

impl Pane {
    /// The anchor both forms of the address take for this pane.
    fn anchor(self) -> &'static str {
        match self {
            Pane::Microphone => "Privacy_Microphone",
            Pane::ScreenRecording => "Privacy_ScreenCapture",
            Pane::Accessibility => "Privacy_Accessibility",
        }
    }

    /// What the pane is called in System Settings.
    pub fn name(self) -> &'static str {
        match self {
            Pane::Microphone => "Microphone",
            Pane::ScreenRecording => "Screen Recording",
            Pane::Accessibility => "Accessibility",
        }
    }

    /// Where a person finds the pane by hand, for a sentence.
    pub fn path(self) -> String {
        format!("System Settings > Privacy & Security > {}", self.name())
    }

    /// The addresses tried on macOS `major`, in order (None: not known,
    /// taken as a current release).
    pub fn urls(self, major: Option<u32>) -> [String; 4] {
        let a = self.anchor();
        let (first, second) = if major.is_some_and(|m| m < 13) { (OLD, NEW) } else { (NEW, OLD) };
        [format!("{first}?{a}"), format!("{second}?{a}"), first.to_string(), SETTINGS.to_string()]
    }
}

/// Opens the pane, off the UI thread (`open` waits for Launch Services).
pub fn open(pane: Pane) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let spawned = std::thread::Builder::new().name("kunai-privacy-pane".into()).spawn(move || {
        if let Err(tried) = open_first(&pane.urls(macos_major()), run_open) {
            eprintln!("kunai: could not open {}: {tried}", pane.path());
        }
    });
    if let Err(e) = spawned {
        eprintln!("kunai: could not open {}: {e}", pane.path());
    }
}

/// This Mac's major version ("15.4.1" is 15).
fn macos_major() -> Option<u32> {
    let out = std::process::Command::new("/usr/bin/sw_vers").arg("-productVersion").output().ok()?;
    major_of(&String::from_utf8_lossy(&out.stdout))
}

fn major_of(version: &str) -> Option<u32> {
    version.trim().split('.').next()?.parse().ok()
}

/// `/usr/bin/open <url>`: whether it opened.
fn run_open(url: &str) -> Result<(), String> {
    let out = std::process::Command::new("/usr/bin/open").arg(url).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() { out.status.to_string() } else { err })
    }
}

/// Tries each address until one opens; the error names every refusal.
fn open_first(urls: &[String], mut try_one: impl FnMut(&str) -> Result<(), String>) -> Result<String, String> {
    let mut refused = Vec::new();
    for url in urls {
        match try_one(url) {
            Ok(()) => return Ok(url.clone()),
            Err(e) => refused.push(format!("{url}: {e}")),
        }
    }
    Err(refused.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_pane_tries_the_new_address_first_then_the_old() {
        assert_eq!(
            Pane::Microphone.urls(Some(27)),
            [
                "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_Microphone".to_string(),
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone".to_string(),
                "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension".to_string(),
                "x-apple.systempreferences:".to_string(),
            ]
        );
        assert!(Pane::ScreenRecording.urls(None)[0].ends_with("PrivacySecurity.extension?Privacy_ScreenCapture"));
        assert!(Pane::Accessibility.urls(None)[1].ends_with("com.apple.preference.security?Privacy_Accessibility"));
        // Before System Settings, the old form is the one that release knows.
        assert!(Pane::Microphone.urls(Some(12))[0].ends_with("com.apple.preference.security?Privacy_Microphone"));
        assert_eq!(major_of("15.4.1\n"), Some(15));
        assert_eq!(major_of("27.0"), Some(27));
        assert_eq!(major_of(""), None);
        assert_eq!(Pane::Microphone.path(), "System Settings > Privacy & Security > Microphone");
    }

    #[test]
    fn the_first_address_that_opens_wins() {
        let urls = Pane::ScreenRecording.urls(None);
        let mut tried = Vec::new();
        let got = open_first(&urls, |u| {
            tried.push(u.to_string());
            if tried.len() < 2 { Err("no handler".into()) } else { Ok(()) }
        });
        assert_eq!(got, Ok(urls[1].clone()));
        assert_eq!(tried.len(), 2);

        let none = open_first(&urls, |_| Err("refused".into())).unwrap_err();
        assert_eq!(none.matches("refused").count(), 4);
    }
}
