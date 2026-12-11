// The Calm sidebar, open: 268px, wordmark, nav, the session list, and the
// foot (sidebarfoot.rs) pinned under a hairline.
// Closed it folds into the rail (rail.rs). Sizes are the mockup's CSS
// (calm-base.html) in pixels. What goes in which section is api::sidebar's to
// decide (the web's rules).

use super::tint::{Tint, square};
use super::{Screen, Shell, lights_inset, no_drag, now_ms};
use crate::api::chat::clock;
use crate::app::{NewSession, Search, ToggleSidebar};
use crate::assets::icon;
use crate::model::{SessionState, SessionSummary};
use crate::theme::{self, Theme};
use gpui::{
    AnyElement, ClickEvent, Context, FontWeight, Hsla, IntoElement, MouseButton, MouseDownEvent, Rgba, SharedString, Window,
    div, point, prelude::*, px, svg,
};

pub(super) fn ico(name: &str, size: f32, color: impl Into<Hsla>) -> impl IntoElement {
    svg().path(icon(name)).size(px(size)).flex_none().text_color(color)
}

// On the sidebar's warm ground (shell/mod.rs SIDE_BG), a hovered row lifts a
// step lighter and the selected one lighter still, so neither sinks into it.
pub(super) fn hover() -> Rgba {
    theme::calm().hov
}
pub(super) fn selected() -> Rgba {
    theme::calm().sel
}
/// The open sidebar's width.
pub(super) const SIDEBAR_W: f32 = 268.;
/// The active nav row: a soft fill a step darker than the sidebar's ground,
/// across the whole row.

impl Shell {
    pub(super) fn toggle_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        no_drag(div().id("toggle-sidebar"))
            .size(px(32.))
            .rounded(px(8.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(hover()))
            .on_click(cx.listener(|_, _: &ClickEvent, window, cx| window.dispatch_action(Box::new(ToggleSidebar), cx)))
            .child(ico("sidebar-simple", 18., t.text2))
    }

    pub(super) fn render_open_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let sb = self.sidebar_model();
        let needs = self.needs_you().len();
        let selected = self.selected.clone();
        let screen = self.screen;

        // The header is the window's title bar on this side: it drags the
        // window, and on a Mac the window buttons sit at its start.
        let header = self
            .drag_area(div().id("sidebar-header"), cx)
            .h(px(40.))
            .pl(px(8. + lights_inset(window)))
            .pr(px(2.))
            .flex()
            .items_center()
            .justify_between()
            .child(div().font_family(theme::SERIF).font_weight(FontWeight::MEDIUM).text_size(px(21.)).child("kunai"))
            .child(self.toggle_button(cx));

