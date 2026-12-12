// The Calm sidebar, open: 288px, wordmark, nav, the session list, and the
// foot (sidebarfoot.rs) pinned under a hairline.
// Closed it folds into the rail (rail.rs). Sizes are the mockup's CSS
// (calm-base.html) in pixels. What goes in which section is api::sidebar's to
// decide (the web's rules).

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
/// The open sidebar's width, its 1px rule included: the design's 328 read a
/// little big, so 288. Every row inside gives way at its title or machine
/// name, so nothing else is keyed on the number.
pub(super) const SIDEBAR_W: f32 = 288.;

/// A tile of the nav and the foot: 24 square, radius 7, its glyph at 16.5
/// (the plus and the brand mark at 18).
pub(super) fn nav_tile(glyph: &str, tint: (Rgba, Rgba), size: f32) -> AnyElement {
    div()
        .flex_none()
        .size(px(24.))
        .rounded(px(7.))
        .bg(tint.0)
        .flex()
        .items_center()
        .justify_center()
        .child(svg().path(icon(glyph)).size(px(size)).text_color(tint.1))
        .into_any_element()
}

/// A row of the nav (and of the foot): 35 high, the tile, the label at 14
/// medium (semibold while it is where you are), and a shortcut or the red
/// count on the right.
pub(super) fn bar(id: &'static str, tile: AnyElement, label: impl Into<SharedString>, hint: Option<String>, count: Option<String>, active: bool) -> gpui::Stateful<gpui::Div> {
    let a = theme::astra();
    div()
        .id(id)
        .flex_none()
        .h(px(35.))
        .pl(px(7.))
        .pr(px(10.))
        .rounded(px(7.))
        .flex()
        .items_center()
        .gap(px(11.))
        .text_size(px(14.))
        .line_height(px(18.))
        .text_color(a.ink)
        .cursor_pointer()
        .when(active, move |d| d.bg(a.nav).font_weight(FontWeight::SEMIBOLD))
        .when(!active, move |d| d.font_weight(FontWeight::MEDIUM).hover(move |s| s.bg(a.hover)))
        .child(tile)
        .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(label.into()))
        .children(hint.map(|h| div().ml_auto().flex_none().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(a.muted).child(h)))
        .children(count.map(|c| count_badge(c).ml_auto()))
}

impl Shell {
    pub(super) fn toggle_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let a = theme::astra();
        no_drag(div().id("toggle-sidebar"))
            .size(px(30.))
            .flex_none()
            .rounded(px(7.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |s| s.bg(a.hover))
            .on_click(cx.listener(|_, _: &ClickEvent, window, cx| window.dispatch_action(Box::new(ToggleSidebar), cx)))
            .child(svg().path(icon("a-panel")).size(px(19.)).text_color(a.soft))
            .tooltip({
                let label = if self.collapsed { "Expand sidebar" } else { "Collapse sidebar" };
                move |_, cx| crate::ui::tip::tip(label, None, cx)
            })
    }

    pub(super) fn render_open_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let a = theme::astra();
        let sb = self.sidebar_model();
        let needs = self.needs_you().len();
        let selected = self.selected.clone();
        let screen = self.screen;

        // The title strip is the window's title bar on this side: it drags
        // the window, and on a Mac the window buttons sit at its start.
        let header = self
            .drag_area(div().id("sidebar-header"), cx)
            .h(px(52.))
            .flex_none()
            .pl(px(16. + if lights_inset(window) > 0. { lights_inset(window) - 4. } else { 0. }))
            .pr(px(12.))
            .flex()
            .items_center()
            .child(div().pt(px(4.)).font_family(theme::SERIF).font_weight(FontWeight::MEDIUM).text_size(px(23.)).line_height(px(24.)).text_color(a.ink).child("kunai"))
            .child(div().flex_1())
            .child(self.toggle_button(cx));

