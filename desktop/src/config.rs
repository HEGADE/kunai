// The desktop app's own settings: things about this app on this computer,
// which is why they live here and not on the kunai server (a shortcut you
// press on your Mac means nothing to the machine the agent runs on).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The shortcut that opens the quick panel from anywhere, written the way
    /// it is registered ("cmd+shift+space"). Empty turns it off.
    pub quick_shortcut: String,
    /// Sidebar sections the person closed: "m:<machine>" and "f:<machine>/<folder>".
    pub collapsed: Vec<String>,
    /// Sidebar sections the person opened by hand, against a default that
    /// would close them (a folder untouched for a week). Same keys.
    pub expanded: Vec<String>,
    /// The keys held to talk into the box, spelled like the shortcut. Empty
    /// turns holding a key off (the mic button still works).
    pub voice_hold_key: String,
    /// The last four characters of the saved voice key, to show which key it
    /// is. The key itself is in the Keychain (src/voice/key.rs), never here.
    pub voice_key_end: String,
    /// The keys held to point at something on screen and send it ("point
    /// at it"), spelled like the quick panel's. Empty turns it off.
    pub capture_shortcut: String,
    /// The kunai this app reads its machines from, typed in Settings > This
    /// app. Empty means this computer's own. A --server flag or KUNAI_SERVER
    /// overrides it for one run.
    pub server: String,
    /// Whether the app downloads and installs its own updates (src/update/).
    /// Check now in Settings still works with it off.
    pub auto_update: bool,
    /// Whether the welcome deck (ui/onboarding) has been finished or skipped.
    /// A file written before the deck existed has no such field and reads as
    /// true here, since its owner is already using the app; only a computer
    /// with no file at all (or one the deck marked as started) sees it.
    pub onboarded: bool,
    /// The app's few small sounds (the welcome deck's swoosh). Off is silent.
    pub sounds: bool,
    /// The welcome card to come back to after the deck restarts the app
    /// (a Screen Recording grant needs one). 0 once it is finished.
    pub onboarding_card: usize,
    /// "light", "dark", or "system" to follow the computer's own setting.
    /// Light unless the person picked something: the app never opens dark
    /// because the computer is dark. The key used to be `appearance` with a
    /// "system" default, and every config saved by that build carries the
    /// default rather than a choice, so it is deliberately not read.
    pub theme: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            quick_shortcut: default_shortcut().to_string(),
            collapsed: Vec::new(),
            expanded: Vec::new(),
            voice_hold_key: crate::voice::default_hold_key().to_string(),
            voice_key_end: String::new(),
            capture_shortcut: default_capture_shortcut().to_string(),
            server: String::new(),
            auto_update: true,
            onboarded: true,
            sounds: true,
            onboarding_card: 0,
            theme: "light".into(),
        }
    }
}

/// Command+Shift+Space on a Mac (Command+Space is Spotlight's), Ctrl+Shift+Space
/// elsewhere: the same keys that open the panel inside the app.
pub fn default_shortcut() -> &'static str {
    if cfg!(target_os = "macos") { "cmd+shift+space" } else { "ctrl+shift+space" }
}

/// Option+Shift+Space on a Mac, Alt+Shift+Space elsewhere: beside the
/// voice key (Option+Space) and the quick panel, and held like the voice key.
pub fn default_capture_shortcut() -> &'static str {
    "alt+shift+space"
}

/// Where the file lives: the platform's place for an app's settings.
pub fn path() -> Option<PathBuf> {
    Some(crate::userdirs::config_dir()?.join("config.json"))
}

/// The saved settings, or the defaults when there are none. A file that does
/// not parse is reported and ignored rather than fatal: a typo in an optional
/// file must not stop the app from opening.
pub fn load() -> Config {
    let Some(p) = path() else { return Config::default() };
    match std::fs::read(&p) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            eprintln!("kunai: ignoring {}: {e}", p.display());
            Config::default()
        }),
        Err(_) => Config::default(),
    }
}

/// Whether this computer should see the welcome deck: no settings file yet
/// (a first run), or one the deck itself marked as started and not finished.
/// Somebody who already pointed the app at a server is past it either way.
pub fn needs_onboarding() -> bool {
    let Some(p) = path() else { return false };
    if !p.exists() {
        return true;
    }
    let c = load();
    !c.onboarded && c.server.is_empty()
}

/// Marks the deck as started (so quitting halfway shows it again) or done.
pub fn set_onboarded(done: bool) {
    let mut c = load();
    c.onboarded = done;
    if done {
        c.onboarding_card = 0;
    }
    if let Err(e) = save(&c) {
        eprintln!("kunai: could not save the app's settings: {e}");
    }
}

pub fn save(config: &Config) -> std::io::Result<()> {
    let Some(p) = path() else { return Err(std::io::Error::other("no home directory")) };
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let body = serde_json::to_vec_pretty(config).map_err(std::io::Error::other)?;
    // Written whole and swapped in, so a crash mid-write cannot leave half a file.
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, body)?;
    std::fs::rename(tmp, p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_field_takes_its_default() {
        let c: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(c.quick_shortcut, default_shortcut());
        assert!(c.auto_update, "updates are on unless turned off");
        let c: Config = serde_json::from_str(r#"{"quick_shortcut":"alt+space"}"#).unwrap();
        assert_eq!(c.quick_shortcut, "alt+space");
    }

    #[test]
    fn a_file_from_before_the_welcome_deck_counts_as_onboarded() {
        let c: Config = serde_json::from_str(r#"{"server":""}"#).unwrap();
        assert!(c.onboarded && c.sounds);
        let c: Config = serde_json::from_str(r#"{"onboarded":false}"#).unwrap();
        assert!(!c.onboarded);
    }

    #[test]
    fn the_app_opens_light_until_somebody_picks_dark() {
        use crate::ui::appearance::Choice;
        let c: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(Choice::parse(&c.theme), Choice::Light, "a new install opens light");
        // The build that shipped dark mode saved its "system" default under
        // `appearance`; that was never a choice, so it must not turn a dark
        // Mac's kunai dark after the update.
        let c: Config = serde_json::from_str(r#"{"appearance":"system"}"#).unwrap();
        assert_eq!(Choice::parse(&c.theme), Choice::Light);
        let c: Config = serde_json::from_str(r#"{"theme":"dark"}"#).unwrap();
        assert_eq!(Choice::parse(&c.theme), Choice::Dark);
        let c: Config = serde_json::from_str(r#"{"theme":"system"}"#).unwrap();
        assert_eq!(Choice::parse(&c.theme), Choice::System);
    }
}