        // Each item's icon sits in a tinted square of its own (tint.rs).
        let new_icon = square("plus", Tint::Clay);
        let nav = div()
            .flex()
            .flex_col()
            .gap(px(1.))
            .mt(px(10.))
            .mb(px(6.))
            .child(
                nav_item("nav-new", new_icon, "New session", Some(shortcut("N")), None, screen == Screen::Home)
                    .on_click(cx.listener(|_, _: &ClickEvent, window, cx| window.dispatch_action(Box::new(NewSession), cx))),
            )
            .child(
                nav_item("nav-search", square("magnifying-glass", Tint::Blue), "Search", Some(shortcut("K")), None, false)
                    .on_click(cx.listener(|_, _: &ClickEvent, window, cx| window.dispatch_action(Box::new(Search), cx))),
            )
            .child(
                nav_item("nav-needs", square("bell", Tint::Peach), "Needs you", None, (needs > 0).then(|| needs.to_string()), false)
                    .on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                        let y = f32::from(ev.position().y);
                        this.open_needs(point(px(262.), px(y - 10.)), cx)
                    })),
            )
            .child(
                nav_item("nav-reviews", square("eye", Tint::Purple), "Reviews", None, None, screen == Screen::Reviews)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.show_screen(Screen::Reviews, cx))),
            );

        let mut list = div().id("session-list").flex().flex_col().flex_1().min_h_0().overflow_y_scroll();
        // Pinned, then each machine's working sessions and folders (sessions.rs).
        list = self.render_sessions(list, &sb, cx);
        self.row_motion.borrow_mut().prime();
        // The snoozed shelf: collapsed by default, because its whole job is to
        // be out of the way; the count says whether anything is parked.
        if !sb.snoozed.is_empty() {
            let open = self.snooze_open;
            list = list.child(
                div()
                    .id("snoozed-head")
                    .flex_none()
                    .mt(px(14.))
                    .mb(px(4.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.5))
                    .text_color(t.text3)
                    .cursor_pointer()
                    .hover(|s| s.text_color(theme::calm().text2))
                    .child(ico(if open { "caret-down" } else { "caret-right" }, 11., t.text3))
                    .child("Snoozed")
                    .child(div().font_family(theme::MONO).text_size(px(11.5)).child(sb.snoozed.len().to_string()))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.snooze_open = !this.snooze_open;
                        cx.notify();
                    })),
            );
            if open {
                for row in sb.snoozed {
                    let on = selected.as_deref() == Some(&*row.id);
                    list = list.child(self.session_row(row, on, cx));
                }
            }
        }
        // No "View all sessions": no folder is hidden any more, each opens its
        // older sessions in place, and everything older is in Search.
        if self.live.is_empty() && self.history.is_empty() && self.fixture_rows.is_none() && self.offline.is_none() {
            list = list.child(
                div()
                    .px(px(10.))
                    .pt(px(18.))
                    .child(div().text_size(px(13.5)).child("No sessions yet"))
                    .child(div().text_size(px(12.5)).text_color(t.text3).child("Start one in any project directory on your machine.")),
            );
        }

        div()
            .w(px(SIDEBAR_W))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            // 7 + half the 40px header = 27, the top bar's centre line, so the
            // wordmark, the window buttons and the session title share one line.
            .pt(px(7.))
            .px(px(10.))
            .pb(px(12.))
            .child(header)
            .child(nav)
            .child(list)
            .children(self.update_pill(cx))
            // Usage, Settings and the account, under a hairline (sidebarfoot.rs).
            .child(self.sidebar_foot(cx))
            .into_any_element()
    }

    pub(super) fn session_row(&self, row: SessionSummary, on: bool, cx: &mut Context<Self>) -> AnyElement {
        self.session_row_in(row, on, None, cx)
    }

    /// A row, `opened` being when its folder was just opened (its rows come
    /// in from the heading), if it was.
    pub(super) fn session_row_in(
        &self,
        row: SessionSummary,
        on: bool,
        opened: Option<std::time::Instant>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme::calm();
        let now = std::time::Instant::now();
        let change = self.row_motion.borrow_mut().observe(&row.id, row.state, now);
        // The tick shows for a moment, then the dot comes back: one redraw
        // when it is due, asked for when it starts.
        if change.finished == Some(now) {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(crate::ui::motion::NOTICE).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        let status = row_status(&row, &t);
        let id = SharedString::from(format!("row-{}", row.id));
        let title = row.title.clone();
        let rid = row.id.to_string();
        let ended = row.state == SessionState::Ended;
        // No machine tag: the sections already say which machine, and a tag
        // beside a status on a narrow row is what made the list feel crowded.
        // Whose model the session runs on, said only where it differs: a row
        // on another PROVIDER (Codex, Grok, GLM) carries that provider's mark.
        // Another Claude account is still Claude, and the same logo down every
        // row of a machine with several accounts said nothing at all.
        // Read against the row's own machine, which names its own accounts.
        let host = self.machine_of(&rid);
        let default = self.stats_on(&host).clis.first().cloned().unwrap_or_else(|| "Claude".into());
        let brand = self.brand_on(&host, if row.account.is_empty() { &default } else { &row.account });
        let mark = (brand != self.brand_on(&host, &default)).then(|| crate::ui::brand::mark(brand, 14.));
        // The status square sits in a 26px slot, the width of the nav's icon
        // squares, so every title starts where the nav's labels do.
        let square =
            div().flex_none().w(px(26.)).flex().justify_center().child(super::rowmotion::status(&row.id, row.state, change, now));
        let rid_anim = row.id.to_string();
        let el = div()
            .id(id)
            .flex_none()
            .h(px(34.))
            .px(px(8.))
            .rounded(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(square)
            .text_size(px(13.5))
            .cursor_pointer()
            .when(on, |d| d.bg(selected()).border_1().border_color(theme::calm().sel_line).when(!theme::is_dark(), |d| d.shadow_xs()))
            .when(!on, |d| d.hover(|s| s.bg(hover())))
            .children(mark)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    // Past sessions read a step quieter than live ones, so what
                    // is happening now stands out without a label saying so.
                    .text_color(if ended { t.text2 } else { t.text })
                    .child(title),
            )
            .children(status)
            // Right-click offers the same actions as the web's row menu.
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_menu(&rid, ev.position, window, cx);
                }),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_row(&row, cx)));
        super::rowmotion::arrive(&rid_anim, el, change, opened)
    }

    /// How much of `account`'s 5-hour window is gone, in percent, if known.
    /// On the machine the account menus are about; the polled `usage` is the
    /// target's, so it only stands in when that is the same machine.
    pub(super) fn session_quota(&self, account: &str) -> Option<f64> {
        let machine = self.menu_machine();
        let polled = self.usage.as_ref().filter(|u| machine == self.target && (u.cli.is_empty() || u.cli == account));
        let quota = self.quota_on(&machine, account).or(polled);
        quota.and_then(|u| u.session.as_ref()).map(|w| w.percent)
    }
}

