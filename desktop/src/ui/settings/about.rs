// About, on the App tab: this app's own version and its updates, and the
// kunai server this app was started against with its update. The two are
// kept apart on purpose: the app updates itself (src/update/), while a server
// is updated with its Update link, when somebody chooses to.

use super::SettingsView;
use super::rows;
use crate::update::{self, Phase};
use gpui::{AnyElement, Context, div, prelude::*};

impl SettingsView {
    /// The menu bar's About kunai: the tab that holds this section.
    pub fn open_about(&mut self, cx: &mut Context<Self>) {
        self.go(super::Tab::App, cx);
    }

    pub(super) fn render_about(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut group = rows::group();
        let mut notes: Vec<AnyElement> = Vec::new();

        // The app.
        let u = update::state::get(cx);
        let phase = u.map(|u| u.phase.clone()).unwrap_or(Phase::Idle);
        let refusal = u.and_then(|u| u.target.as_ref().err().cloned());
        let app_action = match &phase {
            Phase::Ready(_) => rows::link("app-restart", "Restart", |_, _, cx| update::restart(cx)).into_any_element(),
            Phase::Checking => rows::idle_link("app-check", "Checking\u{2026}").into_any_element(),
            Phase::Installing(_) => rows::idle_link("app-check", "Installing\u{2026}").into_any_element(),
            Phase::Idle => rows::link("app-check", "Check now", |_, _, cx| update::check_now(cx)).into_any_element(),
        };
        group = group.child(
            rows::irow(true, "line-info")
                .child(rows::label("App"))
                .child(rows::col().child(rows::mono(format!("{} {}", update::CHANNEL, update::VERSION))).child(app_action)),
        );
        if refusal.is_none() {
            let checked = u.and_then(|u| u.last_checked).map(clock_time).unwrap_or_else(|| "Not yet".into());
            let shown = match &phase {
                Phase::Ready(b) => format!("{b} installed, restart to finish"),
                _ => checked,
            };
            group = group.child(rows::irow(false, "line-update").child(rows::label(if matches!(phase, Phase::Ready(_)) { "Update" } else { "Last checked" })).child(rows::col().child(rows::quiet(shown))));
            let on = update::state::auto_on();
            group = group.child(rows::irow(false, "line-update").child(rows::label("Update automatically")).child(rows::switch_col(rows::switch(
                "app-auto-update",
                on,
                true,
                move |_, _, cx| {
                    let mut c = crate::config::load();
                    c.auto_update = !on;
                    if let Err(e) = crate::config::save(&c) {
                        crate::ui::shell::toast::error(cx, "Could not save the setting", Some(e.to_string()));
                    }
                    cx.refresh_windows();
                },
            ))));
        }
        match (&refusal, u.and_then(|u| u.error.clone())) {
            (Some(why), _) => notes.push(rows::note(format!("This copy does not update itself: {why}."), None).into_any_element()),
            (None, Some(e)) => notes.push(rows::bad_note(format!("The last update did not finish: {e}")).into_any_element()),
            (None, None) => notes.push(
                rows::note("kunai looks for a newer app every fifteen minutes and when you come back to it, checks it, installs it, and asks you to restart.", None)
                    .into_any_element(),
            ),
        }

        // The server this app talks to.
        let me = self.machines.iter().position(|m| m.info.is_self);
        let stats = me.and_then(|i| self.machines[i].stats.clone());
        let version = stats.as_ref().map(|s| if s.channel.is_empty() { s.kunai_version.clone() } else { format!("{} {}", s.channel, s.kunai_version) }).unwrap_or_else(|| "\u{2014}".into());
        let id = me.map(|i| self.machines[i].info.id.clone()).unwrap_or_default();
        let link = match me.and_then(|i| self.update_link(i, &id, cx)) {
            Some(update) => update,
            None if stats.is_some() => rows::link("check-version", "Check", cx.listener(|this, _, _, cx| this.check_version(cx))).into_any_element(),
            None => rows::idle_link("check-version", "Check").into_any_element(),
        };
        group = group.child(rows::irow(false, "line-server").child(rows::label("Server")).child(rows::col().child(rows::mono(version)).child(link)));
        if let Some(e) = &self.mach.version_error {
            notes.push(rows::bad_note(e.clone()).into_any_element());
        }
        rows::section("About", None, div().flex().flex_col().child(group).children(notes)).into_any_element()
    }
}

/// A moment as the clock on the wall says it: "14:05", or with the day once
/// it is not today.
fn clock_time(t: std::time::SystemTime) -> String {
    let Ok(ts) = jiff::Timestamp::try_from(t) else { return String::new() };
    let tz = jiff::tz::TimeZone::system();
    let z = ts.to_zoned(tz.clone());
    let today = jiff::Timestamp::now().to_zoned(tz).date();
    if z.date() == today { z.strftime("%H:%M").to_string() } else { z.strftime("%b %-d, %H:%M").to_string() }
}
