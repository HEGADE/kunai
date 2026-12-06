// kunai's server on this computer, when this app carries one.
//
// The Mac app holds the server at kunai.app/Contents/MacOS/kunai-server, so
// installing the app is the whole install. On launch the app looks at what is
// already here and does one of a few things (state.rs):
//
//   nothing at all         register the app's server and start it
//   the app's own server   nothing
//   an install.sh server   offer to take it over (handover.rs), carrying its
//                          options across, keeping the old copy, and putting
//                          it back if the new one does not answer
//   anything else          leave it alone; the nightly install above all
//
// The server runs as the app's own background agent, registered with the
// system (appservice.rs), so it shows as the app's item in Login Items and
// keeps running when the app quits. Its launchd definition sits inside the
// signed app and so cannot hold anybody's own options; those live in
// ~/.kunai/server.json, which the server is pointed at by a fixed flag.
//
// Everything that decides (reading a plist, carrying options, choosing a
// state, the handover's steps and their undoing) is plain values in and out,
// tested here; only system.rs and appservice.rs touch the machine.

pub mod appservice;
pub mod handover;
pub mod legacy;
pub mod options;
pub mod plist;
pub mod state;
pub mod system;

use std::path::{Path, PathBuf};

/// The app's background agent. Never `com.kunai.*`, which install.sh owns.
pub const LABEL: &str = "dev.kunai.server";
/// Its definition's file name, in kunai.app/Contents/Library/LaunchAgents.
pub const PLIST_NAME: &str = "dev.kunai.server.plist";
/// The app's bundle identifier (scripts/mac-bundle.sh).
pub const APP_BUNDLE_ID: &str = "dev.kunai.desktop";
/// The definition the bundle carries, so a test can hold it to these names.
pub const BUNDLE_PLIST: &str = include_str!("../../assets/mac/dev.kunai.server.plist");
/// What the definition passes to -options-file; the server expands the ~.
pub const OPTIONS_ARG: &str = "~/.kunai/server.json";

/// install.sh's stable service, the only one the app ever takes over.
pub const OLD_LABEL: &str = "com.kunai.agent";
/// install.sh's nightly service, which the app never touches.
pub const NIGHTLY_LABEL: &str = "com.kunai.nightly";
/// The stable install's port; nightly's is 8444.
pub const PORT: u16 = 8443;
pub const NIGHTLY_PORT: u16 = 8444;

/// Where things are on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    pub home: PathBuf,
    pub uid: u32,
    /// The server inside this app, when this is the app.
    pub server_bin: Option<PathBuf>,
}

impl Paths {
    /// ~/.kunai: the stable install's data, which this never deletes.
    pub fn kunai_dir(&self) -> PathBuf {
        self.home.join(".kunai")
    }

    /// The options file the app's server reads (OPTIONS_ARG, expanded).
    pub fn options(&self) -> PathBuf {
        self.kunai_dir().join("server.json")
    }

    /// Where an old install's binary and service file are moved, never deleted.
    pub fn old_dir(&self) -> PathBuf {
        self.kunai_dir().join("old-server")
    }

    pub fn launch_agents(&self) -> PathBuf {
        self.home.join("Library/LaunchAgents")
    }

    /// install.sh's stable service file.
    pub fn old_plist(&self) -> PathBuf {
        self.launch_agents().join(format!("{OLD_LABEL}.plist"))
    }

    /// The app's agent written as an ordinary LaunchAgent: the fallback for
    /// when the system will not register it the app's way (appservice.rs).
    pub fn fallback_plist(&self) -> PathBuf {
        self.launch_agents().join(PLIST_NAME)
    }

    /// launchd's domain for this person's login.
    pub fn domain(&self) -> String {
        format!("gui/{}", self.uid)
    }

    pub fn service_target(&self, label: &str) -> String {
        format!("gui/{}/{label}", self.uid)
    }

