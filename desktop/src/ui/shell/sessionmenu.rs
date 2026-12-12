// A session's menu: right-click on a sidebar row, or the caret beside the
// title in the top bar. One menu for both, so there is one design.
//
// Drawn in Calm rather than as a plain list: each item leads with its icon and
// ends with the key that does it while the menu is open, related items sit in
// quiet groups, and the two actions that end something (Close, Delete) are set
// apart at the bottom and tinted, Delete in the error colour. What the session
// is right now (pinned, snoozed until when) heads the menu, because the menu
// is where you go to change it. Snooze opens a small picker beside the menu
// with the times spelled out, so "This evening" says which hour it means.
//
// Deleting cannot be undone, so it asks once, plainly, naming what goes. A
// live session is closed first: the server refuses to delete a transcript a
// running CLI is still writing to.

use super::input::{InputEvent, TextInput};
use super::overlay::{MenuMode, Overlay, RowMenu, Target, button, field, note, panel};
use super::sidebar::ico;
use super::{Screen, Shell, toast};
use crate::theme;
use crate::ui::motion;
use gpui::{
    AnimationExt, AnyElement, ClickEvent, Context, Div, FontWeight, IntoElement, KeyDownEvent, Pixels, Point, Rgba, SharedString,
    Stateful, Window, div, prelude::*, px, relative,
};

const MENU_W: f32 = 232.;
const SNOOZE_W: f32 = 276.;
/// A row's height: tall enough for a 16px icon to breathe, short enough that
/// eight of them stay a menu rather than a page.
const ROW_H: f32 = 34.;

/// Hover and press grounds, a step and two below the panel's white.
fn hover_bg() -> Rgba {
    theme::pick(0xf3f1ec, 0x161616)
}
fn press_bg() -> Rgba {
    theme::pick(0xe9e6df, 0x222222)
}
/// The destructive rows' grounds: warm for Close, the error colour's own
/// tint for Delete, so the hover itself says which kind of thing this is.
fn close_hover() -> Rgba {
    theme::pick(0xf6eee8, 0x1f1008)
}
fn close_press() -> Rgba {
    theme::pick(0xefe2d9, 0x2e170c)
}
/// Close's icon: the clay of the accent, quieted, so it reads as "ends
/// something" a step before Delete's red.
fn close_ink() -> Rgba {
    theme::pick(0x9c5a3c, 0xe0895f)
}
fn del_hover() -> Rgba {
    theme::pick(0xf9e9e5, 0x2a0c0a)
}
fn del_press() -> Rgba {
    theme::pick(0xf3d9d2, 0x3a1210)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tone {
    Plain,
    Close,
    Delete,
}

/// "S", "⌫": the key a row answers to while the menu is open. Single keys
/// only: a modifier glyph is not in every face this is set in.
fn keycap(label: &str) -> impl IntoElement {
    // The keys still work while the menu is open; the approved menu does not
    // print them, so they stay out of the way of the words.
    let _ = label;
    div()
}

#[allow(dead_code)]
fn keycap_drawn(label: &str) -> impl IntoElement {
    let t = theme::calm();
    div()
        .flex_none()
        .min_w(px(20.))
        .h(px(20.))
        .px(px(5.))
        .rounded(px(5.))
        .border_1()
        .border_color(t.line)
        .flex()
        .items_center()
        .justify_center()
        .font_family(theme::MONO)
        .text_size(px(11.))
        .text_color(t.text3)
        .child(label.to_string())
}

/// One item: icon, label (and an optional quieter line under it), then
/// whatever sits at the right (a time, a caret, a key).
fn entry(
    id: impl Into<SharedString>,
    icon: &'static str,
    label: impl Into<SharedString>,
    sub: Option<String>,
    right: Vec<AnyElement>,
    tone: Tone,
    open: bool,
) -> Stateful<Div> {
    let a = theme::astra();
    let (ink, glyph) = match tone {
        Tone::Plain | Tone::Close => (a.ink, a.muted),
        Tone::Delete => (a.danger, a.danger),
    };
    let _ = (hover_bg, press_bg, close_hover, close_press, close_ink, del_hover, del_press);
    div()
        .id(id.into())
        .flex()
        .items_center()
        .gap(px(10.))
        .min_h(px(ROW_H))
        .px(px(10.))
        .py(px(7.))
        .rounded(px(7.))
        .cursor_pointer()
        .when(open, move |d| d.bg(a.hover))
        .hover(move |s| s.bg(a.hover))
        .child(ico(astra_icon(icon), 16., glyph))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(13.5))
                        .line_height(px(20.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(label.into()),
                )
                .children(sub.map(|s| {
                    div().text_size(px(12.)).line_height(px(17.)).font_weight(FontWeight::NORMAL).text_color(a.muted).whitespace_nowrap().overflow_hidden().text_ellipsis().child(s)
                })),
        )
        .children(right)
}

