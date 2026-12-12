// The Usage screen's toolbar: its name, the Report / X-ray switch, the
// machine and period pickers, and the re-read button. The shell draws it in
// its own top bar (so the screen has one 64px band of chrome, with the theme
// button at its end); the standalone screens example lets the view draw it.

use super::report::PERIODS;
use super::{Scope, Tab, UsageView, clock_of};
use crate::assets::icon;
use crate::theme;
use gpui::{AnyElement, ClickEvent, Context, FontWeight, IntoElement, MouseButton, Rgba, SharedString, deferred, div, prelude::*, px, svg};

/// Which picker's menu is open.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Pick {
    Machine,
    Period,
}

fn glyph(name: &str, size: f32, color: Rgba) -> gpui::Svg {
    svg().path(icon(name)).size(px(size)).flex_none().text_color(color)
}

/// A control in the title bar: a press on it must not start a window drag.
fn control(id: impl Into<gpui::ElementId>) -> gpui::Stateful<gpui::Div> {
    div().id(id).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

fn divider(line: Rgba) -> gpui::Div {
    div().mx(px(5.)).w(px(1.)).h(px(20.)).flex_none().bg(line)
}

impl UsageView {
    /// The shell hosts the toolbar in its top bar.
    pub fn set_hosted(&mut self) {
        self.hosted = true;
    }

    /// The toolbar's contents, laid out in a row; the shell adds the theme
    /// button after them.
    pub fn toolbar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let a = theme::astra();
        let xray = crate::ui::usage::xray::ink_for_toolbar();
        let tab = self.tab;
        let segment = {
            let mut seg = div().flex().items_center().gap(px(1.)).p(px(3.)).rounded(px(10.)).bg(a.control);
            for (i, (label, glyph_name, which)) in [("Report", "x-report", Tab::Report), ("X-ray", "x-xray", Tab::Xray)].into_iter().enumerate() {
                let on = tab == which;
                let hover = a.hover;
                seg = seg.child(
                    control(SharedString::from(format!("usage-tab-{i}")))
                        .h(px(28.))
                        .px(px(13.))
                        .rounded(px(7.))
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if on { a.ink } else { a.soft })
                        .cursor_pointer()
                        .when(on, |d| d.bg(xray.0).shadow(xray.1.clone()))
                        .when(!on, move |d| d.hover(move |s| s.bg(hover)))
                        .child(glyph(glyph_name, 16., if on { a.ink } else { a.soft }))
                        .child(label)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_tab(which, cx))),
                );
            }
            seg
        };

        let machine = match self.scope() {
            Scope::All => "All machines".to_string(),
            Scope::One(id) => self
                .machines
                .iter()
                .find(|m| m.id == id)
                .map(|m| if m.is_self { "This machine".to_string() } else { m.label.clone() })
                .unwrap_or_else(|| "This machine".into()),
        };
        let here = machine == "This machine";
        let machine_icon = div().relative().child(glyph(if here { "a-laptop" } else { "a-server" }, 16., a.soft)).when(here, |d| {
            d.child(
                div()
                    .absolute()
                    .right(px(-1.))
                    .bottom(px(0.))
                    .size(px(8.5))
                    .rounded_full()
                    .bg(a.page)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().size(px(6.)).rounded_full().bg(a.online)),
            )
        });
        let period = format!("Last {} days", self.period);
        let (loading, read_at) = match self.tab {
            Tab::Report => (self.loading, self.read_at),
            Tab::Xray => {
                let x = self.xray.read(cx);
                (x.loading(), x.read_at())
            }
        };
        // Re-reading is an act, not a timer, and the time it names is
        // absolute: a relative one would have to tick to stay true. X-ray
        // names its scan time on its own tab rule, so its button is the
        // glyph alone.
        let read = if loading {
            "Reading\u{2026}".to_string()
        } else if read_at > 0 {
            format!("Read {}", clock_of(read_at))
        } else {
            "Read again".into()
        };
        let hover = a.hover;
        let reload = control("usage-reload")
            .h(px(32.))
            .px(px(9.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .gap(px(7.))
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(a.soft)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(glyph("arrows-clockwise", 16., a.soft))
            .when(self.tab == Tab::Report || loading, |d| d.child(read.clone()))
            .when(self.tab == Tab::Xray && !loading, |d| d.tooltip(move |_, cx| crate::ui::tip::tip("Read again", Some(read.clone().into()), cx)))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                let busy = match this.tab {
                    Tab::Report => this.loading,
                    Tab::Xray => this.xray.read(cx).loading(),
                };
                if !busy {
                    this.load(true, cx);
                }
            }));

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(div().flex_none().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(a.ink).child("Usage"))
            .child(divider(a.line))
            .child(segment)
            .child(div().flex_1())
            .child(self.picker(Pick::Machine, machine_icon.into_any_element(), machine, cx))
            .child(self.picker(Pick::Period, glyph("x-calendar", 16., a.soft).into_any_element(), period, cx))
            .child(reload)
            .child(divider(a.line))
            .into_any_element()
    }

    fn picker(&self, which: Pick, lead: AnyElement, label: String, cx: &mut Context<Self>) -> impl IntoElement {
        let a = theme::astra();
        let open = self.pick == Some(which);
        let hover = a.hover;
        let mut b = control(match which {
            Pick::Machine => "usage-machine",
            Pick::Period => "usage-period",
        })
        .relative()
        .h(px(32.))
        .px(px(9.))
        .rounded(px(7.))
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(13.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(a.soft)
        .cursor_pointer()
        .when(open, |d| d.bg(hover))
        .hover(move |s| s.bg(hover))
        .child(lead)
        .child(label)
        .child(glyph("x-down", 14., a.muted))
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            this.pick = if this.pick == Some(which) { None } else { Some(which) };
            cx.notify();
        }));
        if open {
            b = b.child(self.menu(which, cx));
        }
        b
    }

    fn menu(&self, which: Pick, cx: &mut Context<Self>) -> impl IntoElement {
        let a = theme::astra();
        let mut list = div()
            .absolute()
            .top(px(36.))
            .right(px(0.))
            .min_w(px(180.))
            .p(px(5.))
            .rounded(px(12.))
            .bg(a.surface)
            .border_1()
            .border_color(a.line)
            .shadow(theme::astra_float())
            .flex()
            .flex_col()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.pick = None;
                cx.notify();
            }));
        let item = |id: String, label: String, on: bool| {
            let hover = a.hover;
            control(SharedString::from(id))
                .px(px(10.))
                .py(px(7.))
                .rounded(px(7.))
                .flex()
                .items_center()
                .gap(px(10.))
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(a.ink)
                .whitespace_nowrap()
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(div().flex_1().child(label))
                .when(on, |d| d.child(glyph("a-check", 15., a.soft)))
        };
        match which {
            Pick::Period => {
                for d in PERIODS {
                    list = list.child(item(format!("period-{d}"), format!("Last {d} days"), self.period == d).on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            this.period = d;
                            this.hover = None;
                            this.pick = None;
                            // The report slices what it holds; X-ray asks again.
                            if this.tab == Tab::Xray {
                                this.load_xray(false, cx);
                            }
                            cx.notify();
                        },
                    )));
                }
            }
            Pick::Machine => {
                let scope = self.scope();
                let mut items: Vec<(Scope, String)> = Vec::new();
                if self.machines.len() > 1 {
                    items.push((Scope::All, "All machines".into()));
                }
                for m in &self.machines {
                    let label = if m.is_self { format!("{} \u{b7} this machine", m.label) } else { m.label.clone() };
                    items.push((Scope::One(m.id.clone()), label));
                }
                if items.is_empty() {
                    items.push((scope.clone(), "This machine".into()));
                }
                for (i, (s, label)) in items.into_iter().enumerate() {
                    let on = s == scope;
                    list = list
                        .child(item(format!("machine-{i}"), label, on).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_scope(s.clone(), cx))));
                }
            }
        }
        deferred(list).priority(1)
    }
}
