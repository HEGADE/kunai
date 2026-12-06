// The controls every tab shares, bound to the view: inputs in their boxes,
// drop-downs and row menus (one open at a time, keyed by name), and the rule
// that one flow is open at a time.

use super::look;
use super::rows;
use super::{SettingsView, accounts, providers};
use crate::ui::shell::input::TextInput;
use gpui::{AnyElement, App, Context, Entity, Focusable, SharedString, Window, prelude::*};
use std::rc::Rc;
use std::time::{Duration, Instant};

impl SettingsView {


    pub(super) fn any_flow_open(&self) -> bool {
        self.acc.step != accounts::Step::Idle
            || self.prov.step != providers::Step::Idle
            || self.chan.connecting.is_some()
            || self.net.editing
            || self.sched.form.is_some()
            || self.gh.show_key
            || self.mach.adding_open
            || self.server.open
    }

    /// One flow open at a time: everything half done is put away (a sign-in
    /// half done is cancelled on the server, as the web's reset does) before
    /// another starts.
    pub(super) fn close_flows(&mut self, cx: &mut Context<Self>) {
        self.reset_account_flow(cx);
        self.reset_provider_flow(cx);
        self.chan.connecting = None;
        Self::set_text(&self.inputs.channel_token, "", cx);
        self.cancel_pin(cx);
        self.sched.form = None;
        self.gh.show_key = false;
        self.gh.error = None;
        self.mach.adding_open = false;
        self.server.open = false;
        self.menu = None;
    }

    /// An input in its box, its focus ring drawn when it has the keyboard.
    pub(super) fn field(&self, input: &Entity<TextInput>, window: &Window, cx: &App) -> gpui::Div {
        let i = input.read(cx);
        let focused = i.focus_handle(cx).is_focused(window);
        if focused {
            self.focus_drawn.set(true);
        }
        rows::input_box(input.clone(), focused, i.is_mono())
    }

    /// Whether one of the panel's fields has the keyboard.
    pub(super) fn field_focused(&self, window: &Window, cx: &App) -> bool {
        let i = &self.inputs;
        [
            &i.machine_label,
            &i.machine_url,
            &i.account_name,
            &i.account_code,
            &i.provider_code,
            &i.provider_key,
            &i.channel_token,
            &i.app_id,
            &i.app_key,
            &i.pin,
            &i.pin_again,
            &i.sched_prompt,
            &i.sched_cwd,
            &i.sched_offset,
            &i.sched_at,
            &i.server_url,
        ]
        .into_iter()
        .any(|e| e.read(cx).focus_handle(cx).is_focused(window))
    }

    /// An input that sits in a row's column the way a drop-down does: its box
    /// starts left of the column's text edge so its text lands on that edge.
    pub(super) fn col_field(&self, input: &Entity<TextInput>, window: &Window, cx: &App) -> gpui::Div {
        use gpui::{Styled, px};
        self.field(input, window, cx).ml(px(-look::COL_TEXT)).w(px(look::COL_W)).pl(px(look::COL_TEXT)).h(px(look::CONTROL_H))
    }

    /// A callback for a widget that picks a value, routed back into the view.
    pub(super) fn pick(&self, cx: &mut Context<Self>, f: impl Fn(&mut Self, String, &mut Context<Self>) + 'static) -> impl Fn(String, &mut Window, &mut App) + Clone + 'static {
        let f = Rc::new(f);
        let weak = cx.weak_entity();
        move |v, _w, cx| {
            let f = f.clone();
            let _ = weak.update(cx, |this, cx| {
                this.menu = None;
                f(this, v, cx);
                cx.notify();
            });
        }
    }

    pub(super) fn toggle_menu(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.menu.as_deref() == Some(key) {
            self.menu = None;
        } else if self.menu_closed.as_ref().is_some_and(|(k, at)| k == key && at.elapsed() < Duration::from_millis(250)) {
            // The click that closed it from outside was on this opener.
        } else {
            self.menu = Some(key.to_string());
        }
        cx.notify();
    }

    pub(super) fn close_menu(&self, cx: &mut Context<Self>) -> impl Fn(&mut Window, &mut App) + 'static {
        let weak = cx.weak_entity();
        move |_w, cx| {
            let _ = weak.update(cx, |this, cx| {
                if let Some(k) = this.menu.take() {
                    this.menu_closed = Some((k, Instant::now()));
                }
                cx.notify();
            });
        }
    }

    /// A drop-down in a row's column, bound to a menu key.
    pub(super) fn dropdown(
        &self,
        key: &str,
        value: impl Into<SharedString>,
        entries: Vec<rows::Item>,
        current: &str,
        enabled: bool,
        cx: &mut Context<Self>,
        on_pick: impl Fn(&mut Self, String, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let open = self.menu.as_deref() == Some(key);
        let k = key.to_string();
        let mut d = rows::dropdown(SharedString::from(format!("pick-{key}")), value, open, enabled, cx.listener(move |this, _, _, cx| this.toggle_menu(&k, cx)));
        if open {
            let pick = self.pick(cx, on_pick);
            let close = self.close_menu(cx);
            d = d.child(rows::menu(key, entries, current, look::CONTROL_H + 4., false, pick, close));
        }
        d.into_any_element()
    }

    /// A menu hanging from a row (its other actions), drawn when open.
    pub(super) fn row_menu(&self, key: &str, entries: Vec<rows::Item>, cx: &mut Context<Self>, on_pick: impl Fn(&mut Self, String, &mut Context<Self>) + 'static) -> Option<AnyElement> {
        if self.menu.as_deref() != Some(key) {
            return None;
        }
        let pick = self.pick(cx, on_pick);
        let close = self.close_menu(cx);
        Some(rows::menu(key, entries, "", look::ROW_H - 4., true, pick, close).into_any_element())
    }
}
