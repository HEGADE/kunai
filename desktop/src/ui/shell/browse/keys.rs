// The folder picker's keyboard, while the list (not the path field) has it:
// arrows move, Enter opens, Backspace goes up, Cmd or Ctrl with Enter adds,
// "/" or "~" starts typing a path, Cmd or Ctrl with L edits the one shown, and
// a letter jumps to the next folder starting with it. Escape is the frame's
// own Dismiss, which closes the dialog like every other.

use super::super::Shell;
use super::super::overlay::Overlay;
use gpui::{Context, KeyDownEvent, Window};

impl Shell {
    pub(super) fn browse_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Browse(b)) = self.overlay.as_ref() else { return };
        let k = &ev.keystroke;
        let m = &k.modifiers;
        let secondary = m.platform || m.control;
        if secondary && k.key == "enter" {
            cx.stop_propagation();
            return self.browse_pick(window, cx);
        }
        // While the path field has the keyboard, what is typed is the path.
        if b.editor.is_some() {
            return;
        }
        if secondary && k.key == "l" {
            cx.stop_propagation();
            return self.browse_edit(None, window, cx);
        }
        if secondary || m.alt {
            return;
        }
        let n = b.rows().len();
        let sel = b.sel;
        match k.key.as_str() {
            "down" if n > 0 => self.browse_select(Some(sel.map_or(0, |i| (i + 1).min(n - 1))), cx),
            "up" if n > 0 => self.browse_select(Some(sel.map_or(n - 1, |i| i.saturating_sub(1))), cx),
            "enter" => {
                if let Some(i) = sel {
                    self.browse_open_row(i, cx);
                }
            }
            "backspace" => self.browse_up(cx),
            _ => {
                let Some(ch) = k.key_char.as_deref().filter(|c| c.chars().count() == 1) else { return };
                let ch = ch.to_string();
                if ch == "/" || ch == "~" {
                    self.browse_edit(Some(ch), window, cx);
                } else {
                    let rows = b.rows();
                    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
                    let Some(i) = next_starting(&names, sel, &ch) else { return };
                    self.browse_select(Some(i), cx);
                }
            }
        }
        cx.stop_propagation();
    }
}

/// The next name after `from` (wrapping) that starts with `ch`, ignoring case.
fn next_starting(names: &[&str], from: Option<usize>, ch: &str) -> Option<usize> {
    let ch = ch.to_lowercase();
    let n = names.len();
    let first = from.map_or(0, |i| i + 1);
    (0..n).map(|k| (first + k) % n).find(|&i| names[i].to_lowercase().starts_with(&ch))
}

#[cfg(test)]
mod tests {
    use super::next_starting;

    #[test]
    fn letters_cycle_through_matching_folders() {
        let names = ["api", "Desktop", "docs", "web"];
        assert_eq!(next_starting(&names, None, "d"), Some(1));
        assert_eq!(next_starting(&names, Some(1), "d"), Some(2));
        assert_eq!(next_starting(&names, Some(2), "d"), Some(1));
        assert_eq!(next_starting(&names, None, "z"), None);
    }
}
