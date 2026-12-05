// What floats over the frame: the search palette (which is also "View all
// sessions"), a session's menu (right-click on a row, or the title in the top
// bar), the chat header's overflow menu, session details, the "Needs you" list
// and the account and machine switcher. The share dialog and the small forms
// live in share.rs and forms.rs; this file draws the layer they all sit on.
//
// One layer, one rule: everything floats over a scrim that covers the window,
// and a press anywhere on the scrim closes it (Escape does too). That is what
// makes every menu close on an outside click, and it means pressing a menu's
// own button while the menu is open closes it rather than opening it again.

use super::input::{InputEvent, TextInput};
use super::sidebar::ico;
use super::{Screen, Shell, forms, home, scrim_color, share, toast};
use crate::api::chat::project_name;
use crate::api::wire::{Command, HistoryEntry};
use crate::model::SessionState;
use crate::theme;
use gpui::{
    Anchor, AnyElement, ClickEvent, ClipboardItem, Context, Div, Entity, FontWeight, IntoElement, MouseButton, Pixels,
    Point, ScrollHandle, SharedString, Stateful, Subscription, Window, anchored, div, point, prelude::*, px, rgb,
};

pub enum Overlay {
    Palette(Palette),
    Menu(RowMenu),
    More { at: Point<Pixels>, arm_close: bool },
    Info { id: String, at: Point<Pixels> },
    Needs { at: Point<Pixels> },
    Account { at: Point<Pixels> },
    Pick { which: home::Pick, at: Point<Pixels> },
    Share(share::ShareDialog),
    Browse(forms::Browse),
    Loop(forms::LoopForm),
    Schedule(forms::ScheduleForm),
    /// What a subagent did, by the Agent call that started it.
    Agent { tool_use_id: String },
}

pub struct Palette {
    pub input: Entity<TextInput>,
    /// What is typed, mirrored on every keystroke.
    pub query: String,
    pub sel: usize,
    /// Every past session, once read (the sidebar only polls the newest).
    pub all: Option<Vec<HistoryEntry>>,
    /// Opened as "View all sessions" rather than as search.
    pub all_mode: bool,
    pub scroll: ScrollHandle,
    pub _sub: Subscription,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MenuMode {
    Menu,
    Rename,
    Workspace,
    ConfirmDelete,
    /// Choosing how long to park it.
    Snooze,
}

pub struct RowMenu {
    pub id: String,
    pub at: Point<Pixels>,
    pub mode: MenuMode,
    pub input: Option<Entity<TextInput>>,
    pub _sub: Option<Subscription>,
}

/// What a menu needs to know about the session it is for.
pub struct Target {
    pub id: String,
    pub live: bool,
    pub title: String,
    pub pinned: bool,
    pub workspace: String,
    pub projects: i64,
    pub cwd: String,
    pub branch: String,
    pub cli: String,
    /// Parked on the snoozed shelf until (unix ms); 0 for not.
    pub snoozed_until: i64,
}

/// One palette result.
pub struct Hit {
    pub id: String,
    pub title: String,
    pub sub: String,
    pub live: bool,
    pub state: SessionState,
}

/// The panel every menu is drawn in.
pub(super) fn panel(w: f32) -> Div {
    let t = theme::calm();
    div()
        .occlude()
        .w(px(w))
        .p(px(4.))
        .rounded(px(12.))
        .bg(t.box_bg)
        .border_1()
        .border_color(t.line)
        .shadow_lg()
        .flex()
        .flex_col()
}

/// A menu row: the label, an optional quieter hint under it, and a check.
pub(super) fn item(id: impl Into<SharedString>, label: impl Into<SharedString>, hint: Option<String>, check: bool, danger: bool) -> Stateful<Div> {
    item_led(id, None, label, hint, check, danger)
}

/// An item with something before its words: the account switcher's brand marks.
pub(super) fn item_led(
    id: impl Into<SharedString>,
    lead: Option<gpui::AnyElement>,
    label: impl Into<SharedString>,
    hint: Option<String>,
    check: bool,
    danger: bool,
) -> Stateful<Div> {
    let t = theme::calm();
    div()
        .id(id.into())
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(10.))
        .py(px(6.))
        .rounded(px(8.))
        .cursor_pointer()
        .hover(|s| s.bg(theme::calm().sunk))
        .children(lead)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if danger { t.del } else { t.text })
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(label.into()),
                )
                .children(hint.map(|h| {
                    div().text_size(px(12.)).text_color(t.text3).whitespace_nowrap().overflow_hidden().text_ellipsis().child(h)
                })),
        )
        .child(div().w(px(16.)).flex_none().when(check, |d| d.child(ico("check", 15., t.text))))
}

