// Where this person's folders are, per platform.
//
// Unix has HOME and the XDG variables; Windows has neither as a rule, so its
// profile and its roaming application-data folder come from USERPROFILE and
// APPDATA. Everything that used to read HOME directly asks here instead, so a
// Windows build never ends up writing its settings into the temp folder.

use std::path::PathBuf;

fn var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// The home folder: HOME, or on Windows the profile folder.
pub fn home() -> Option<PathBuf> {
    var("HOME").or_else(|| if cfg!(windows) { var("USERPROFILE") } else { None })
}

/// The home folder as text, for code that compares or joins strings.
pub fn home_string() -> Option<String> {
    home().map(|h| h.to_string_lossy().into_owned())
}

/// Where the app keeps its settings: Application Support on a Mac,
/// %APPDATA% on Windows, XDG_CONFIG_HOME (or ~/.config) elsewhere.
pub fn config_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        return var("APPDATA").or_else(|| home().map(|h| h.join("AppData").join("Roaming"))).map(|d| d.join("kunai-desktop"));
    }
    let home = home()?;
    Some(if cfg!(target_os = "macos") {
        home.join("Library/Application Support/kunai-desktop")
    } else {
        var("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config")).join("kunai-desktop")
    })
}

/// Where the app keeps its own data: the settings folder on a Mac and on
/// Windows, XDG_DATA_HOME (or ~/.local/share) elsewhere.
pub fn data_dir() -> Option<PathBuf> {
    if cfg!(windows) || cfg!(target_os = "macos") {
        return config_dir();
    }
    let home = home()?;
    Some(var("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share")).join("kunai-desktop"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_and_data_folders_are_named_for_the_app() {
        if let Some(d) = config_dir() {
            assert!(d.ends_with("kunai-desktop"));
        }
        if let Some(d) = data_dir() {
            assert!(d.ends_with("kunai-desktop"));
        }
    }
}
