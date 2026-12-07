// The Deepgram key, kept on this computer only.
//
// It goes where the system keeps passwords, through GPUI's own credentials
// calls (already in the app, nothing added): the login Keychain on a Mac, the
// Secret Service on Linux. When that store refuses (a Linux machine with no
// Secret Service running, or a Mac whose Keychain will not take a new item),
// the key goes to a file in the app's config folder that only its owner can
// read (0600) instead, and Settings says so and why. Reading tries that file
// first, then the store.
//
// A Mac refusal seen in the wild: "keychain Create failed with OSStatus
// 100002". That is not one of Security's own (negative) codes: Security
// reports a Unix errno as 100000 plus the errno (Apple's QA1499), so 100002
// is ENOENT, "No such file or directory". GPUI's write is an Internet
// password with no keychain named, which goes to the default (login)
// keychain, so the likeliest reading is that the default keychain's file is
// missing or points somewhere that no longer exists. `refusal` turns such a
// code into words. The key is never sent to a kunai server, never logged, and never
// shown again once saved: the settings file keeps only its last four
// characters, so Settings can say which key it is without reading it.
//
// The key is read once, on the first hold, and kept in memory for the life
// of the app, so holding the mic never waits on the Keychain twice.

use gpui::{App, AsyncApp, Task};
use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Duration;

const URL: &str = "https://api.deepgram.com";
const USER: &str = "kunai-voice";
/// The system store answers quickly or not at all (no Secret Service on the
/// session bus can mean a call that never returns).
const STORE_WAIT: Duration = Duration::from_secs(4);

thread_local! {
    static KEY: RefCell<Option<String>> = const { RefCell::new(None) };
    static END: RefCell<Option<Option<String>>> = const { RefCell::new(None) };
}

/// Where a saved key went, for Settings to say.
#[derive(Clone, Debug, PartialEq)]
pub enum Stored {
    /// The Keychain or the Secret Service.
    System,
    /// The 0600 file, because the system's store refused: why, in words.
    File { refused: String },
}

/// What the system's password store is called here.
pub fn store_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "the Keychain"
    } else if cfg!(windows) {
        "Credential Manager"
    } else {
        "the system's password store"
    }
}

/// Whether the saved key is in the private file rather than the system's
/// store (read from the disk, so it is right after a restart too).
pub fn in_file() -> bool {
    file().is_some_and(|f| f.exists())
}

/// The sentence Settings shows for a key that went to the file.
pub fn kept_in_file(refused: &str) -> String {
    format!("Kept in a private file on this computer; {} refused it: {refused}", store_name())
}

/// A store's error in words. Security's codes arrive as "... OSStatus <n>";
/// the ones worth naming are named, anything else is passed on as it came.
pub fn refusal(err: &str) -> String {
    let Some(code) = err.rsplit("OSStatus").next().filter(|_| err.contains("OSStatus")).and_then(|t| t.trim().parse::<i64>().ok()) else {
        return err.to_string();
    };
    // Security reports a Unix errno as 100000 + errno (QA1499).
    if (100_000..=100_255).contains(&code) {
        let errno = code - 100_000;
        let what = match errno {
            1 => "Operation not permitted",
            2 => "No such file or directory",
            13 => "Permission denied",
            28 => "No space left on device",
            30 => "Read-only file system",
            _ => "a system error",
        };
        let hint = if errno == 2 { "; the default keychain's file seems to be missing" } else { "" };
        return format!("OSStatus {code} is the system error \"{what}\" (errno {errno}){hint}");
    }
    let what = match code {
        -25308 => "it is locked and could not ask to be unlocked",
        -34018 => "the app lacks the entitlement it asks for",
        -25291 => "no keychain is available",
        -25294 | -25307 => "there is no default keychain",
        -25293 => "it did not accept the password",
        -61 => "it is read-only",
        _ => return err.to_string(),
    };
    format!("{what} (OSStatus {code})")
}