pub(super) fn heading(label: impl Into<SharedString>) -> Div {
    div().px(px(10.)).pt(px(8.)).pb(px(4.)).text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(theme::calm().text3).child(label.into())
}

pub(super) fn sep() -> Div {
    div().my(px(4.)).mx(px(6.)).h(px(1.)).bg(theme::calm().line)
}

pub(super) fn note(text: impl Into<SharedString>) -> Div {
    div().px(px(10.)).py(px(6.)).text_size(px(12.5)).text_color(theme::calm().text3).child(text.into())
}

/// A bordered text field around a TextInput.
pub(super) fn field(input: &Entity<TextInput>) -> Div {
    let t = theme::calm();
    div()
        .h(px(34.))
        .px(px(10.))
        .rounded(px(9.))
        .border_1()
        .border_color(t.line_strong)
        .bg(t.box_bg)
        .flex()
        .items_center()
        .text_size(px(14.))
        .child(input.clone())
}

/// A button: the primary one is filled, the rest are quiet.
pub(super) fn button(id: impl Into<SharedString>, label: impl Into<SharedString>, primary: bool, enabled: bool) -> Stateful<Div> {
    let t = theme::calm();
    div()
        .id(id.into())
        .h(px(32.))
        .px(px(14.))
        .rounded(px(9.))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(13.5))
        .font_weight(FontWeight::MEDIUM)
        // The main action is clay, as Send and Allow are: one colour for "do it"
        // across the app, not black in dialogs and clay in the conversation.
        .when(primary, |d| d.bg(t.accent).text_color(rgb(0xffffff)).when(!enabled, |d| d.opacity(0.45)))
        .when(!primary, |d| d.border_1().border_color(t.line_strong).bg(t.box_bg).text_color(if enabled { t.text } else { t.text3 }))
        .when(enabled, |d| d.cursor_pointer().hover(|s| s.opacity(0.88)))
        .child(label.into())
}

/// A panel floated at a point of the window, kept on screen.
fn float(at: Point<Pixels>, anchor: Anchor, child: impl IntoElement) -> AnyElement {
    anchored().position(at).anchor(anchor).snap_to_window_with_margin(px(8.)).child(child).into_any_element()
}

/// A dialog, centred near the top of the window.
pub(super) fn dialog(child: impl IntoElement) -> AnyElement {
    div().absolute().top_0().left_0().size_full().flex().justify_center().items_start().pt(px(72.)).child(child).into_any_element()
}

fn folder_of(path: &str) -> String {
    project_name(path).unwrap_or_else(|| path.to_string())
}

