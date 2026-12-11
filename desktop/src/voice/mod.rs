// Voice input: hold the mic (or a key), talk, and the words type into the box.
//
// Speech goes to Deepgram's live API only while the mic is held; nothing is
// recorded or kept, and audio is dropped the moment it is sent. The API key
// is stored on this computer only (key.rs) and never sent to a kunai server.
//
//   transcript.rs  how one hold's words go into the text (pure, tested)
//   audio.rs       resampling and 50 ms chunking (pure, tested)
//   mic.rs         the microphone (cpal on a Mac), and a fake one
//   pulse.rs       the microphone on Linux
//   deepgram.rs    the websocket, its messages, a scripted fake server
//   session.rs     one hold start to finish, on its own thread
//   key.rs         the API key in the Keychain (or the Secret Service)

pub mod audio;
pub mod deepgram;
pub mod key;
pub mod mic;
#[cfg(target_os = "linux")]
pub(crate) mod pulse;
pub mod session;
pub mod transcript;

use deepgram::{Connect, Scripted, Transport, results_json};
use gpui::Keystroke;
use session::Hold;
use std::cell::RefCell;

/// Why a hold could not be listened to, each with one thing to do about it.
#[derive(Clone, Debug, PartialEq)]
pub enum VoiceError {
    /// No microphone, or it would not open.
    NoMic(String),
    /// The system knows of no microphone at all.
    NoDevice,
    /// There is no sound server to record through (Linux: nothing is
    /// running PipeWire or PulseAudio), so no microphone can be found.
    NoSoundServer,
    /// The system refused the microphone.
    MicDenied,
    /// The microphone opened but sends only silence: on a Mac, what a
    /// refused permission looks like.
    MicSilent,
    /// Deepgram refused the key.
    BadKey,
    /// Deepgram could not be reached, or the connection broke.
    Network(String),
    Other(String),
}

/// What the message near the box offers to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fix {
    /// Settings > Voice.
    Settings,
    /// The system's microphone privacy pane.
    Privacy,
    /// Nothing to open: the sentence says what to do.
    None,
}

impl VoiceError {
    /// One short sentence, and the fix.
    pub fn explain(&self) -> (String, Fix) {
        let mac = cfg!(target_os = "macos");
        match self {
            VoiceError::MicDenied | VoiceError::MicSilent if mac => {
                ("kunai cannot hear the microphone. Allow it in Privacy & Security.".into(), Fix::Privacy)
            }
            VoiceError::MicDenied if cfg!(windows) => {
                ("Windows refused the microphone. Allow desktop apps to use it in Privacy & security.".into(), Fix::Privacy)
            }
            VoiceError::MicDenied => ("The system refused the microphone.".into(), Fix::None),
            VoiceError::MicSilent => ("The microphone sends only silence. Check it is not muted.".into(), Fix::None),
            VoiceError::NoMic(why) => (format!("No microphone to listen with: {why}."), Fix::None),
            VoiceError::NoDevice => ("No microphone found on this computer. Connect one, then try again.".into(), Fix::None),
            VoiceError::NoSoundServer => {
                ("No microphone found: no sound server is running. Start PipeWire or PulseAudio.".into(), Fix::None)
            }
            VoiceError::BadKey => ("Deepgram refused the voice key.".into(), Fix::Settings),
            VoiceError::Network(_) => ("Could not reach Deepgram. Check the connection and hold again.".into(), Fix::None),
            VoiceError::Other(why) => (format!("{why}."), Fix::None),
        }
    }
}

/// The keys held to talk, as the shortcut recorder spells them. Option+Space
/// on a Mac; elsewhere Alt+Space usually belongs to the window manager, so
/// Ctrl+Alt+Space.
pub fn default_hold_key() -> &'static str {
    if cfg!(target_os = "macos") { "alt+space" } else { "ctrl+alt+space" }
}

thread_local! {
    // The hold key as a keystroke, read from the settings file once.
    static HOLD_KEY: RefCell<Option<Option<Keystroke>>> = const { RefCell::new(None) };
}