    /// A path for people: the home folder as ~.
    pub fn tilde(&self, p: &Path) -> String {
        match p.strip_prefix(&self.home) {
            Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => p.display().to_string(),
        }
    }
}

/// The server's stats URL on this computer's loopback, which every kunai
/// serves whatever else it binds.
pub fn stats_url(port: u16) -> String {
    format!("http://127.0.0.1:{port}/api/stats")
}

/// The server inside this app: next to this program, in an .app bundle.
/// None when the app was not started from a bundle (a development build),
/// which is what keeps every part of this out of the way there.
pub fn bundled_server() -> Option<PathBuf> {
    // Only the Mac app carries a server. Elsewhere the app connects to one
    // that runs on its own, so none of the setup in this module applies.
    if !cfg!(target_os = "macos") {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    let p = exe.parent()?.join("kunai-server");
    (in_app_bundle(&p) && p.is_file()).then_some(p)
}

/// Whether the app may register a server from where it is. Not from the
/// disk image it came on (a background agent pointing into a volume that is
/// about to be ejected), and not from the randomised read-only copy macOS
/// runs a quarantined app from until it is moved: the agent would point at a
/// path that stops existing. Both are fixed by dragging it to Applications.
pub fn settled(server_bin: &Path) -> bool {
    let s = server_bin.to_string_lossy();
    !(s.starts_with("/Volumes/") || s.contains("/AppTranslocation/"))
}

/// Whether a path is inside an .app bundle's Contents.
pub fn in_app_bundle(p: &Path) -> bool {
    p.to_string_lossy().contains(".app/Contents/")
}

/// This computer's paths, for the person running the app.
pub fn paths() -> Option<Paths> {
    let home = std::env::var_os("HOME").map(PathBuf::from).filter(|h| !h.as_os_str().is_empty())?;
    Some(Paths { home, uid: system::uid(), server_bin: bundled_server() })
}

#[cfg(all(test, unix))]
pub(crate) fn test_paths() -> Paths {
    Paths { home: PathBuf::from("/Users/me"), uid: 501, server_bin: Some(PathBuf::from("/Applications/kunai.app/Contents/MacOS/kunai-server")) }
}

// Written in a Mac's paths, which is the only place this runs.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn paths_are_where_install_sh_and_the_server_put_things() {
        let p = test_paths();
        assert_eq!(p.options(), PathBuf::from("/Users/me/.kunai/server.json"));
        assert_eq!(p.old_dir(), PathBuf::from("/Users/me/.kunai/old-server"));
        assert_eq!(p.old_plist(), PathBuf::from("/Users/me/Library/LaunchAgents/com.kunai.agent.plist"));
        assert_eq!(p.service_target(OLD_LABEL), "gui/501/com.kunai.agent");
        assert_eq!(p.tilde(&p.options()), "~/.kunai/server.json");
        assert_eq!(p.tilde(Path::new("/opt/x")), "/opt/x");
        // The flag the bundled definition passes is the same file.
        assert_eq!(OPTIONS_ARG.replacen("~", "/Users/me", 1), p.options().display().to_string());
    }

    #[test]
    fn never_from_the_disk_image_or_a_translocated_copy() {
        assert!(settled(Path::new("/Applications/kunai.app/Contents/MacOS/kunai-server")));
        assert!(settled(Path::new("/Users/me/Applications/kunai.app/Contents/MacOS/kunai-server")));
        assert!(!settled(Path::new("/Volumes/kunai/kunai.app/Contents/MacOS/kunai-server")));
        assert!(!settled(Path::new("/private/var/folders/x/T/AppTranslocation/ABC/d/kunai.app/Contents/MacOS/kunai-server")));
    }

    #[test]
    fn only_a_bundle_counts_as_the_app() {
        assert!(in_app_bundle(Path::new("/Applications/kunai.app/Contents/MacOS/kunai-server")));
        assert!(!in_app_bundle(Path::new("/Users/me/kunai/desktop/target/release/kunai-server")));
    }
}