        let nav = div()
            .flex()
            .flex_none()
            .flex_col()
            .px(px(10.))
            .child(
                bar("nav-new", nav_tile("a-plus-b", (a.clay, theme::calm().on_accent), 18.), "New session", Some(shortcut("N")), None, screen == Screen::Home)
                    .on_click(cx.listener(|_, _: &ClickEvent, window, cx| window.dispatch_action(Box::new(NewSession), cx))),
            )
            .child(
                bar("nav-search", nav_tile("a-search-b", a.azure, 16.5), "Search", Some(shortcut("K")), None, false)
                    .on_click(cx.listener(|_, _: &ClickEvent, window, cx| window.dispatch_action(Box::new(Search), cx))),
            )
            .child(
                bar("nav-needs", nav_tile("a-bell-b", a.peach, 16.5), "Needs you", None, (needs > 0).then(|| needs.to_string()), false)
                    .on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                        let y = f32::from(ev.position().y);
                        this.open_needs(point(px(SIDEBAR_W + 6.), px(y - 5.)), cx)
                    })),
            )
            .child(
                bar("nav-reviews", nav_tile("a-eye-b", a.violet, 16.5), "Reviews", None, None, screen == Screen::Reviews)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.show_screen(Screen::Reviews, cx))),
            );

        // Only the pins and the tree scroll; the overlay scrollbar takes no
        // gutter.
        let mut list = div().id("session-list").flex().flex_col().flex_1().min_h_0().px(px(10.)).pb(px(8.)).overflow_y_scroll();
        // Pinned, then each machine with its folders and sessions (sessions.rs).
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
                    .mt(px(12.))
                    .h(px(28.))
                    .px(px(10.))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.5))
                    .text_color(a.muted)
                    .cursor_pointer()
                    .hover(move |s| s.bg(a.hover).text_color(a.soft))
                    .child(ico(if open { "a-down-c" } else { "a-right-c" }, 14., a.muted))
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
        if self.live.is_empty() && self.history.is_empty() && self.fixture_rows.is_none() && self.offline.is_none() {
            list = list.child(
                div()
                    .px(px(10.))
                    .pt(px(18.))
                    .child(div().text_size(px(13.5)).text_color(a.ink).child("No sessions yet"))
                    .child(div().text_size(px(12.5)).text_color(a.muted).child("Start one in any project directory on your machine.")),
            );
        }
        // The history button stays in reach under the list: every group open
        // with nothing held back, or back to how it was.
        let all = self.view_all;
        let view_all = div()
            .id("view-all")
            .flex_none()
            .mt(px(2.))
            .mx(px(10.))
            .mb(px(5.))
            .h(px(31.))
            .pl(px(11.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .gap(px(13.))
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(a.soft)
            .cursor_pointer()
            .hover(move |s| s.bg(a.hover))
            .child(svg().path(icon("a-history")).size(px(17.)).text_color(a.soft))
            .child(if all { "Show fewer" } else { "View all sessions" })
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_view_all(cx)));

        div()
            .w(px(SIDEBAR_W - 1.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(a.side)
            .font_family(theme::SANS)
            .child(header)
            .child(nav)
            // The rule over the pins runs the sidebar's full width, as the
            // foot's does, so the two separators read as the same device. It
            // used to be the pins' own border inside the list's 10 of inset.
            .child(div().flex_none().mt(px(9.)).border_t_1().border_color(a.rule))
            .child(list)
            .child(view_all)
            .children(self.update_pill(cx))
            // Usage and Settings side by side, and the account (sidebarfoot.rs).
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

pub(super) fn shortcut(key: &str) -> String {
    if cfg!(target_os = "macos") { format!("\u{2318}{key}") } else { format!("Ctrl+{key}") }
}


/// The red count on Needs you, in the open nav and on the rail: at least
/// 19 by 18, 5 across, radius 7, Inter 11.5 semibold.
pub(super) fn count_badge(c: String) -> gpui::Div {
    let a = theme::astra();
    div()
        .flex_none()
        .h(px(18.))
        .min_w(px(19.))
        .px(px(5.))
        .rounded(px(7.))
        .bg(a.badge)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::calm().on_accent)
        .child(c)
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