fn hint(text: impl Into<SharedString>) -> AnyElement {
    div().flex_none().text_size(px(12.5)).text_color(theme::calm().text3).child(text.into()).into_any_element()
}

fn divider() -> Div {
    super::astrapop::pop_sep()
}

/// The design's glyph for an item, where it draws one.
fn astra_icon(name: &'static str) -> &'static str {
    match name {
        "push-pin" => "a-pin",
        "pencil-simple" => "a-pencil",
        "info" => "a-info",
        "export" => "a-share",
        "x" => "a-close",
        "moon" => "a-moon",
        "trash" => "a-trash",
        other => other,
    }
}

/// A time the snooze ends, the way a person says it: "4:15 PM" today,
/// "Tue 9 AM" within the week, "Dec 14, 9 AM" beyond it.
pub(super) fn when_label(until_ms: i64, now: &jiff::Zoned) -> String {
    let Ok(ts) = jiff::Timestamp::from_millisecond(until_ms) else { return String::new() };
    let at = ts.to_zoned(now.time_zone().clone());
    let clock = if at.minute() == 0 { at.strftime("%-I %p").to_string() } else { at.strftime("%-I:%M %p").to_string() };
    let days = (at.date() - now.date()).get_days();
    match days {
        0 => clock,
        1..=6 => format!("{} {clock}", at.strftime("%a")),
        _ => format!("{}, {clock}", at.strftime("%b %-d")),
    }
}

/// A preset's time in grey. "Tomorrow morning" already names the day, so its
/// time is the hour alone; saying "Mon" beside "Tomorrow" is the same fact
/// twice and cost the label its last word.
fn preset_time(label: &str, until: i64, now: &jiff::Zoned) -> String {
    let full = when_label(until, now);
    if label.starts_with("Tomorrow") {
        return full.split_once(' ').map(|(_, clock)| clock.to_string()).unwrap_or(full);
    }
    full
}

/// Snooze presets with the words the menu uses. On a Sunday "next week" is
/// tomorrow morning, and two rows naming the same Monday 9 AM is a choice
/// that is not one, so the second is left out.
fn presets(now: &jiff::Zoned) -> Vec<(&'static str, i64)> {
    let mut out: Vec<(&'static str, i64)> = Vec::new();
    for (label, until) in crate::api::sidebar::snooze_presets(now) {
        if out.iter().any(|(_, u)| *u == until) {
            continue;
        }
        let label = match label {
            "In 1 hour" => "1 hour",
            "Tomorrow 9am" => "Tomorrow morning",
            other => other,
        };
        out.push((label, until));
    }
    out
}

impl Shell {
    pub(super) fn open_menu(&mut self, id: &str, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.set_overlay(Overlay::Menu(RowMenu { id: id.into(), at, mode: MenuMode::Menu, input: None, _sub: None }), cx);
        // The keyboard comes to the menu, so its keys work at once.
        window.focus(&self.focus, cx);
    }

    fn set_menu_mode(&mut self, mode: MenuMode, cx: &mut Context<Self>) {
        if let Some(Overlay::Menu(m)) = self.overlay.as_mut() {
            m.mode = mode;
        }
        cx.notify();
    }

    fn start_edit(&mut self, workspace: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Menu(m)) = self.overlay.as_ref() else { return };
        let Some(t) = self.target(&m.id) else { return };
        let current = if workspace { t.workspace } else { t.title };
        let input = cx.new(|cx| {
            let mut i = TextInput::new(if workspace { "Workspace name" } else { "Session name" }, cx);
            i.set_text(&current, cx);
            i
        });
        let sub = cx.subscribe_in(&input, window, move |this, input, ev: &InputEvent, window, cx| match ev {
            InputEvent::Submit => {
                let text = input.read(cx).text().to_string();
                this.save_edit(text, window, cx);
            }
            InputEvent::Cancel => this.close_overlay(window, cx),
            _ => {}
        });
        input.update(cx, |i, cx| i.focus(window, cx));
        if let Some(Overlay::Menu(m)) = self.overlay.as_mut() {
            m.mode = if workspace { MenuMode::Workspace } else { MenuMode::Rename };
            m.input = Some(input);
            m._sub = Some(sub);
        }
        cx.notify();
    }

    fn save_edit(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Menu(m)) = self.overlay.as_ref() else { return };
        let (id, workspace) = (m.id.clone(), m.mode == MenuMode::Workspace);
        self.close_overlay(window, cx);
        self.rename(&id, text, workspace, cx);
    }

    /// Deletes a session for good. A live one is closed first, in the same
    /// request chain, since the server will not delete what is still running.
    fn delete_for_good(&mut self, target: &Target, cx: &mut Context<Self>) {
        let (sid, live) = (target.id.clone(), target.live);
        let s = sid.clone();
        self.call_for(
            &sid.clone(),
            cx,
            move |c| {
                if live {
                    c.close_session(&s)?;
                }
                c.delete_history(&s)
            },
            move |this, res, cx| match res {
                Ok(()) => {
                    this.live.retain(|m| m.id != sid);
                    this.history.retain(|h| h.id != sid);
                    if let Some(Overlay::Palette(p)) = this.overlay.as_mut()
                        && let Some(all) = p.all.as_mut()
                    {
                        all.retain(|h| h.id != sid);
                    }
                    this.close_tab(&sid, cx);
                    if this.open.as_ref().is_some_and(|o| o.id == sid) {
                        this.open = None;
                        if this.screen == Screen::Session {
                            this.go_home(cx);
                        }
                    }
                    if this.selected.as_deref() == Some(sid.as_str()) {
                        this.selected = None;
                    }
                    toast::success(cx, "Session deleted", Some("Its transcript is gone from this machine.".into()));
                    this.kick();
                }
                Err(e) => {
                    toast::error(cx, "Could not delete it", Some(format!("{e:#}")));
                    this.kick();
                }
            },
        );
    }

    /// The menu's keys, while it has the keyboard (open_menu gives it). A
    /// field being typed into (Rename) has the keyboard instead, so its
    /// letters never reach here.
    pub(super) fn menu_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Menu(m)) = self.overlay.as_ref() else { return };
        if !self.focus.is_focused(window) || ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform {
            return;
        }
        let (id, mode, at) = (m.id.clone(), m.mode, m.at);
        let Some(target) = self.target(&id) else { return };
        let key = ev.keystroke.key.as_str();
        let shift = ev.keystroke.modifiers.shift;
        match mode {
            MenuMode::Snooze => {
                if let Some(n) = key.parse::<usize>().ok().filter(|n| *n >= 1) {
                    if let Some((_, until)) = presets(&jiff::Zoned::now()).get(n - 1).copied() {
                        self.close_overlay(window, cx);
                        self.set_snooze(&id, until, cx);
                    }
                } else if matches!(key, "left" | "s") {
                    self.set_menu_mode(MenuMode::Menu, cx);
                }
            }
            MenuMode::ConfirmDelete => {
                if key == "enter" {
                    self.close_overlay(window, cx);
                    self.delete_for_good(&target, cx);
                }
            }
            MenuMode::Menu => match (key, shift) {
                ("p", false) => {
                    self.close_overlay(window, cx);
                    self.set_pinned(&id, !target.pinned, cx);
                }
                ("s", false) if target.snoozed_until > 0 => {
                    self.close_overlay(window, cx);
                    self.set_snooze(&id, 0, cx);
                }
                ("s", false) | ("right", _) => self.set_menu_mode(MenuMode::Snooze, cx),
                ("r", false) => self.start_edit(false, window, cx),
                ("n", false) if target.projects > 1 || !target.workspace.is_empty() => self.start_edit(true, window, cx),
                ("i", false) => self.set_overlay(Overlay::Info { id, at }, cx),
                ("l", false) if target.live => self.open_share(&id, window, cx),
                ("w", false) if target.live => {
                    self.close_overlay(window, cx);
                    self.close_session(&id, cx);
                }
                ("backspace" | "delete", _) => self.set_menu_mode(MenuMode::ConfirmDelete, cx),
                _ => {}
            },
            _ => {}
        }
    }

    pub(super) fn render_row_menu(&self, m: &RowMenu, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let Some(target) = self.target(&m.id) else { return panel(240.).child(note("This session is gone.")).into_any_element() };
        match m.mode {
            MenuMode::Rename | MenuMode::Workspace => self.render_edit(m, cx).into_any_element(),
            MenuMode::ConfirmDelete => self.render_confirm_delete(&target, cx).into_any_element(),
            MenuMode::Menu | MenuMode::Snooze => {
                let menu = self.render_items(m, &target, window, cx);
                let _ = t;
                menu.with_animation(
                    SharedString::from(format!("smenu-{}", m.id)),
                    motion::arrive(motion::QUICK),
                    |d, p| d.opacity(p).mt(px(motion::lerp(-motion::travel::DROP, 0., p))),
                )
                .into_any_element()
            }
        }
    }

    fn render_items(&self, m: &RowMenu, target: &Target, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = theme::calm();
        let now = jiff::Zoned::now();
        let id = target.id.clone();
        let snoozed = target.snoozed_until > crate::ui::shell::now_ms();
        let mut p = super::astrapop::pop(MENU_W, 13.);

        // What it is now, when it is anything: the menu is where it changes.
        if target.pinned || snoozed {
            let mut state = div().flex().items_center().gap(px(12.)).px(px(9.)).pt(px(6.)).pb(px(7.)).text_size(px(12.)).text_color(t.text2);
            if target.pinned {
                state = state.child(div().flex().items_center().gap(px(5.)).child(ico("push-pin-fill", 13., t.accent)).child("Pinned"));
            }
            if snoozed {
                state = state.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(ico("moon", 13., t.run))
                        .child(format!("Snoozed until {}", when_label(target.snoozed_until, &now))),
                );
            }
            p = p.child(state).child(divider().mt(px(0.)));
        }

        // What it is called and what it is.
        p = p.child(
            entry("m-rename", "pencil-simple", "Rename", None, vec![keycap("R").into_any_element()], Tone::Plain, false)
                .on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.start_edit(false, w, cx))),
        );
        if target.projects > 1 || !target.workspace.is_empty() {
            let label = if target.workspace.is_empty() { "Name workspace" } else { "Rename workspace" };
            p = p.child(
                entry("m-ws", "stack", label, None, vec![keycap("N").into_any_element()], Tone::Plain, false)
                    .on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.start_edit(true, w, cx))),
            );
        }
        // Where it sits in the list.
        let pinned = target.pinned;
        p = p.child(
            entry("m-pin", "push-pin", if pinned { "Unpin" } else { "Pin" }, None, vec![keycap("P").into_any_element()], Tone::Plain, false)
                .on_click(cx.listener({
                    let id = id.clone();
                    move |this, _: &ClickEvent, w, cx| {
                        this.close_overlay(w, cx);
                        this.set_pinned(&id, !pinned, cx);
                    }
                })),
        );
        if snoozed {
            p = p.child(
                entry(
                    "m-snooze",
                    "moon",
                    "Unsnooze",
                    None,
                    vec![hint(format!("until {}", when_label(target.snoozed_until, &now))), keycap("S").into_any_element()],
                    Tone::Plain,
                    false,
                )
                .on_click(cx.listener({
                    let id = id.clone();
                    move |this, _: &ClickEvent, w, cx| {
                        this.close_overlay(w, cx);
                        this.set_snooze(&id, 0, cx);
                    }
                })),
            );
        } else {
            let open = m.mode == MenuMode::Snooze;
            let mut row = entry(
                "m-snooze",
                "moon",
                "Snooze until",
                None,
                vec![ico("a-right-c", 14., theme::astra().muted).into_any_element(), keycap("S").into_any_element()],
                Tone::Plain,
                open,
            )
            .relative()
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.set_menu_mode(if open { MenuMode::Menu } else { MenuMode::Snooze }, cx);
            }));
            if open {
                // Beside the menu, on whichever side the window has room for.
                let right = f32::from(m.at.x) + MENU_W + SNOOZE_W + 24. <= f32::from(window.viewport_size().width);
                let fly = self.render_snooze(target, &now, cx);
                let holder = div().absolute().top(px(-10.));
                row = row.child(if right { holder.left(relative(1.)).pl(px(11.)) } else { holder.right(relative(1.)).pr(px(11.)) }.child(fly));
            }
            p = p.child(row);
        }

        p = p.child(divider());
        if target.live {
            p = p.child(
                entry("m-share", "export", "Share\u{2026}", None, vec![keycap("L").into_any_element()], Tone::Plain, false)
                    .on_click(cx.listener({
                        let id = id.clone();
                        move |this, _: &ClickEvent, w, cx| this.open_share(&id, w, cx)
                    })),
            );
        }

        let at = m.at;
        p = p.child(
            entry("m-info", "info", "Session details", None, vec![keycap("I").into_any_element()], Tone::Plain, false).on_click(
                cx.listener({
                    let id = id.clone();
                    move |this, _: &ClickEvent, _, cx| this.set_overlay(Overlay::Info { id: id.clone(), at }, cx)
                }),
            ),
        );
        // The two that end something, apart and tinted.
        p = p.child(divider());
        if target.live {
            p = p.child(
                entry(
                    "m-close",
                    "x",
                    "Close session",
                    None,
                    vec![keycap("W").into_any_element()],
                    Tone::Close,
                    false,
                )
                .on_click(cx.listener({
                    let id = id.clone();
                    move |this, _: &ClickEvent, w, cx| {
                        this.close_overlay(w, cx);
                        this.close_session(&id, cx);
                    }
                })),
            );
        }
        p.child(
            entry("m-delete", "trash", "Delete\u{2026}", None, vec![keycap("\u{232b}").into_any_element()], Tone::Delete, false)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.set_menu_mode(MenuMode::ConfirmDelete, cx))),
        )
    }

    /// The snooze picker: when it comes back, with the time spelled out.
    fn render_snooze(&self, target: &Target, now: &jiff::Zoned, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let _ = t;
        let mut p = super::astrapop::pop(SNOOZE_W, 13.).child(super::astrapop::pop_heading("Snooze until"));
        for (i, (label, until)) in presets(now).into_iter().enumerate() {
            let id = target.id.clone();
            let icon = match label {
                "1 hour" => "hourglass-medium",
                "This evening" => "moon",
                "Tomorrow morning" => "sparkle",
                _ => "calendar-plus",
            };
            p = p.child(
                entry(
                    SharedString::from(format!("m-sn-{i}")),
                    icon,
                    label,
                    None,
                    vec![hint(preset_time(label, until, now)), keycap(&(i + 1).to_string()).into_any_element()],
                    Tone::Plain,
                    false,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                    cx.stop_propagation();
                    this.close_overlay(w, cx);
                    this.set_snooze(&id, until, cx);
                })),
            );
        }
        // Only a live session can raise its hand; a past one just waits.
        let foot = if target.live { "It comes back early if it needs you." } else { "It comes back to the list then." };
        p.child(div().px(px(9.)).pt(px(5.)).pb(px(6.)).text_size(px(12.)).text_color(t.text3).child(foot))
            .with_animation("snooze-fly", motion::arrive(motion::QUICK), |d, p| d.opacity(p))
            .into_any_element()
    }

    fn render_edit(&self, m: &RowMenu, cx: &mut Context<Self>) -> Div {
        let t = theme::calm();
        let ws = m.mode == MenuMode::Workspace;
        let mut p = panel(280.).p(px(10.)).gap(px(8.));
        if ws {
            p = p.child(
                div()
                    .text_size(px(12.5))
                    .text_color(t.text2)
                    .child("Groups this session in the sidebar. Sessions sharing a name group together; clear it to go back to the folder."),
            );
        }
        if let Some(input) = &m.input {
            p = p.child(field(input));
        }
        p.child(
            div()
                .flex()
                .justify_end()
                .gap(px(6.))
                .child(button("edit-cancel", "Cancel", false, true).on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.close_overlay(w, cx))))
                .child(button("edit-save", "Save", true, true).on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                    let text = match &this.overlay {
                        Some(Overlay::Menu(m)) => m.input.as_ref().map(|i| i.read(cx).text().to_string()).unwrap_or_default(),
                        _ => return,
                    };
                    this.save_edit(text, w, cx);
                }))),
        )
    }

    /// Asked once, plainly, naming what goes.
    fn render_confirm_delete(&self, target: &Target, cx: &mut Context<Self>) -> Div {
        let t = theme::calm();
        let what = if target.live {
            "This ends the session and removes its transcript from this machine. It leaves Recent and can't be resumed or undone."
        } else {
            "Its transcript is removed from this machine. It leaves Recent and can't be resumed or undone."
        };
        let title = if target.title.trim().is_empty() { "Untitled session".to_string() } else { target.title.trim().to_string() };
        let danger: Rgba = t.del;
        panel(316.)
            .p(px(14.))
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(11.))
                    .child(
                        div()
                            .size(px(30.))
                            .flex_none()
                            .rounded_full()
                            .bg(del_hover())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(ico("trash", 16., danger)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .h(px(30.))
                                    .flex()
                                    .items_center()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text)
                                    .child("Delete this session?"),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(18.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(title),
                            )
                            .child(div().mt(px(4.)).text_size(px(12.5)).line_height(px(18.)).text_color(t.text2).child(what)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(button("del-cancel", "Cancel", false, true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.set_menu_mode(MenuMode::Menu, cx);
                    })))
                    .child(
                        button("del-go", "Delete", true, true).bg(danger).on_click(cx.listener({
                            let target = target.clone();
                            move |this, _: &ClickEvent, w, cx| {
                                this.close_overlay(w, cx);
                                this.delete_for_good(&target, cx);
                            }
                        })),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> jiff::Zoned {
        format!("{s}[UTC]").parse().unwrap()
    }

    #[test]
    fn snooze_times_read_the_way_a_person_says_them() {
        let now = at("2026-12-04T14:20:00");
        let ms = |s: &str| at(s).timestamp().as_millisecond();
        assert_eq!(when_label(ms("2026-12-04T15:20:00"), &now), "3:20 PM");
        assert_eq!(when_label(ms("2026-12-04T18:00:00"), &now), "6 PM");
        assert_eq!(when_label(ms("2026-12-05T09:00:00"), &now), "Sat 9 AM");
        assert_eq!(when_label(ms("2026-12-07T09:00:00"), &now), "Mon 9 AM");
        assert_eq!(when_label(ms("2026-12-14T09:00:00"), &now), "Dec 14, 9 AM");
    }

    // On a Sunday next week IS tomorrow morning; one row, not two.
    #[test]
    fn a_sunday_offers_monday_once() {
        let sunday = at("2026-12-06T14:20:00");
        let p = presets(&sunday);
        let labels: Vec<_> = p.iter().map(|p| p.0).collect();
        assert_eq!(labels, ["1 hour", "This evening", "Tomorrow morning"]);
        assert_eq!(preset_time("Tomorrow morning", p[2].1, &sunday), "9 AM");
        assert_eq!(preset_time("1 hour", p[0].1, &sunday), "3:20 PM");
    }

    #[test]
    fn presets_use_the_menus_words() {
        let now = at("2026-12-04T14:20:00");
        let labels: Vec<_> = presets(&now).into_iter().map(|p| p.0).collect();
        assert_eq!(labels, ["1 hour", "This evening", "Tomorrow morning", "Next week"]);
    }
}
