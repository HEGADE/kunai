// What a saved shortcut IS, beyond the combinations the system hot-key
// service registers: a single key on its own (F13, Pause), and a modifier on
// its own (Right Option, Left Control). Pure, so the spelling, the reading and
// the rules about which bare keys are allowed are all tested here.
//
// Spelling in config.json, chosen so an older app that cannot read it fails
// gracefully rather than crashing: a combination stays "ctrl+shift+space", a
// bare key is its name alone ("f13"), and a modifier alone is its side and
// name run together ("rightalt", "leftctrl", "alt" for either side, "fn").
// An older app hands "rightalt" to the hot-key parser, which refuses it, and
// Settings there says the shortcut is not available; nothing else breaks.

/// Which modifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModKind {
    Ctrl,
    Alt,
    Shift,
    /// Command on a Mac, the Windows or Super key elsewhere.
    Cmd,
    /// The Mac's fn (globe) key. Reported only on a Mac.
    Fn,
}

/// Which of the two keys. `Either` is a shortcut that answers to both, and
/// what a recording becomes when the system cannot say which was pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Left,
    Right,
    Either,
}

/// A modifier pressed on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Modifier {
    pub kind: ModKind,
    pub side: Side,
}

impl Modifier {
    pub const fn new(kind: ModKind, side: Side) -> Modifier {
        Modifier { kind, side }
    }

    /// Reads "rightalt", "leftctrl", "alt", "fn". Anything with a "+" in it is
    /// a combination, never a modifier alone.
    pub fn parse(s: &str) -> Option<Modifier> {
        let s = s.trim().to_lowercase().replace(['-', '_', ' '], "");
        if s.is_empty() || s.contains('+') {
            return None;
        }
        let (side, name) = if let Some(n) = s.strip_prefix("left") {
            (Side::Left, n)
        } else if let Some(n) = s.strip_prefix("right") {
            (Side::Right, n)
        } else {
            (Side::Either, s.as_str())
        };
        let kind = match name {
            "ctrl" | "control" => ModKind::Ctrl,
            "alt" | "option" | "opt" => ModKind::Alt,
            "shift" => ModKind::Shift,
            "cmd" | "command" | "super" | "meta" | "win" => ModKind::Cmd,
            "fn" | "globe" if side == Side::Either => ModKind::Fn,
            _ => return None,
        };
        Some(Modifier { kind, side })
    }

    /// How it is saved: "rightalt", "alt", "fn".
    pub fn spell(self) -> String {
        let side = match self.side {
            Side::Left => "left",
            Side::Right => "right",
            Side::Either => "",
        };
        let name = match self.kind {
            ModKind::Ctrl => "ctrl",
            ModKind::Alt => "alt",
            ModKind::Shift => "shift",
            ModKind::Cmd => "cmd",
            ModKind::Fn => "fn",
        };
        format!("{side}{name}")
    }

    /// As a person reads it: "Right ⌥" on a Mac, "Right Alt" elsewhere.
    pub fn display(self, mac: bool) -> String {
        let name = match (self.kind, mac) {
            (ModKind::Ctrl, true) => "\u{2303}",
            (ModKind::Alt, true) => "\u{2325}",
            (ModKind::Shift, true) => "\u{21e7}",
            (ModKind::Cmd, true) => "\u{2318}",
            (ModKind::Ctrl, false) => "Ctrl",
            (ModKind::Alt, false) => "Alt",
            (ModKind::Shift, false) => "Shift",
            (ModKind::Cmd, false) => if cfg!(windows) { "Win" } else { "Super" },
            (ModKind::Fn, _) => "Fn",
        };
        match self.side {
            Side::Left => format!("Left {name}"),
            Side::Right => format!("Right {name}"),
            Side::Either => name.to_string(),
        }
    }

    /// Whether a key the system reports (always one side) is this shortcut.
    pub fn matches(self, pressed: Modifier) -> bool {
        self.kind == pressed.kind && (self.side == Side::Either || self.side == pressed.side)
    }
}

/// The three shapes a saved shortcut takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spec {
    Off,
    /// A combination or a single key, registered with the system hot-key
    /// service as it always was.
    Keys(String),
    /// A modifier alone, which no hot-key service can register: watched for
    /// instead (modwatch).
    Modifier(Modifier),
}

pub fn parse(s: &str) -> Spec {
    if s.trim().is_empty() {
        Spec::Off
    } else if let Some(m) = Modifier::parse(s) {
        Spec::Modifier(m)
    } else {
        Spec::Keys(s.trim().to_string())
    }
}

