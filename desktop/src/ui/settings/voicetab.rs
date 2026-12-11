// The Voice page: everything about talking to kunai and pointing at things,
// in one place. Like the rest of This app it is about this computer's
// app, not a kunai machine. Groups, top to bottom:
//
// - Talk: the keys held to talk (voice.rs).
// - Point at it: the capture shortcut and its switch (app.rs draws both of
//   the app's shortcuts the same way).
// - Speech to text: the Deepgram key and where the audio goes (voice.rs).
// - macOS permissions, on a Mac only: Microphone, Screen Recording and
//   Accessibility, each On or Off with Allow (permissions.rs).

use super::SettingsView;
use super::app::Which;
use gpui::{AnyElement, Context, Window};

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
