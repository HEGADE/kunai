// The frame Settings is drawn in. Three parts:
//
// - The header: "Settings", and under it the TABS that say what is being
//   configured: This app, then each machine (a status dot, its name, "this
//   machine" for the one the app talks to), and at the far end a quiet Manage
//   machines that opens the fleet. The header stays put; only the page under
//   it scrolls, so the tabs are always one click away.
// - The page: one centred column read like a document. Each section is a
//   serif heading, a sentence saying what it is, and its rows, with a hairline
//   and whitespace between sections. The sections are the scroll container's
//   direct children, which is what lets the scroll position say which one is
//   being read.
// - The contents: on a window wide enough to have room beside the column, the
//   section names float to its right, the one being read marked, a click
//   bringing one to the top. On a narrow window there is no room and no list.

use super::widgets::{self, Dot, dot, ico};
use super::{Page, Section, SettingsView};
use crate::theme;
use gpui::{AnyElement, Context, FontWeight, IntoElement, Render, SharedString, Window, div, prelude::*, px};
use std::time::Instant;

/// The text column, and the space either side of it inside its block.
const COL: f32 = 720.;
const PAD: f32 = 32.;
/// The contents list's width, and the room it needs beside the column.
const TOC_W: f32 = 150.;
const TOC_ROOM: f32 = TOC_W + 16.;
/// Where on the page a section counts as the one being read.
const READING_LINE: f32 = 140.;

impl SettingsView {
    fn render_header(&self, toc_room: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let mut tabs = div().flex().flex_wrap().items_end().gap_x(px(22.)).border_b_1().border_color(t.line);
        tabs = tabs.child(self.tab(
            "tab-app",
            self.page == Page::App,
            div().flex().items_center().gap(px(7.)).child(ico("desktop", 15., t.text3)).child("This app").into_any_element(),
            cx.listener(|this, _, _, cx| this.go(Page::App, cx)),
        ));
        let sel = self.sel_id();
        for (i, m) in self.machines.iter().enumerate() {
            let on = self.page == Page::Machine && m.info.id == sel;
            let id = m.info.id.clone();
            let label = div()
                .flex()
                .items_center()
                .gap(px(7.))
                .child(dot(if m.online { Dot::On } else { Dot::Off }))
                .child(div().max_w(px(220.)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(m.info.label.clone()))
                .when(m.info.is_self, |d| d.child(div().text_size(px(12.)).text_color(t.text3).child("this machine")));
            tabs = tabs.child(self.tab(
                SharedString::from(format!("tab-machine-{i}")),
                on,
                label.into_any_element(),
                cx.listener(move |this, _, _, cx| this.pick_machine(id.clone(), cx)),
            ));
        }
        if self.machines.is_empty() && !self.machines_loaded {
            tabs = tabs.child(div().h(px(40.)).flex().items_center().text_size(px(13.5)).text_color(t.text3).child("Reading the fleet\u{2026}"));
        }
        // Managing the fleet is a different kind of thing from configuring one
        // machine, so it sits apart at the end and speaks quietly.
        let fleet_on = self.page == Page::Fleet;
        tabs = tabs.child(
            div().flex_1().flex().justify_end().child(
                self.tab(
                    "tab-fleet",
                    fleet_on,
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(13.))
                        .when(!fleet_on, |d| d.text_color(t.text3))
                        .child(ico("hard-drives", 14., t.text3))
                        .child("Manage machines")
                        .into_any_element(),
                    cx.listener(|this, _, _, cx| this.go(Page::Fleet, cx)),
                ),
            ),
        );
        div()
            .flex_none()
            .w_full()
            .flex()
            .justify_center()
            .when(toc_room, |d| d.pr(px(TOC_ROOM)))
            .child(
                div()
                    .w_full()
                    .max_w(px(COL + 2. * PAD))
                    .px(px(PAD))
                    .pt(px(30.))
                    .child(div().font_family(theme::SERIF).text_size(px(30.)).text_color(t.text).mb(px(14.)).child("Settings"))
                    .child(tabs),
            )
    }