/// A key pressed with no modifier, as the recorder sees it (GPUI's key name):
/// its saved spelling when it is allowed on its own, or the sentence saying
/// why not. A bare key is a global shortcut taken from every other app, so
/// only keys nobody types with are allowed: the function keys and a few that
/// do nothing in ordinary use.
pub fn bare_key(key: &str) -> Result<String, String> {
    let k = key.trim().to_lowercase();
    if let Some(n) = k.strip_prefix('f').and_then(|n| n.parse::<u8>().ok())
        && (1..=24).contains(&n)
    {
        return Ok(format!("f{n}"));
    }
    match k.as_str() {
        "insert" => return Ok("insert".into()),
        "pause" | "break" => return Ok("pause".into()),
        "scrolllock" | "scroll_lock" => return Ok("scrolllock".into()),
        "printscreen" | "print" => return Ok("printscreen".into()),
        _ => {}
    }
    let name = match k.as_str() {
        "space" => "Space".to_string(),
        "enter" | "return" => "Enter".to_string(),
        "tab" => "Tab".to_string(),
        "backspace" => "Backspace".to_string(),
        "delete" => "Delete".to_string(),
        "escape" => "Escape".to_string(),
        "left" | "right" | "up" | "down" => "An arrow key".to_string(),
        "home" | "end" | "pageup" | "pagedown" => display_key(&k),
        _ if k.chars().count() == 1 => format!("\u{201c}{}\u{201d}", k.to_uppercase()),
        _ => display_key(&k),
    };
    let does = match k.as_str() {
        "escape" => "would stop closing things in every other app",
        "left" | "right" | "up" | "down" | "home" | "end" | "pageup" | "pagedown" => "would stop moving around in every other app",
        _ => "would type nothing anywhere else",
    };
    Err(format!("{name} alone {does}. Add a modifier, or pick a function key."))
}

