// The Voice tab: everything about talking to kunai and pointing at things,
// in one place. Like App it is about this computer's app, not a kunai
// machine, so it has no machine card. Groups, top to bottom:
//
// - Talk: the keys held to talk (voice.rs).
// - Point at it: the capture shortcut and its switch (app.rs draws both of
//   the app's shortcuts the same way).
// - Speech to text: the Deepgram key and where the audio goes (voice.rs).
// - macOS permissions, on a Mac only: Microphone, Screen Recording and
//   Accessibility, each On or Off with Allow (permissions.rs).
//
// Every row here shows a short value (a keycap, "Not set", a status), so the
// tab can afford what rows.rs rules out for the panel at large: a fixed
// right-hand column, `value_col`, in which every value starts on the same x
// and the one action ends on the row inset. It is as wide as a drop-down's
// text run (COL_W less COL_TEXT), so a value here starts where a drop-down's
// text does on any other tab. It is a minimum, not a width: a long keycap
// spelled out ("Ctrl+Shift+Space") widens it leftward rather than pushing
// its Change past the row's edge.

use super::SettingsView;
use super::app::Which;
use super::look;
use gpui::{AnyElement, Context, Div, Window, div, prelude::*, px};

/// A row's right-hand column on this tab: the value first, on a fixed x
/// (unless it is too long for the column), and the action (if any) at the
/// row inset.
pub(super) fn value_col() -> Div {
    div()
        .ml_auto()
        .flex_none()
        .min_w(px(look::COL_W - look::COL_TEXT))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
}

impl SettingsView {
    pub(super) fn render_voice_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = vec![
            self.render_talk(window, cx),
            self.render_shortcut(Which::Capture, window, cx),
            self.render_speech(window, cx),
        ];
        out.extend(self.render_permissions(cx));
        out
    }
}
