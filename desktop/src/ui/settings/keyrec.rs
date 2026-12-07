// Recording a shortcut by pressing it, shared by the quick panel's, pointing's
// and the voice hold key's rows. Three shapes are taken: a combination (a
// modifier held and a key pressed, as before), a single key nobody types with
// (F13, Pause), and a modifier pressed and released on its own (Right
// Option). A bare key that would steal ordinary typing is refused with the
// reason, which the row shows while it keeps listening.

use crate::hotkey::spec::{self, ModKind, Recorder};
use gpui::{KeyDownEvent, Modifiers, ModifiersChangedEvent};

/// What a key press means to a recording row.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Pressed {
    /// Nothing yet (a modifier going down on its own).
    Wait,
    /// The shortcut, spelled as it is saved.
    Take(String),
    /// Not usable, and why.
    Refuse(String),
}

/// A pressed key as the system hotkey service spells it ("ctrl+alt+k", "f13").
pub(super) fn from_key(ev: &KeyDownEvent) -> Pressed {
    let ks = &ev.keystroke;
    let m = &ks.modifiers;
    let key = ks.key.to_lowercase();
    if key.is_empty() || spec::is_modifier_name(&key) {
        return Pressed::Wait;
    }
    if !(m.control || m.alt || m.platform) {
        // Shift and a function key is still a key nobody types with.
        return match spec::bare_key(&key) {
            Ok(k) if m.shift => Pressed::Take(format!("shift+{k}")),
            Ok(k) => Pressed::Take(k),
            Err(_) if m.shift => Pressed::Refuse(
                "Shift with a key types a capital or a symbol everywhere else. Add Ctrl, Alt or Cmd, or pick a function key.".into(),
            ),
            Err(why) => Pressed::Refuse(why),
        };
    }
    let mut parts = Vec::new();
    if m.platform {
        parts.push(if cfg!(target_os = "macos") { "cmd" } else { "super" });
    }
    if m.control {
        parts.push("ctrl");
    }
    if m.alt {
        parts.push("alt");
    }
    if m.shift {
        parts.push("shift");
    }
    let mut s = parts.join("+");
    s.push('+');
    s.push_str(&key);
    Pressed::Take(s)
}

/// The modifiers held, in a fixed order.
pub(super) fn kinds(m: &Modifiers) -> Vec<ModKind> {
    let mut out = Vec::new();
    if m.control {
        out.push(ModKind::Ctrl);
    }
    if m.alt {
        out.push(ModKind::Alt);
    }
    if m.shift {
        out.push(ModKind::Shift);
    }
    if m.platform {
        out.push(ModKind::Cmd);
    }
    if m.function {
        out.push(ModKind::Fn);
    }
    out
}

/// The modifiers changed while recording: the modifier alone, spelled as it
/// is saved, once it has been pressed and released with nothing between.
pub(super) fn from_modifiers(rec: &mut Recorder, ev: &ModifiersChangedEvent) -> Option<String> {
    let down = kinds(&ev.modifiers);
    let side = match down.as_slice() {
        [one] => crate::hotkey::modwatch::side_of(*one),
        _ => None,
    };
    rec.modifiers(&down, side).map(|m| m.spell())
}

/// The line under a row that is listening.
pub(super) fn hint(hold: bool) -> String {
    let (example, mods) = if cfg!(target_os = "macos") { ("Right Option", "Ctrl, Option or Cmd") } else { ("Right Alt", "Ctrl, Alt or Super") };
    let held = if hold { " It is held while you use it." } else { "" };
    format!("Hold {mods} and press a key, press a function key, or tap a modifier like {example} on its own.{held} Escape cancels.")
}

/// The note under a row whose shortcut is a modifier alone that cannot be
/// watched for here (Wayland, or a Mac without the Accessibility permission),
/// with the button that opens the right pane when there is one. Never a
/// shortcut that silently does nothing.
pub(super) fn watch_problem(current: &str) -> Option<gpui::Div> {
    use gpui::prelude::*;
    if !crate::hotkey::is_modifier_alone(current) {
        return None;
    }
    let p = crate::hotkey::modwatch::problem()?;
    let action = p.open.map(|pane| {
        super::rows::link("modwatch-open", "Open Settings", move |_, _, _: &mut gpui::App| crate::privacy::open(pane)).into_any_element()
    });
    Some(super::rows::note(p.text, action).text_color(super::look::look().warn))
}

/// Starts and stops listening: modifier-alone shortcuts are held off while a
/// row listens, so tapping Right Option records it rather than opening the
/// panel it already opens.
pub(super) fn listening(on: bool) {
    crate::hotkey::modwatch::pause(on);
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Keystroke, Modifiers};

    fn ev(key: &str, m: Modifiers) -> KeyDownEvent {
        KeyDownEvent { keystroke: Keystroke { modifiers: m, key: key.into(), key_char: None }, is_held: false, prefer_character_input: false }
    }

    #[test]
    fn a_combination_is_taken_as_before() {
        let ctrl_alt = Modifiers { control: true, alt: true, ..Default::default() };
        assert_eq!(from_key(&ev("k", ctrl_alt)), Pressed::Take("ctrl+alt+k".into()));
        let ctrl_shift = Modifiers { control: true, shift: true, ..Default::default() };
        assert_eq!(from_key(&ev("space", ctrl_shift)), Pressed::Take("ctrl+shift+space".into()));
    }

    #[test]
    fn a_modifier_key_itself_waits() {
        assert_eq!(from_key(&ev("control", Modifiers { control: true, ..Default::default() })), Pressed::Wait);
        assert_eq!(from_key(&ev("alt", Modifiers::default())), Pressed::Wait);
    }

    #[test]
    fn a_function_key_alone_is_taken() {
        assert_eq!(from_key(&ev("f13", Modifiers::default())), Pressed::Take("f13".into()));
        let shift = Modifiers { shift: true, ..Default::default() };
        assert_eq!(from_key(&ev("f5", shift)), Pressed::Take("shift+f5".into()));
    }

    #[test]
    fn a_typing_key_alone_is_refused_with_the_reason() {
        let Pressed::Refuse(why) = from_key(&ev("space", Modifiers::default())) else { panic!("space alone must be refused") };
        assert_eq!(why, "Space alone would type nothing anywhere else. Add a modifier, or pick a function key.");
        let shift = Modifiers { shift: true, ..Default::default() };
        assert!(matches!(from_key(&ev("k", shift)), Pressed::Refuse(_)), "Shift+K would type a capital");
    }

    #[test]
    fn modifiers_are_listed_in_order() {
        let m = Modifiers { control: true, shift: true, ..Default::default() };
        assert_eq!(kinds(&m), vec![ModKind::Ctrl, ModKind::Shift]);
        assert!(kinds(&Modifiers::default()).is_empty());
    }
}