    /// One tab: its label, underlined in ink while it is the page shown.
    fn tab(
        &self,
        id: impl Into<gpui::ElementId>,
        on: bool,
        label: AnyElement,
        click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    ) -> impl IntoElement {
        let t = theme::calm();
        div()
            .id(id.into())
            .h(px(40.))
            .mb(px(-1.))
            .flex()
            .items_center()
            .border_b_2()
            .border_color(if on { t.text } else { gpui::transparent_black().into() })
            .cursor_pointer()
            .text_size(px(13.5))
            .font_weight(if on { FontWeight::MEDIUM } else { FontWeight::NORMAL })
            .text_color(if on { t.text } else { t.text2 })
            .hover(|s| s.text_color(theme::calm().text))
            .child(label)
            .on_click(click)
    }

    /// A section: its heading, what it is, then its rows. A hairline closes
    /// every block but the last, so a section brought to the top of the page
    /// starts with its own heading rather than with the rule above it.
    fn block(s: Section, first: bool, last: bool, body: AnyElement) -> AnyElement {
        let t = theme::calm();
        div()
            .w_full()
            .max_w(px(COL + 2. * PAD))
            .px(px(PAD))
            .when(!first, |d| d.pt(px(40.)))
            .child(
                div()
                    .when(!last, |d| d.pb(px(44.)).border_b_1().border_color(t.line))
                    .child(div().font_family(theme::SERIF).text_size(px(22.)).line_height(px(28.)).text_color(t.text).child(s.title()))
                    .child(div().mt(px(4.)).text_size(px(13.5)).line_height(px(20.)).text_color(t.text2).max_w(px(560.)).child(s.blurb()))
                    .child(div().mt(px(14.)).child(body)),
            )
            .into_any_element()
    }

    /// A page with no sections, only something to say.
    fn quiet(msg: impl Into<SharedString>) -> AnyElement {
        div().w_full().max_w(px(COL + 2. * PAD)).px(px(PAD)).child(widgets::empty(msg, None)).into_any_element()
    }

    /// The blocks of the page on screen, and the sections they are (empty
    /// when the page is not sectioned).
    fn render_blocks(&mut self, window: &mut Window, cx: &mut Context<Self>) -> (Vec<AnyElement>, Vec<Section>) {
        match self.page {
            Page::App => (vec![Self::block(Section::App, true, true, self.render_app(window, cx))], Vec::new()),
            Page::Fleet => (vec![Self::block(Section::Machines, true, true, self.render_machines(cx))], Vec::new()),
            Page::Machine => {
                let Some(m) = self.sel() else {
                    let msg = if self.machines_loaded { "No machines yet." } else { "Reading the machine\u{2026}" };
                    return (vec![Self::quiet(msg)], Vec::new());
                };
                if !m.online {
                    let msg = format!("{} is offline. Nothing here can be changed until it is back.", m.info.label);
                    return (vec![Self::quiet(msg)], Vec::new());
                }
                let mut blocks = Vec::new();
                for (i, s) in Section::MACHINE.into_iter().enumerate() {
                    let body = match s {
                        Section::Accounts => self.render_accounts(window, cx),
                        Section::Providers => self.render_providers(cx),
                        Section::Channels => self.render_channels(cx),
                        Section::Schedules => self.render_schedules(cx),
                        Section::Network => self.render_network(cx),
                        Section::Unattended => self.render_unattended(cx),
                        Section::Reviews => self.render_reviews(cx),
                        Section::Machines | Section::App => unreachable!(),
                    };
                    blocks.push(Self::block(s, i == 0, i + 1 == Section::MACHINE.len(), body));
                }
                (blocks, Section::MACHINE.to_vec())
            }
        }
    }