/// A key's name as a person reads it: "f13" -> "F13", "pageup" -> "Pageup".
pub fn display_key(k: &str) -> String {
    let k = k.strip_prefix("key").unwrap_or(k);
    let mut c = k.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// Recording a modifier alone. The recorder sees modifier changes (which
/// modifiers are down now) and key presses; a modifier that went down on its
/// own and came back up with nothing else in between is the shortcut. One
/// held while a key is pressed is the combination path, as before.
#[derive(Default, Debug)]
pub struct Recorder {
    /// The modifier that went down first and alone, and its side if known.
    alone: Option<Modifier>,
    /// Something else happened while it was down.
    spoiled: bool,
}

impl Recorder {
    /// The modifiers now down changed. `side` is which key of `down[0]` is
    /// physically held, when the system can say. Returns the recorded
    /// modifier once everything is released.
    pub fn modifiers(&mut self, down: &[ModKind], side: Option<Side>) -> Option<Modifier> {
        match down {
            [] => {
                let got = (!self.spoiled).then_some(self.alone).flatten();
                *self = Recorder::default();
                got
            }
            [one] if self.alone.is_none() && !self.spoiled => {
                self.alone = Some(Modifier::new(*one, side.unwrap_or(Side::Either)));
                None
            }
            [one] if self.alone.is_some_and(|m| m.kind == *one) => None,
            _ => {
                self.spoiled = true;
                None
            }
        }
    }

    /// A key that is not a modifier went down: whatever is held is a
    /// combination, not a modifier alone.
    pub fn key(&mut self) {
        if self.alone.is_some() {
            self.spoiled = true;
        }
    }

    pub fn reset(&mut self) {
        *self = Recorder::default();
    }
}

/// Whether a key name is a modifier key itself (GPUI sends some of these as
/// key presses too), which the recorder must not count as "another key".
pub fn is_modifier_name(key: &str) -> bool {
    matches!(key, "control" | "ctrl" | "alt" | "shift" | "platform" | "cmd" | "super" | "fn" | "function")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_alone_read_and_spell_back() {
        let r = Modifier::parse("rightalt").unwrap();
        assert_eq!(r, Modifier::new(ModKind::Alt, Side::Right));
        assert_eq!(r.spell(), "rightalt");
        assert_eq!(Modifier::parse("Left Ctrl"), Some(Modifier::new(ModKind::Ctrl, Side::Left)));
        assert_eq!(Modifier::parse("right_option"), Some(Modifier::new(ModKind::Alt, Side::Right)));
        assert_eq!(Modifier::parse("ctrl"), Some(Modifier::new(ModKind::Ctrl, Side::Either)));
        assert_eq!(Modifier::parse("fn").map(Modifier::spell).as_deref(), Some("fn"));
        assert_eq!(Modifier::parse("rightfn"), None, "fn has no sides");
        assert_eq!(Modifier::parse("ctrl+shift+space"), None);
        assert_eq!(Modifier::parse("f13"), None);
        assert_eq!(Modifier::parse(""), None);
    }

    #[test]
    fn specs_keep_combinations_as_they_were() {
        assert_eq!(parse(""), Spec::Off);
        assert_eq!(parse("ctrl+shift+space"), Spec::Keys("ctrl+shift+space".into()));
        assert_eq!(parse("f13"), Spec::Keys("f13".into()));
        assert_eq!(parse("rightcmd"), Spec::Modifier(Modifier::new(ModKind::Cmd, Side::Right)));
    }

    #[test]
    fn a_modifier_shows_its_side() {
        let r = Modifier::new(ModKind::Alt, Side::Right);
        assert_eq!(r.display(true), "Right \u{2325}");
        assert_eq!(r.display(false), "Right Alt");
        assert_eq!(Modifier::new(ModKind::Ctrl, Side::Either).display(false), "Ctrl");
        assert_eq!(Modifier::new(ModKind::Fn, Side::Either).display(true), "Fn");
    }

    #[test]
    fn either_side_matches_both_and_a_side_only_itself() {
        let either = Modifier::new(ModKind::Alt, Side::Either);
        let right = Modifier::new(ModKind::Alt, Side::Right);
        let left = Modifier::new(ModKind::Alt, Side::Left);
        assert!(either.matches(left) && either.matches(right));
        assert!(right.matches(right) && !right.matches(left));
        assert!(!right.matches(Modifier::new(ModKind::Ctrl, Side::Right)));
    }

    #[test]
    fn function_keys_and_quiet_keys_are_allowed_alone() {
        assert_eq!(bare_key("f13").as_deref(), Ok("f13"));
        assert_eq!(bare_key("F1").as_deref(), Ok("f1"));
        assert_eq!(bare_key("f24").as_deref(), Ok("f24"));
        assert_eq!(bare_key("insert").as_deref(), Ok("insert"));
        assert_eq!(bare_key("pause").as_deref(), Ok("pause"));
        assert_eq!(bare_key("scroll_lock").as_deref(), Ok("scrolllock"));
        assert_eq!(bare_key("print").as_deref(), Ok("printscreen"));
        // Every allowed spelling is one the hot-key service registers.
        for k in ["f1", "f13", "f24", "insert", "pause", "scrolllock", "printscreen"] {
            assert!(k.parse::<global_hotkey::hotkey::HotKey>().is_ok(), "{k}");
        }
    }

    #[test]
    fn keys_people_type_with_are_refused_alone() {
        assert_eq!(bare_key("space").unwrap_err(), "Space alone would type nothing anywhere else. Add a modifier, or pick a function key.");
        assert!(bare_key("a").unwrap_err().starts_with("\u{201c}A\u{201d} alone"));
        for k in ["a", "7", "enter", "tab", "backspace", "delete", ",", "/", "left", "up", "home", "pageup", "escape", "f25", "f0"] {
            assert!(bare_key(k).is_err(), "{k} should be refused");
        }
        assert!(bare_key("up").unwrap_err().contains("moving around"));
    }

    #[test]
    fn a_modifier_pressed_and_released_alone_is_recorded() {
        let mut r = Recorder::default();
        assert_eq!(r.modifiers(&[ModKind::Alt], Some(Side::Right)), None);
        assert_eq!(r.modifiers(&[], None), Some(Modifier::new(ModKind::Alt, Side::Right)));
        // Unknown side: either.
        r.modifiers(&[ModKind::Ctrl], None);
        assert_eq!(r.modifiers(&[], None), Some(Modifier::new(ModKind::Ctrl, Side::Either)));
    }

    #[test]
    fn a_modifier_used_with_something_else_is_not_recorded() {
        let mut r = Recorder::default();
        r.modifiers(&[ModKind::Alt], Some(Side::Right));
        r.key();
        assert_eq!(r.modifiers(&[], None), None, "Alt+K is the combination path");
        r.modifiers(&[ModKind::Ctrl], Some(Side::Left));
        r.modifiers(&[ModKind::Ctrl, ModKind::Shift], None);
        r.modifiers(&[ModKind::Ctrl], None);
        assert_eq!(r.modifiers(&[], None), None, "two modifiers at once is not one alone");
        // And it starts clean afterwards.
        r.modifiers(&[ModKind::Shift], Some(Side::Left));
        assert_eq!(r.modifiers(&[], None), Some(Modifier::new(ModKind::Shift, Side::Left)));
    }
}