/// Removing succeeded if the key is gone from wherever it was: a store
/// that has nothing to delete is fine once the file held it, and "not found"
/// is never a failure.
fn removed(file_held_it: bool, store: Result<(), String>) -> Result<(), String> {
    match store {
        Ok(()) => Ok(()),
        Err(_) if file_held_it || cfg!(target_os = "linux") => Ok(()),
        // errSecItemNotFound: nothing was there.
        Err(e) if e.contains("-25300") => Ok(()),
        Err(e) => Err(refusal(&e)),
    }
}

/// The last four characters of the saved key, if one is saved.
pub fn end() -> Option<String> {
    END.with(|e| e.borrow_mut().get_or_insert_with(|| Some(crate::config::load().voice_key_end).filter(|s| !s.is_empty())).clone())
}

/// "...abcd": the only form a saved key is ever shown in.
pub fn masked(end: &str) -> String {
    format!("\u{2022}\u{2022}\u{2022}\u{2022}{end}")
}

/// The last four characters of a key.
pub fn last4(key: &str) -> String {
    let k = key.trim();
    let n = k.chars().count();
    k.chars().skip(n.saturating_sub(4)).collect()
}

fn remember_end(end: Option<String>) -> Result<(), String> {
    END.with(|e| *e.borrow_mut() = Some(end.clone()));
    let mut config = crate::config::load();
    config.voice_key_end = end.unwrap_or_default();
    crate::config::save(&config).map_err(|e| e.to_string())
}

/// The fallback file, beside the settings file.
fn file() -> Option<PathBuf> {
    crate::config::path().and_then(|p| p.parent().map(|d| d.join("voice-key")))
}

#[cfg(unix)]
fn write_private(path: &std::path::Path, key: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    // Created 0600, so there is no moment at which another user can read it.
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
    f.write_all(key.as_bytes())?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn write_private(_: &std::path::Path, _: &str) -> std::io::Result<()> {
    Err(std::io::Error::other("no private file on this system"))
}

/// Races a store call against `STORE_WAIT`.
async fn bounded<T: 'static>(cx: &mut AsyncApp, task: Task<anyhow::Result<T>>) -> Result<T, String> {
    use futures::FutureExt;
    let timer = cx.background_executor().timer(STORE_WAIT);
    futures::select_biased! {
        r = task.fuse() => r.map_err(|e| format!("{e:#}")),
        _ = timer.fuse() => Err("the password store did not answer".into()),
    }
}

/// Saves a key. The answer says where it went, or why it could not be kept.
pub fn save(key: String, cx: &mut App) -> Task<Result<Stored, String>> {
    let key = key.trim().to_string();
    cx.spawn(async move |cx: &mut AsyncApp| {
        if key.is_empty() {
            return Err("the key is empty".into());
        }
        let write = cx.update(|cx| cx.write_credentials(URL, USER, key.as_bytes()));
        let stored = match bounded(cx, write).await {
            Ok(()) => {
                if let Some(f) = file() {
                    let _ = std::fs::remove_file(f);
                }
                Stored::System
            }
            // The store refused: the private file instead, and why. (Not on
            // Windows, which has no 0600 file to fall back to.)
            Err(e) if cfg!(unix) => {
                let refused = refusal(&e);
                let path = file().ok_or_else(|| format!("{refused}; and there is no config folder for a private file"))?;
                write_private(&path, &key).map_err(|f| format!("{refused}; and the private file failed too: {f}"))?;
                eprintln!("kunai: voice: {} refused the key ({e}); kept it in {}", store_name(), path.display());
                Stored::File { refused }
            }
            Err(e) => return Err(refusal(&e)),
        };
        KEY.with(|k| *k.borrow_mut() = Some(key.clone()));
        remember_end(Some(last4(&key)))?;
        Ok(stored)
    })
}

