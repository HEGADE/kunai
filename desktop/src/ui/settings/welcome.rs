// Settings > This app > Welcome: the app's small sounds on or off, and the
// welcome cards a first run shows, shown again on request.

use super::SettingsView;
use super::rows;
use gpui::{AnyElement, Context, div, prelude::*};

impl SettingsView {
    pub(super) fn render_welcome(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let sounds = crate::config::load().sounds;
        let sound_row = rows::irow(true, "line-sound").child(rows::label("Sounds")).child(rows::switch_col(rows::switch(
            "app-sounds",
            sounds,
            true,
            cx.listener(move |_, _, _, cx| {
                let mut c = crate::config::load();
                c.sounds = !sounds;
                if let Err(e) = crate::config::save(&c) {
                    crate::ui::shell::toast::error(cx, "Could not save the setting", Some(e.to_string()));
                }
                cx.notify();
            }),
        )));
        let welcome_row = rows::irow(false, "line-sparkle")
            .child(rows::label("Welcome cards"))
            .child(rows::col().child(rows::link("app-welcome-again", "Show welcome again", |_, _, cx| crate::app::show_welcome(cx))));
        rows::section(
            "Welcome",
            None,
            div()
                .flex()
                .flex_col()
                .child(rows::group().child(sound_row).child(welcome_row))
                .child(rows::note("Sounds are the welcome cards' soft swoosh; nothing else in the app makes a sound.", None)),
        )
        .into_any_element()
    }
}
