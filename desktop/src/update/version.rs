// What this build is, what it would update to, and whether it may update
// itself at all. All of it is plain values in and out, so every case is a
// test; the questions about the running process are answered once in mod.rs.

use std::path::{Component, Path};

/// The version this build was stamped with (build.rs): a tag such as
/// "v1.4.0" on stable, "nightly-<commit>" on nightly, `git describe` for a
/// development build.
pub const VERSION: &str = env!("KUNAI_DESKTOP_BUILD_VERSION");
/// "stable" or "nightly": which release this build follows.
pub const CHANNEL: &str = env!("KUNAI_DESKTOP_BUILD_CHANNEL");
/// Whether a release build stamped it (CI or the Mac publish script). A build
/// nobody stamped is somebody's own, and never replaces itself.
pub const STAMPED: bool = {
    let b = env!("KUNAI_DESKTOP_BUILD_STAMPED").as_bytes();
    b.len() == 1 && b[0] == b'1'
};

/// The release asset that carries this app for an OS and architecture (the
/// names `std::env::consts` uses), or None where no build is published.
pub fn asset_for(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("macos", "aarch64") => Some("kunai-desktop-macos-arm64.zip"),
        ("windows", "x86_64") => Some("kunai-desktop-windows-x64.zip"),
        ("linux", "x86_64") => Some("kunai-desktop-linux-x64.tar.gz"),
        _ => None,
    }
}

/// Whether `latest` should replace `current` on a channel. Nightly builds are
/// named by commit, so any difference is a newer one; stable compares the
/// version numbers, so an uncertain comparison never updates.
pub fn newer(current: &str, latest: &str, channel: &str) -> bool {
    crate::api::settings::update_available(current, latest, channel)
}

/// Everything that decides whether this copy may replace itself.
#[derive(Clone, Debug)]
pub struct Facts<'a> {
    pub exe: &'a Path,
    pub os: &'a str,
    pub arch: &'a str,
    pub stamped: bool,
    /// KUNAI_NO_SELF_UPDATE is set.
    pub env_off: bool,
}

/// Why this copy must not update itself, or None when it may. Said as a
/// reason because Settings shows it: "off" with no why reads as broken.
pub fn refusal(f: &Facts) -> Option<&'static str> {
    if f.env_off {
        return Some("turned off by KUNAI_NO_SELF_UPDATE");
    }
    if !f.stamped {
        return Some("a development build updates by being rebuilt");
    }
    if asset_for(f.os, f.arch).is_none() {
        return Some("no builds are published for this computer");
    }
    if in_build_folder(f.exe) {
        return Some("it runs from a build folder");
    }
    if f.os == "macos" {
        let s = f.exe.to_string_lossy();
        if !s.contains(".app/Contents/MacOS/") {
            return Some("it is not running from kunai.app");
        }
        if s.starts_with("/Volumes/") || s.contains("/AppTranslocation/") {
            return Some("move kunai to Applications first");
        }
    }
    None
}

/// Whether a program sits in a cargo build folder: `target/debug`,
/// `target/release`, or `target/<triple>/...`.
pub fn in_build_folder(exe: &Path) -> bool {
    let parts: Vec<String> = exe
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    parts.windows(2).any(|w| {
        w[0].starts_with("target") && (matches!(w[1].as_str(), "debug" | "release") || w[1].contains("-apple-") || w[1].contains("-linux-") || w[1].contains("-windows-"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn facts(exe: &Path, os: &'static str) -> Facts<'static> {
        let exe: &'static Path = Box::leak(exe.to_path_buf().into_boxed_path());
        Facts { exe, os, arch: if os == "macos" { "aarch64" } else { "x86_64" }, stamped: true, env_off: false }
    }

    #[test]
    fn each_platform_has_one_asset_name() {
        assert_eq!(asset_for("macos", "aarch64"), Some("kunai-desktop-macos-arm64.zip"));
        assert_eq!(asset_for("windows", "x86_64"), Some("kunai-desktop-windows-x64.zip"));
        assert_eq!(asset_for("linux", "x86_64"), Some("kunai-desktop-linux-x64.tar.gz"));
        assert_eq!(asset_for("macos", "x86_64"), None, "no Intel Mac build");
        assert_eq!(asset_for("linux", "aarch64"), None);
        // Every name keeps the prefix the nightly release carries across.
        for (o, a) in [("macos", "aarch64"), ("windows", "x86_64"), ("linux", "x86_64")] {
            assert!(asset_for(o, a).unwrap().starts_with("kunai-desktop-"));
        }
    }

    #[test]
    fn versions_compare_per_channel() {
        assert!(newer("v1.4.0", "v1.4.1", "stable"));
        assert!(newer("v1.4.9", "v1.10.0", "stable"), "numbers, not text");
        assert!(!newer("v1.4.1", "v1.4.1", "stable"));
        assert!(!newer("v1.5.0", "v1.4.1", "stable"), "never down");
        assert!(!newer("v1.4.0", "garbage", "stable"), "an uncertain comparison never updates");
        assert!(newer("nightly-aaaaaaaaaaaa", "nightly-bbbbbbbbbbbb", "nightly"));
        assert!(!newer("nightly-aaaaaaaaaaaa", "nightly-aaaaaaaaaaaa", "nightly"));
        assert!(!newer("nightly-a", "", "nightly"));
    }

    #[test]
    fn a_build_folder_is_recognised() {
        assert!(in_build_folder(Path::new("/home/me/kunai/desktop/target/debug/kunai-desktop")));
        assert!(in_build_folder(Path::new("/home/me/kunai/desktop/target/release/kunai-desktop")));
        assert!(in_build_folder(Path::new("/x/target/aarch64-apple-darwin/release/kunai-desktop")));
        assert!(in_build_folder(Path::new("/x/target-capture/debug/kunai-desktop")));
        assert!(!in_build_folder(Path::new("/opt/kunai-desktop/kunai-desktop")));
        assert!(!in_build_folder(Path::new("/home/me/targets/kunai-desktop")));
    }

    #[test]
    fn who_may_update_itself() {
        let installed = PathBuf::from("/home/me/.local/bin/kunai-desktop");
        assert_eq!(refusal(&facts(&installed, "linux")), None);
        let mut f = facts(&installed, "linux");
        f.stamped = false;
        assert!(refusal(&f).unwrap().contains("development"));
        let mut f = facts(&installed, "linux");
        f.env_off = true;
        assert!(refusal(&f).unwrap().contains("KUNAI_NO_SELF_UPDATE"));
        assert!(refusal(&facts(Path::new("/home/me/kunai/desktop/target/release/kunai-desktop"), "linux")).is_some());
        let mac = PathBuf::from("/Applications/kunai.app/Contents/MacOS/kunai");
        assert_eq!(refusal(&facts(&mac, "macos")), None);
        assert!(refusal(&facts(Path::new("/Volumes/kunai/kunai.app/Contents/MacOS/kunai"), "macos")).unwrap().contains("Applications"));
        assert!(refusal(&facts(Path::new("/usr/local/bin/kunai"), "macos")).is_some(), "a bare binary on a Mac is not the app");
        let win = PathBuf::from(r"C:\Users\me\AppData\Local\kunai\kunai-desktop.exe");
        assert_eq!(refusal(&facts(&win, "windows")), None);
    }
}