/// The quota bar's empty track, under the open card and the rail's mark.
pub(super) fn quota_track() -> Rgba {
    theme::calm().track
}

/// The quota bar's fill for a fraction used: clay, warming to amber and then
/// the ask colour as the window runs out.
pub(super) fn quota_color(f: f32) -> Rgba {
    let t = theme::calm();
    if f >= 0.9 { t.ask } else if f >= 0.75 { theme::pick(0xc98a4a, 0xd9974f) } else { t.accent }
}

pub(super) fn shortcut(key: &str) -> String {
    if cfg!(target_os = "macos") { format!("\u{2318}{key}") } else { format!("Ctrl+{key}") }
}

pub(super) fn nav_item(
    id: &'static str,
    icon: AnyElement,
    label: &'static str,
    hint: Option<String>,
    count: Option<String>,
    active: bool,
) -> gpui::Stateful<gpui::Div> {
    let t = theme::calm();
    div()
        .id(id)
        .h(px(36.))
        .px(px(8.))
        .rounded(px(10.))
        .flex()
        .items_center()
        .gap(px(10.))
        .text_size(px(14.))
        .cursor_pointer()
        .when(active, |d| d.bg(theme::calm().nav_on).font_weight(FontWeight::MEDIUM))
        .when(!active, |d| d.hover(|s| s.bg(hover())))
        .child(icon)
        .child(label)
        .children(hint.map(|h| div().ml_auto().text_size(px(12.)).text_color(t.text3).child(h)))
        .children(count.map(|c| count_badge(c).ml_auto()))
}

/// The red count on Needs you, in the open nav and on the rail.
pub(super) fn count_badge(c: String) -> gpui::Div {
    div()
        .h(px(18.))
        .min_w(px(18.))
        .px(px(6.))
        .rounded(px(9.))
        // A count is the one loud thing in the nav, in the same warm red
        // as its square.
        .bg(theme::calm().badge)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::calm().on_accent)
        .child(c)
}

/// A section of the list (Pinned): quiet words in sentence case, never
/// spaced capitals, so it reads like the tree's own folder names.
pub(super) fn group_label(label: SharedString, _named: bool) -> impl IntoElement {
    div()
        .flex_none()
        .pt(px(10.))
        .px(px(8.))
        .pb(px(4.))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme::calm().text3)
        .child(label)
}

/// A row's right side: a blue clock while running, amber "Needs you", or a
/// quiet note (agents still at work, a loop's count, how long ago).
pub(super) fn row_status(row: &SessionSummary, t: &Theme) -> Option<gpui::Div> {
    let (text, color, weight): (String, Rgba, FontWeight) = match row.state {
        SessionState::Running => {
            let text = match row.turn_started_ms {
                Some(start) => clock(now_ms() - start),
                None => row.note.clone().unwrap_or_else(|| "Working".into()),
            };
            (text, t.run, FontWeight::NORMAL)
        }
        SessionState::AwaitingPermission => (row.note.clone().unwrap_or_else(|| "Needs you".into()), if t.dark { t.text2 } else { t.ask }, FontWeight::MEDIUM),
        // Back from a snooze and not yet looked at: amber, because you asked
        // to be shown it again.
        _ if row.note.as_deref() == Some(crate::api::sidebar::WOKE) => (row.note.clone()?, t.ask, FontWeight::MEDIUM),
        _ => (row.note.clone()?, t.text3, FontWeight::NORMAL),
    };
    Some(div().flex_none().ml_auto().text_size(px(12.)).font_weight(weight).text_color(color).child(text))
}
