// The folder picker's keyboard. The field has it the whole time and reports
// Enter, Escape and the arrows itself (mod.rs: on_browse_input); what reaches
// here is what the field does not take: Tab completes the highlighted folder,
// and Cmd or Ctrl with Enter takes it, as it always has.

use super::super::Shell;
use super::super::overlay::Overlay;
use gpui::{Context, KeyDownEvent, Window};

impl Shell {
    pub(super) fn browse_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.overlay, Some(Overlay::Browse(_))) {
            return;
        }
        let k = &ev.keystroke;
        let m = &k.modifiers;
        let secondary = m.platform || m.control;
        if secondary && k.key == "enter" {
            cx.stop_propagation();
            return self.browse_pick(window, cx);
        }
        if k.key == "tab" && !secondary && !m.alt && !m.shift {
            cx.stop_propagation();
            window.prevent_default();
            self.browse_complete(window, cx);
        }
    }
}