/// The saved key: from memory after the first read.
pub fn load(cx: &mut App) -> Task<Option<String>> {
    // A screenshot or check run with a fake microphone needs no real key.
    if super::fake_mode().is_some_and(|m| m != "nokey") {
        return Task::ready(Some("fake".into()));
    }
    if let Some(k) = KEY.with(|k| k.borrow().clone()) {
        return Task::ready(Some(k));
    }
    cx.spawn(async move |cx: &mut AsyncApp| {
        let from_file = file().and_then(|f| std::fs::read_to_string(f).ok()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let key = match from_file {
            Some(k) => Some(k),
            None => {
                let read = cx.update(|cx| cx.read_credentials(URL));
                match bounded(cx, read).await {
                    Ok(Some((_, bytes))) => String::from_utf8(bytes).ok().map(|s| s.trim().to_string()),
                    Ok(None) => None,
                    Err(e) => {
                        eprintln!("kunai: voice: the password store: {e}");
                        None
                    }
                }
            }
        };
        if let Some(k) = &key {
            KEY.with(|c| *c.borrow_mut() = Some(k.clone()));
        }
        key
    })
}

/// Forgets the key everywhere it could be.
pub fn remove(cx: &mut App) -> Task<Result<(), String>> {
    KEY.with(|k| *k.borrow_mut() = None);
    cx.spawn(async move |cx: &mut AsyncApp| {
        let file_held_it = file().is_some_and(|f| std::fs::remove_file(f).is_ok());
        let delete = cx.update(|cx| cx.delete_credentials(URL));
        let res = bounded(cx, delete).await;
        remember_end(None)?;
        // Nothing in the store is the same as removed; a store that cannot be
        // reached had nothing in it when the file was the fallback.
        removed(file_held_it, res)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_shown_only_by_its_last_four() {
        assert_eq!(last4("  abcdef0123456789wxyz \n"), "wxyz");
        assert_eq!(last4("ab"), "ab");
        assert_eq!(masked("wxyz"), "\u{2022}\u{2022}\u{2022}\u{2022}wxyz");
    }

    #[test]
    fn a_keychain_errno_is_put_in_words() {
        let got = refusal("keychain Create failed with OSStatus 100002");
        assert!(got.contains("No such file or directory"), "{got}");
        assert!(got.contains("errno 2"), "{got}");
        assert!(got.contains("OSStatus 100002"), "{got}");
        assert!(refusal("keychain Update failed with OSStatus 100013").contains("Permission denied"));
        assert_eq!(refusal("keychain Create failed with OSStatus -25308"), "it is locked and could not ask to be unlocked (OSStatus -25308)");
        // Anything else is passed on as it came.
        assert_eq!(refusal("keychain Create failed with OSStatus -1"), "keychain Create failed with OSStatus -1");
        assert_eq!(refusal("Keychain access was cancelled."), "Keychain access was cancelled.");
        assert_eq!(refusal("the password store did not answer"), "the password store did not answer");
    }

    #[test]
    fn settings_says_where_the_key_went_and_why() {
        let s = kept_in_file("it is locked");
        assert!(s.starts_with("Kept in a private file on this computer; "), "{s}");
        assert!(s.ends_with(" refused it: it is locked"), "{s}");
    }

    #[test]
    fn removing_is_done_once_the_key_is_gone() {
        assert_eq!(removed(false, Ok(())), Ok(()));
        // The file held it, so the store having nothing is fine.
        assert_eq!(removed(true, Err("keychain Delete failed with OSStatus -25300".into())), Ok(()));
        assert_eq!(removed(false, Err("keychain Delete failed with OSStatus -25300".into())), Ok(()));
        if !cfg!(target_os = "linux") {
            assert!(removed(false, Err("keychain Delete failed with OSStatus -25308".into())).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_fallback_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("kunai-voice-key-{}", std::process::id()));
        let path = dir.join("voice-key");
        write_private(&path, "secret").unwrap();
        write_private(&path, "secret2").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "secret2");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