impl Shell {
    pub(super) fn render_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let o = self.overlay.as_ref()?;
        let modal = matches!(
            o,
            Overlay::Palette(_) | Overlay::Share(_) | Overlay::Browse(_) | Overlay::Loop(_) | Overlay::Schedule(_) | Overlay::Agent { .. }
        );
        let content = match o {
            Overlay::Palette(p) => dialog(self.render_palette(p, cx)),
            Overlay::Menu(m) => float(m.at, Anchor::TopLeft, self.render_row_menu(m, cx)),
            Overlay::More { at, arm_close } => float(*at, Anchor::TopRight, self.render_more(*arm_close, cx)),
            Overlay::Info { id, at } => float(*at, Anchor::TopLeft, self.render_info(id, cx)),
            Overlay::Needs { at } => float(*at, Anchor::TopLeft, self.render_needs(cx)),
            Overlay::Account { at } => float(*at, Anchor::BottomLeft, self.render_account(cx)),
            Overlay::Pick { which, at } => float(*at, Anchor::TopLeft, self.render_pick(*which, cx)),
            Overlay::Share(s) => dialog(self.render_share(s, cx)),
            Overlay::Browse(b) => dialog(self.render_browse(b, cx)),
            Overlay::Loop(l) => dialog(self.render_loop(l, cx)),
            Overlay::Schedule(s) => dialog(self.render_schedule(s, cx)),
            Overlay::Agent { tool_use_id } => dialog(self.render_agent_trace(tool_use_id, cx)),
        };
        let _ = window;
        Some(
            div()
                .id("overlay")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .when(modal, |d| d.bg(scrim_color()))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.close_overlay(window, cx)))
                .on_mouse_down(MouseButton::Right, cx.listener(|this, _, window, cx| this.close_overlay(window, cx)))
                .child(content)
                .into_any_element(),
        )
    }

    // --- the session a menu is about ---

    pub(super) fn target(&self, id: &str) -> Option<Target> {
        if let Some(rows) = &self.fixture_rows {
            let r = rows.iter().find(|r| &*r.id == id)?;
            return Some(Target {
                id: id.into(),
                live: r.state != SessionState::Ended,
                title: r.title.clone(),
                pinned: false,
                workspace: String::new(),
                projects: 0,
                cwd: "/home/me/coding/kunai".into(),
                branch: "main".into(),
                cli: "work".into(),
                snoozed_until: 0,
            });
        }
        if let Some(m) = self.live.iter().find(|m| m.id == id) {
            let title = crate::api::sidebar::live_row(m, "").title;
            return Some(Target {
                id: id.into(),
                live: true,
                title,
                pinned: m.pinned,
                workspace: m.workspace.clone(),
                projects: m.projects,
                cwd: m.cwd.clone(),
                branch: m.branch.clone(),
                cli: m.cli.clone(),
                snoozed_until: m.snoozed_until,
            });
        }
        let h = self.history.iter().find(|h| h.id == id).cloned().or_else(|| self.overlay_history().into_iter().find(|h| h.id == id))?;
        Some(Target {
            id: id.into(),
            live: false,
            title: crate::api::chat::display_title(&h.title),
            pinned: h.pinned,
            workspace: h.workspace.clone(),
            projects: 0,
            cwd: h.cwd.clone(),
            branch: h.branch.clone(),
            cli: h.cli.clone(),
            snoozed_until: h.snoozed_until,
        })
    }

    /// The palette's full history list, if it is open and has one.
    pub(super) fn overlay_history(&self) -> Vec<HistoryEntry> {
        match &self.overlay {
            Some(Overlay::Palette(p)) => p.all.clone().unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    // --- search palette ---

    pub(super) fn open_palette(&mut self, all_mode: bool, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = if all_mode { "Search all sessions" } else { "Search sessions, folders, projects" };
        let input = cx.new(|cx| TextInput::new(placeholder, cx));
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| this.on_palette_input(ev, window, cx));
        input.update(cx, |i, cx| i.focus(window, cx));
        self.overlay = Some(Overlay::Palette(Palette { input, query: String::new(), sel: 0, all: None, all_mode, scroll: ScrollHandle::new(), _sub: sub }));
        if self.fixture_rows.is_some() {
            return cx.notify();
        }
        self.call(cx, |c| c.all_history(), |this, res, cx| match res {
            Ok(h) => {
                if let Some(Overlay::Palette(p)) = this.overlay.as_mut() {
                    p.all = Some(h);
                }
            }
            Err(e) => toast::error(cx, "Could not read past sessions", Some(format!("{e:#}"))),
        });
        cx.notify();
    }

    fn on_palette_input(&mut self, ev: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let (InputEvent::Changed, Some(Overlay::Palette(p))) = (ev, self.overlay.as_mut()) {
            p.query = p.input.read(cx).text().to_string();
        }
        let n = self.palette_hits().len();
        let Some(Overlay::Palette(p)) = self.overlay.as_mut() else { return };
        match ev {
            InputEvent::Changed => p.sel = 0,
            InputEvent::Up => p.sel = p.sel.saturating_sub(1),
            InputEvent::Down => p.sel = (p.sel + 1).min(n.saturating_sub(1)),
            InputEvent::Cancel => return self.close_overlay(window, cx),
            InputEvent::Submit => {
                let sel = p.sel;
                if let Some(hit) = self.palette_hits().into_iter().nth(sel) {
                    self.close_overlay(window, cx);
                    self.open_any(&hit.id, cx);
                }
                return;
            }
        }
        p.scroll.scroll_to_item(p.sel);
        cx.notify();
    }

    /// Live sessions first, then past ones, filtered by title, folder or
    /// project; what the web's sidebar search matches.
    pub(super) fn palette_hits(&self) -> Vec<Hit> {
        let Some(Overlay::Palette(p)) = &self.overlay else { return Vec::new() };
        let q = &p.query;
        let q = q.trim().to_lowercase();
        let matches = |fields: &[&str]| q.is_empty() || fields.iter().any(|f| f.to_lowercase().contains(&q));
        let mut out = Vec::new();
        if let Some(rows) = &self.fixture_rows {
            for r in rows.iter().filter(|r| matches(&[&r.title, r.project.as_deref().unwrap_or("")])) {
                out.push(Hit {
                    id: r.id.to_string(),
                    title: r.title.clone(),
                    sub: r.project.clone().unwrap_or_default(),
                    live: r.state != SessionState::Ended,
                    state: r.state,
                });
            }
            return out;
        }
        let machine = self.machine_name();
        for m in &self.live {
            let row = crate::api::sidebar::live_row(m, &machine);
            if !matches(&[&row.title, &m.cwd, &m.project, &m.repo, &m.workspace]) {
                continue;
            }
            let state = if self.open.as_ref().is_some_and(|o| o.id == m.id && o.chat.heard) {
                crate::api::sidebar::state_of(&self.open.as_ref().map(|o| o.chat.state.clone()).unwrap_or_default())
            } else {
                row.state
            };
            let status = match state {
                SessionState::Running => "Working",
                SessionState::AwaitingPermission => "Needs you",
                _ => "Open",
            };
            let folder = row.project.clone().unwrap_or_else(|| folder_of(&m.cwd));
            out.push(Hit { id: m.id.clone(), title: row.title, sub: format!("{folder} \u{b7} {status}"), live: true, state });
        }
        let all = p.all.as_ref().unwrap_or(&self.history);
        let now = super::now_ms();
        for h in all.iter().filter(|h| !self.live.iter().any(|m| m.id == h.id)) {
            if !matches(&[&h.title, &h.cwd, &h.project, &h.repo, &h.workspace]) {
                continue;
            }
            let mut parts = vec![crate::api::sidebar::group_label(&h.workspace, &h.repo, &h.project, &h.cwd)];
            if !h.cli.is_empty() {
                parts.push(h.cli.clone());
            }
            if let Some(t) = crate::api::sidebar::parse_time_ms(&h.mtime) {
                let ago = crate::api::sidebar::short_ago(now - t);
                if !ago.is_empty() {
                    parts.push(if ago == "now" { "just now".into() } else { format!("{ago} ago") });
                }
            }
            out.push(Hit {
                id: h.id.clone(),
                title: crate::api::chat::display_title(&h.title),
                sub: parts.join(" \u{b7} "),
                live: false,
                state: SessionState::Ended,
            });
            if out.len() >= 200 {
                break;
            }
        }
        out
    }

    fn render_palette(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let hits = self.palette_hits();
        let total = hits.len();
        let mut list = div().id("palette-list").track_scroll(&p.scroll).max_h(px(420.)).overflow_y_scroll().flex().flex_col().p(px(4.));
        if hits.is_empty() {
            let q = p.query.trim().to_string();
            let msg = if p.all.is_none() && self.fixture_rows.is_none() && self.client.is_some() {
                "Reading past sessions\u{2026}"
            } else if q.is_empty() {
                "No sessions yet"
            } else {
                "No matches. Try a different search."
            };
            list = list.child(note(msg));
        }
        for (i, hit) in hits.into_iter().enumerate() {
            let on = i == p.sel;
            let dot = match hit.state {
                SessionState::Running => Some(t.run),
                SessionState::AwaitingPermission => Some(t.ask),
                _ if hit.live => Some(t.ok),
                _ => None,
            };
            let id = hit.id.clone();
            list = list.child(
                div()
                    .id(SharedString::from(format!("hit-{i}")))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(t.sunk))
                    .hover(|s| s.bg(theme::calm().sunk))
                    .child(div().size(px(16.)).flex_none().flex().items_center().justify_center().child(match dot {
                        Some(c) => div().size(px(7.)).rounded_full().bg(c).into_any_element(),
                        None => ico("clock-counter-clockwise", 15., t.text3).into_any_element(),
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_size(px(14.)).whitespace_nowrap().overflow_hidden().text_ellipsis().child(hit.title))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_family(theme::MONO)
                                    .text_color(t.text3)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(hit.sub),
                            ),
                    )
                    .when(on, |d| d.child(ico("arrow-elbow-down-left", 14., t.text3)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.close_overlay(window, cx);
                        this.open_any(&id, cx);
                    })),
            );
        }
        let title = if p.all_mode { "All sessions" } else { "Search" };
        panel(600.)
            .p_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(14.))
                    .h(px(50.))
                    .border_b_1()
                    .border_color(t.line)
                    .child(ico("magnifying-glass", 17., t.text3))
                    .child(div().flex_1().text_size(px(15.)).child(p.input.clone()))
                    .child(div().text_size(px(12.)).text_color(t.text3).child(title)),
            )
            .child(list)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .px(px(14.))
                    .h(px(34.))
                    .border_t_1()
                    .border_color(t.line)
                    .text_size(px(12.))
                    .text_color(t.text3)
                    .child(format!("{total} session{}", if total == 1 { "" } else { "s" }))
                    .child(div().ml_auto().child("\u{2191}\u{2193} to move \u{b7} Enter to open \u{b7} Esc to close")),
            )
    }

    // --- a session's menu ---

    pub(super) fn open_menu(&mut self, id: &str, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.set_overlay(Overlay::Menu(RowMenu { id: id.into(), at, mode: MenuMode::Menu, input: None, _sub: None }), cx);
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

    fn render_row_menu(&self, m: &RowMenu, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let Some(target) = self.target(&m.id) else { return panel(240.).child(note("This session is gone.")) };
        match m.mode {
            MenuMode::Rename | MenuMode::Workspace => {
                let ws = m.mode == MenuMode::Workspace;
                let mut p = panel(280.).p(px(10.)).gap(px(8.));
                if ws {
                    p = p.child(
                        div().text_size(px(12.5)).text_color(t.text2).child(
                            "Groups this session in the sidebar. Sessions sharing a name group together; clear it to go back to the folder.",
                        ),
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
            MenuMode::ConfirmDelete => panel(280.)
                .p(px(10.))
                .gap(px(10.))
                .child(div().text_size(px(13.)).text_color(t.text2).child("Delete permanently? The transcript is removed and can't be resumed."))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(6.))
                        .child(button("del-cancel", "Cancel", false, true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            if let Some(Overlay::Menu(m)) = this.overlay.as_mut() {
                                m.mode = MenuMode::Menu;
                            }
                            cx.notify();
                        })))
                        .child(
                            button("del-go", "Delete", false, true).text_color(t.del).border_color(t.del).on_click(cx.listener({
                                let id = target.id.clone();
                                move |this, _: &ClickEvent, w, cx| {
                                    this.close_overlay(w, cx);
                                    this.delete_session(&id, cx);
                                }
                            })),
                        ),
                ),
            MenuMode::Snooze => {
                // Resolved when the menu opens, not when the row mounted. A
                // snoozed session still comes back early the moment it needs you.
                let mut p = panel(232.).child(
                    div().px(px(10.)).pt(px(6.)).pb(px(4.)).text_size(px(12.)).text_color(t.text3).child("Snooze until"),
                );
                for (i, (label, until)) in crate::api::sidebar::snooze_presets(&jiff::Zoned::now()).into_iter().enumerate() {
                    let id = target.id.clone();
                    p = p.child(item(SharedString::from(format!("m-sn-{i}")), label, None, false, false).on_click(cx.listener(
                        move |this, _: &ClickEvent, w, cx| {
                            this.close_overlay(w, cx);
                            this.set_snooze(&id, until, cx);
                        },
                    )));
                }
                p.child(div().px(px(10.)).pt(px(4.)).pb(px(6.)).text_size(px(12.)).text_color(t.text3).child("It comes back early if it needs you."))
            }
            MenuMode::Menu => {
                let id = target.id.clone();
                let at = m.at;
                let mut p = panel(232.).child(
                    item("m-pin", if target.pinned { "Unpin" } else { "Pin" }, None, false, false).on_click(cx.listener({
                        let id = id.clone();
                        let pinned = target.pinned;
                        move |this, _: &ClickEvent, w, cx| {
                            this.close_overlay(w, cx);
                            this.set_pinned(&id, !pinned, cx);
                        }
                    })),
                );
                // While it is parked the menu offers to wake it instead.
                p = if target.snoozed_until > 0 {
                    p.child(item("m-snooze", "Wake", None, false, false).on_click(cx.listener({
                        let id = id.clone();
                        move |this, _: &ClickEvent, w, cx| {
                            this.close_overlay(w, cx);
                            this.set_snooze(&id, 0, cx);
                        }
                    })))
                } else {
                    p.child(item("m-snooze", "Snooze\u{2026}", None, false, false).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let Some(Overlay::Menu(m)) = this.overlay.as_mut() {
                            m.mode = MenuMode::Snooze;
                        }
                        cx.notify();
                    })))
                };
                p = p.child(item("m-rename", "Rename", None, false, false).on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.start_edit(false, w, cx))));
                if target.projects > 1 || !target.workspace.is_empty() {
                    let label = if target.workspace.is_empty() { "Name workspace" } else { "Rename workspace" };
                    p = p.child(item("m-ws", label, None, false, false).on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.start_edit(true, w, cx))));
                }
                p = p.child(item("m-info", "Session details", None, false, false).on_click(cx.listener({
                    let id = id.clone();
                    move |this, _: &ClickEvent, _, cx| this.set_overlay(Overlay::Info { id: id.clone(), at }, cx)
                })));
                if target.live {
                    p = p.child(item("m-share", "Share\u{2026}", None, false, false).on_click(cx.listener({
                        let id = id.clone();
                        move |this, _: &ClickEvent, w, cx| this.open_share(&id, w, cx)
                    })));
                    p = p.child(sep()).child(item("m-close", "Close session", Some("Ends it; it stays in Recent".into()), false, false).on_click(
                        cx.listener({
                            let id = id.clone();
                            move |this, _: &ClickEvent, w, cx| {
                                this.close_overlay(w, cx);
                                this.close_session(&id, cx);
                            }
                        }),
                    ));
                } else {
                    p = p.child(sep()).child(item("m-delete", "Delete", None, false, true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        if let Some(Overlay::Menu(m)) = this.overlay.as_mut() {
                            m.mode = MenuMode::ConfirmDelete;
                        }
                        cx.notify();
                    })));
                }
                p
            }
        }
    }

    // --- the chat header's actions ---

    pub(super) fn open_more(&mut self, window: &Window, cx: &mut Context<Self>) {
        let w = f32::from(window.viewport_size().width);
        self.set_overlay(Overlay::More { at: point(px(w - 14.), px(50.)), arm_close: false }, cx);
    }

    fn render_more(&self, arm_close: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(id) = self.open.as_ref().map(|o| o.id.clone()).or_else(|| self.fixture_rows.as_ref().and(self.selected.clone())) else {
            return panel(240.).child(note("No session is open."));
        };
        let live = self.fixture_rows.is_some() || self.live.iter().any(|m| m.id == id);
        let looping = self.open.as_ref().is_some_and(|o| o.chat.note().is_some());
        let shared = self.shared.as_ref().is_some_and(|(s, on)| *s == id && *on);
        let at = Shell::under_bar(self.sidebar_width() + 16.);
        let mut p = panel(250.);
        if !live {
            return p.child(note("This session has ended. Reopen it from Recent to act on it."));
        }
        p = p
            .child(item("x-share", if shared { "Shared \u{2014} manage the link" } else { "Share\u{2026}" }, None, false, false).on_click(
                cx.listener({
                    let id = id.clone();
                    move |this, _: &ClickEvent, w, cx| this.open_share(&id, w, cx)
                }),
            ))
            .child(
                item("x-add", "Add project\u{2026}", Some("Another codebase for this session".into()), false, false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.open_browse(forms::Purpose::AddProject, cx))),
            );
        p = if looping {
            p.child(item("x-loop", "Stop the loop", None, false, false).on_click(cx.listener(|this, _: &ClickEvent, w, cx| {
                this.send(Command::stop_loop());
                this.close_overlay(w, cx);
                toast::info(cx, "Stopping the loop", None);
            })))
        } else {
            p.child(
                item("x-loop", "Run in a loop\u{2026}", Some("Run this prompt in a loop".into()), false, false)
                    .on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.open_loop(w, cx))),
            )
        };
        p.child(
            item("x-sched", "Schedule\u{2026}", Some("Schedule a prompt for later".into()), false, false)
                .on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.open_schedule(w, cx))),
        )
        .child(item("x-info", "Session details", Some("Folder, branch, account".into()), false, false).on_click(cx.listener({
            let id = id.clone();
            move |this, _: &ClickEvent, _, cx| this.set_overlay(Overlay::Info { id: id.clone(), at }, cx)
        })))
        .child(sep())
        .child(
            item(
                "x-close",
                if arm_close { "Click again to close" } else { "Close session" },
                Some("Ends it; it stays in Recent".into()),
                false,
                arm_close,
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                if let Some(Overlay::More { arm_close, .. }) = this.overlay.as_mut()
                    && !*arm_close
                {
                    *arm_close = true;
                    return cx.notify();
                }
                this.close_overlay(w, cx);
                this.close_session(&id, cx);
            })),
        )
    }

    // --- session details ---

    fn render_info(&self, id: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let Some(target) = self.target(id) else { return panel(300.).child(note("This session is gone.")) };
        let account = if target.cli.is_empty() { self.stats.clis.first().cloned().unwrap_or_default() } else { target.cli.clone() };
        let resume = format!("claude --resume {}", target.id);
        let row = |k: &'static str, v: String, copy: bool, idn: &'static str| {
            let value = v.clone();
            div()
                .id(idn)
                .flex()
                .items_start()
                .gap(px(10.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(8.))
                .when(copy, |d| d.cursor_pointer().hover(|s| s.bg(theme::calm().sunk)))
                .child(div().w(px(64.)).flex_none().text_size(px(12.)).text_color(t.text3).child(k))
                .child(div().flex_1().min_w_0().font_family(theme::MONO).text_size(px(12.5)).text_color(t.text).child(v))
                .when(copy, |d| {
                    d.child(ico("copy", 14., t.text3)).on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                        toast::success(cx, "Copied", None);
                    })
                })
        };
        let mut p = panel(380.).child(heading(target.title.clone())).child(row("Folder", target.cwd.clone(), true, "i-folder"));
        if !target.branch.is_empty() {
            p = p.child(row("Branch", target.branch.clone(), false, "i-branch"));
        }
        if !account.is_empty() {
            p = p.child(row("Account", account, false, "i-account"));
        }
        p = p.child(row("Machine", self.machine_name(), false, "i-machine")).child(row("Resume", resume, true, "i-resume"));
        let _ = cx;
        p
    }

    // --- needs you ---

    pub(super) fn open_needs(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let needs = self.needs_you();
        // One session waiting: go straight to it, as there is nothing to choose.
        if needs.len() == 1 {
            let row = needs[0].clone();
            self.overlay = None;
            return self.select_row(&row, cx);
        }
        self.set_overlay(Overlay::Needs { at }, cx);
    }

    fn render_needs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let needs = self.needs_you();
        let mut p = panel(280.).child(heading("Needs you"));
        if needs.is_empty() {
            return p.child(note("Nothing needs you right now."));
        }
        for (i, row) in needs.into_iter().enumerate() {
            let sub = row.project.clone();
            p = p.child(item(SharedString::from(format!("need-{i}")), row.title.clone(), sub, false, false).on_click(cx.listener(
                move |this, _: &ClickEvent, w, cx| {
                    this.close_overlay(w, cx);
                    this.select_row(&row, cx);
                },
            )));
        }
        p
    }

    // --- account and machine ---

    pub(super) fn open_account(&mut self, window: &Window, cx: &mut Context<Self>) {
        let h = f32::from(window.viewport_size().height);
        let x = if self.collapsed { 62. } else { 10. };
        self.set_overlay(Overlay::Account { at: point(px(x), px(h - 64.)) }, cx);
        // Each account's quota, read now (the server caches them a minute).
        for cli in self.stats.clis.clone() {
            let name = cli.clone();
            self.call(cx, move |c| c.usage_for(&cli), move |this, res, _| {
                if let Ok(u) = res {
                    this.quotas.insert(name, u);
                }
            });
        }
        // The fleet may have grown since start.
        self.refresh_machines(cx);
    }

    /// "Add a machine", from the machine picker. Once it is added, signing an
    /// account in on it is Settings > Accounts with that machine picked.
    pub(super) fn open_add_machine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.fixture_rows.is_some() {
            return toast::info(cx, "Not connected to a server", None);
        }
        let weak = cx.weak_entity();
        let hooks = crate::ui::addmachine::Hooks {
            // The shell re-reads the fleet whenever the sheet changes.
            added: std::rc::Rc::new(|_, _| {}),
            add_account: std::rc::Rc::new(move |m, cx| {
                let id = m.id.clone();
                let _ = weak.update(cx, |this, cx| {
                    this.show_screen(Screen::Settings, cx);
                    if let Some(v) = this.settings_view.clone() {
                        v.update(cx, |v, cx| v.open_accounts_for(&id, cx));
                    }
                });
            }),
        };
        crate::ui::addmachine::open(&self.home_server, hooks, window, cx);
    }

    /// "41% of 5h · 12% weekly", or why there is no number.
    fn quota_line(&self, cli: &str) -> Option<String> {
        if let Some(model) = self.stats.provider_models.get(cli) {
            let q = self.quotas.get(cli).and_then(|u| u.session.as_ref().map(|w| format!(" \u{b7} {}% used", w.percent.round() as i64)));
            return Some(format!("{model}{}", q.unwrap_or_default()));
        }
        let u = self.quotas.get(cli)?;
        let mut parts = Vec::new();
        if let Some(w) = &u.session {
            parts.push(format!("{}% of 5h", w.percent.round() as i64));
        }
        if let Some(w) = &u.weekly {
            parts.push(format!("{}% weekly", w.percent.round() as i64));
        }
        if parts.is_empty() && !u.unavailable.is_empty() {
            parts.push(u.unavailable.clone());
        }
        (!parts.is_empty()).then(|| parts.join(" \u{b7} "))
    }

    fn render_account(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.current_account();
        let in_session = self.screen == Screen::Session && self.open.is_some();
        let mut p = panel(300.).child(heading(if in_session { "Account for this session" } else { "Account for new sessions" }));
        if in_session && self.stats.clis.len() > 1 {
            p = p.child(note("Switches the account and resumes here. The new account re-reads the conversation once."));
        }
        if self.stats.clis.is_empty() {
            p = p.child(note("This machine reports no accounts yet."));
        }
        for (i, cli) in self.stats.clis.clone().into_iter().enumerate() {
            let on = cli == current;
            let hint = self.quota_line(&cli);
            let lead = crate::ui::brand::mark(self.brand_for(&cli), 16.).into_any_element();
            p = p.child(item_led(SharedString::from(format!("acct-{i}")), Some(lead), cli.clone(), hint, on, false).on_click(cx.listener(
                move |this, _: &ClickEvent, w, cx| {
                    this.close_overlay(w, cx);
                    this.choose_account(cli.clone(), cx);
                },
            )));
        }
        p = p.child(sep()).child(heading("Machine"));
        for (i, (key, label, hint)) in self.machine_entries().into_iter().enumerate() {
            let on = key == self.target;
            p = p.child(item(SharedString::from(format!("mach-{i}")), label, Some(hint), on, false).on_click(cx.listener(
                move |this, _: &ClickEvent, w, cx| {
                    this.close_overlay(w, cx);
                    if this.fixture_rows.is_some() {
                        return toast::info(cx, "Not connected to a server", None);
                    }
                    this.set_target(key.clone(), cx);
                },
            )));
        }
        p = p.child(
            item("mach-add", "Add a machine", Some("Install kunai on another computer over SSH".into()), false, false).on_click(cx.listener(
                |this, _: &ClickEvent, w, cx| {
                    this.close_overlay(w, cx);
                    this.open_add_machine(w, cx);
                },
            )),
        );
        p.child(sep()).child(
            item("acct-settings", "Accounts and settings", Some("Add an account, providers, the machine".into()), false, false).on_click(
                cx.listener(|this, _: &ClickEvent, _, cx| this.show_screen(Screen::Settings, cx)),
            ),
        )
    }

    // --- the new-session screen's pickers ---

    pub(super) fn open_pick(&mut self, which: home::Pick, at: Point<Pixels>, cx: &mut Context<Self>) {
        if matches!(which, home::Pick::Branch | home::Pick::Worktree)
            && let Some(repo) = self.home.project.clone()
            && self.home.branches.as_ref().is_none_or(|(r, _)| *r != repo)
        {
            self.call(cx, { let r = repo.clone(); move |c| c.branches(&r) }, move |this, res, cx| match res {
                Ok(b) => this.home.branches = Some((repo, b)),
                Err(e) => toast::error(cx, "Could not read the branches", Some(format!("{e:#}"))),
            });
        }
        self.set_overlay(Overlay::Pick { which, at }, cx);
    }
}