    /// The section being read: the last whose top has passed the reading
    /// line, or, at the very bottom where a short section can never reach
    /// the line, the one picked in the list (else the last).
    fn in_view(&self, n: usize) -> usize {
        let s = &self.scroll;
        let b = s.bounds();
        let off = s.offset();
        let line = b.top() - off.y + px(READING_LINE);
        let mut active = 0;
        for i in 0..n {
            if s.bounds_for_item(i).is_some_and(|c| c.top() <= line) {
                active = i;
            }
        }
        let max = s.max_offset().y;
        if max > px(0.) && -off.y >= max - px(2.) {
            let picked = self.toc_pick.and_then(|p| Section::MACHINE.iter().position(|m| *m == p));
            active = picked.filter(|p| *p >= active).unwrap_or(n.saturating_sub(1));
        }
        active
    }

    /// Whether the page is wide enough to give the contents list its own room
    /// beside the full column. Read from the last layout.
    fn has_toc_room(&self) -> bool {
        self.scroll.bounds().size.width >= px(COL + 2. * PAD + TOC_ROOM + 24.)
    }

    fn render_toc(&self, sections: &[Section], toc_room: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        if sections.len() < 2 || !toc_room {
            return None;
        }
        let t = theme::calm();
        let active = self.in_view(sections.len());
        let waiting: usize = self.chan.channels.iter().map(|c| c.waiting.len()).sum();
        let mut list = div().w(px(TOC_W)).mt(px(6.)).flex().flex_col();
        for (i, s) in sections.iter().copied().enumerate() {
            let on = i == active;
            list = list.child(
                div()
                    .id(SharedString::from(format!("toc-{}", s.title().to_lowercase())))
                    .pl(px(14.))
                    .py(px(5.))
                    .border_l_1()
                    .border_color(if on { t.text } else { t.line })
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .text_size(px(13.))
                    .text_color(if on { t.text } else { t.text3 })
                    .when(on, |d| d.font_weight(FontWeight::MEDIUM))
                    .hover(|d| d.text_color(theme::calm().text))
                    .child(s.title())
                    // Somebody waiting to be let in is the one thing on this
                    // page that blocks a person, so the list says so.
                    .when(s == Section::Channels && waiting > 0, |d| {
                        d.child(div().font_family(theme::MONO).text_size(px(11.)).text_color(t.ask).child(format!("{waiting} waiting")))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.scroll_to(s, cx))),
            );
        }
        // The overlay repeats the page's geometry: the column and the list's
        // room centred together, so the list sits just right of the column.
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .flex()
                .child(div().flex_1().flex_basis(px(0.)))
                .child(div().w(px(COL + 2. * PAD)).flex_shrink_0())
                .child(div().w(px(TOC_ROOM)).flex_shrink_0().pt(px(36.)).child(list))
                .child(div().flex_1().flex_basis(px(0.)))
                .into_any_element(),
        )
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drawn = Instant::now();
        let t = theme::calm();
        // Only a sectioned page has contents to list; when it does and the
        // window has room, the column moves left to make space for the list,
        // and the tabs move with it so their edges stay the column's.
        let sectioned = self.page == Page::Machine && self.sel().is_some_and(|m| m.online);
        let toc_room = sectioned && self.has_toc_room();
        let header = self.render_header(toc_room, cx).into_any_element();
        let (blocks, sections) = self.render_blocks(window, cx);
        let toc = self.render_toc(&sections, toc_room, cx);
        // The contents list needs the page's width, which is known only once
        // the page has been laid out: draw again once it is.
        if !sections.is_empty() && self.scroll.bounds().size.width <= px(0.) {
            window.request_animation_frame();
        }
        let page = div()
            .id("settings-page")
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(32.))
            .pb(px(120.))
            .when(toc_room, |d| d.pr(px(TOC_ROOM)))
            .on_scroll(cx.listener(|this, _, _, _| this.toc_pick = None))
            .children(blocks);
        div()
            .id("settings")
            .size_full()
            .flex()
            .flex_col()
            .bg(t.canvas)
            .text_color(t.text)
            .font_family(theme::SANS)
            .child(header)
            .child(div().relative().flex_1().min_h_0().child(page).children(toc))
    }
}
