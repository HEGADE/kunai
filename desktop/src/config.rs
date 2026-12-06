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
    /// The keys held to talk into the box, spelled like the shortcut. Empty
    /// turns holding a key off (the mic button still works).
    pub voice_hold_key: String,
    /// The last four characters of the saved voice key, to show which key it
    /// is. The key itself is in the Keychain (src/voice/key.rs), never here.
    pub voice_key_end: String,
    /// The keys held to point at something on screen and send it ("point
    /// at it"), spelled like the quick panel's. Empty turns it off.
    pub capture_shortcut: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            quick_shortcut: default_shortcut().to_string(),
            collapsed: Vec::new(),
            voice_hold_key: crate::voice::default_hold_key().to_string(),
            voice_key_end: String::new(),
            capture_shortcut: default_capture_shortcut().to_string(),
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
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let dir = if cfg!(target_os = "macos") {
        home.join("Library/Application Support/kunai-desktop")
    } else {
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config")).join("kunai-desktop")
    };
    Some(dir.join("config.json"))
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
        let c: Config = serde_json::from_str(r#"{"quick_shortcut":"alt+space"}"#).unwrap();
        assert_eq!(c.quick_shortcut, "alt+space");
    }
}