/// The configured hold key ("" when it is turned off).
pub fn hold_key() -> String {
    crate::config::load().voice_hold_key
}

fn parse_hold_key(s: &str) -> Option<Keystroke> {
    let os = if cfg!(target_os = "macos") {
        gpui::OperatingSystem::Mac
    } else if cfg!(target_os = "windows") {
        gpui::OperatingSystem::Windows
    } else {
        gpui::OperatingSystem::Linux
    };
    crate::hotkey::as_keystroke(s).and_then(|k| Keystroke::parse_with_os(&k, os).ok())
}

/// Forgets the cached hold key after Settings changed it.
pub fn hold_key_changed() {
    HOLD_KEY.with(|h| *h.borrow_mut() = None);
}

/// Whether a key press (or release) is the hold key.
pub fn is_hold_key(pressed: &Keystroke, release: bool) -> bool {
    HOLD_KEY.with(|h| {
        let mut h = h.borrow_mut();
        let k = h.get_or_insert_with(|| parse_hold_key(&hold_key()));
        match k {
            // A release counts whatever is still held with it: letting go of
            // Option before Space still ends the hold.
            Some(k) if release => k.key == pressed.key,
            Some(k) => k.key == pressed.key && k.modifiers == pressed.modifiers,
            None => false,
        }
    })
}

/// Screenshots and checks without a microphone or a key:
/// KUNAI_VOICE_FAKE=listen (scripted words), nokey, badkey, offline, silent.
pub fn fake_mode() -> Option<String> {
    std::env::var("KUNAI_VOICE_FAKE").ok().filter(|v| !v.is_empty())
}

/// Whether holding the mic can work: a key is set.
pub fn has_key() -> bool {
    match fake_mode().as_deref() {
        Some("nokey") => false,
        Some(_) => true,
        None => key::end().is_some(),
    }
}

/// Starts listening with `key`.
pub fn start(key: String) -> Hold {
    match fake_mode() {
        Some(mode) => start_fake(&mode),
        None => Hold::start(mic::system(), deepgram::connect(key)),
    }
}

/// The reference sentence from the design, spoken over six seconds.
fn start_fake(mode: &str) -> Hold {
    let silent = mode == "silent";
    let connect: Connect = match mode {
        "badkey" => Box::new(|| Err(VoiceError::BadKey)),
        "offline" => Box::new(|| Err(VoiceError::Network("no route".into()))),
        _ => Box::new(|| {
            let script = vec![
                (500, results_json("Use the", false)),
                (900, results_json("Use the listener", false)),
                (1400, results_json("Use the listener before opening", false)),
                (1900, results_json("Use the listener before opening the funnel", true)),
                (2500, results_json("and add", false)),
                (3000, results_json("and add a test", false)),
                (3500, results_json("and add a test for", true)),
                (4100, results_json("the first", false)),
                (4700, results_json("the first dial", false)),
            ];
            let after = vec![results_json("the first dial.", true)];
            Ok(Box::new(Scripted::new(script, after)) as Box<dyn Transport>)
        }),
    };
    Hold::start(Box::new(mic::Fake { silent, realtime: true, limit_secs: None }), connect)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_error_has_a_sentence() {
        for e in [
            VoiceError::NoMic("x".into()),
            VoiceError::NoDevice,
            VoiceError::NoSoundServer,
            VoiceError::MicDenied,
            VoiceError::MicSilent,
            VoiceError::BadKey,
            VoiceError::Network("x".into()),
            VoiceError::Other("x".into()),
        ] {
            let (s, _) = e.explain();
            assert!(s.ends_with('.') && s.len() < 90, "{s}");
        }
        assert_eq!(VoiceError::BadKey.explain().1, Fix::Settings);
    }

    #[test]
    fn the_default_hold_keys_parse() {
        for k in ["alt+space", "ctrl+alt+space"] {
            let ks = parse_hold_key(k).unwrap();
            assert_eq!(ks.key, "space");
            assert!(ks.modifiers.alt);
        }
    }
}
