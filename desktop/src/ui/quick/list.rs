// The list: what is live, what ran recently, and what can be started, in
// sections, each row led by the same tinted square the sidebar uses, with one
// selection that glides between rows.

use super::*;
use crate::ui::shell::tint::{self, Tint, square};

/// A section's name over its rows.
fn section(label: &'static str, t: &Theme) -> AnyElement {
    div()
        .h(px(SECTION_H))
        .pl(px(ROW_X))
        .pt(px(8.))
        .flex()
        .items_center()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.text3)
        .child(label)
        .into_any_element()
}

fn action_square(a: QuickAction) -> AnyElement {
    match a {
        QuickAction::NewSession => square("plus", Tint::Clay),
        QuickAction::OpenApp => square("arrow-square-out", Tint::Grey),
        QuickAction::Reviews => square("eye", Tint::Purple),
        QuickAction::Usage => square("chart-bar", Tint::Green),
        QuickAction::Settings => square("gear-six", Tint::Grey),
    }
}

fn action_note(a: QuickAction) -> &'static str {
    match a {
        QuickAction::NewSession => "Start one in kunai",
        QuickAction::OpenApp => "Bring the main window forward",
        QuickAction::Reviews => "Pull requests and their findings",
        QuickAction::Usage => "What the work has cost",
        QuickAction::Settings => "Accounts, network, this app",
    }
}

impl QuickPanel {
    /// The list view: the search header over the sections.
    pub(super) fn render_list_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let overall = self.sessions.iter().map(|s| s.state).min_by_key(|s| rank(*s)).filter(|s| rank(*s) < 2);
        let needs = self.sessions.iter().filter(|s| s.state == SessionState::AwaitingPermission).count();
        let working = self.sessions.iter().filter(|s| s.state == SessionState::Running).count();
        let summary: Vec<(String, Rgba)> = [(needs, "needs you", t.ask), (working, "working", t.run)]
            .into_iter()
            .filter(|(n, _, _)| *n > 0)
            .map(|(n, what, c)| (format!("{n} {what}"), c))
            .collect();
        let search = div()
            .flex_none()
            .h(px(HEADER_H))
            .pl(px(LIST_X + ROW_X))
            .pr(px(22.))
            .flex()
            .items_center()
            .gap(px(SQUARE_GAP))
            .child(div().w(px(SQUARE)).flex().justify_center().child(horizon(overall, t)))
            .child(control(div().flex_1().min_w_0().text_size(px(17.))).child(self.query.clone()))
            .children(summary.into_iter().map(|(label, color)| {
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.5))
                    .text_color(t.text3)
                    .child(div().size(px(6.)).rounded_full().bg(color))
                    .child(label)
            }));
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(search)
            .child(div().mx(px(LIST_X + ROW_X)).h(px(1.)).bg(t.line))
            .child(self.render_rows(t, cx))
            .into_any_element()
    }

    fn render_rows(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let items = self.items();
        if items.is_empty() {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.5))
                .text_color(t.text3)
                .child("Nothing matches.")
                .into_any_element();
        }
        let sel = self.sel.min(items.len() - 1);
        let now = clock::now();

        // Lay the rows out first: where each one sits, so the selection can
        // glide to it, and which child it is, so the keyboard can scroll to it.
        let mut children: Vec<AnyElement> = Vec::new();
        let mut row_top: Vec<f32> = Vec::new();
        let mut row_child: Vec<usize> = Vec::new();
        let mut y = LIST_PAD;
        let mut last: Option<&'static str> = None;
        for (i, item) in items.iter().enumerate() {
            let name = match item {
                Item::Session(_) => "Sessions",
                Item::Recent(_) => "Recent",
                Item::Action(_) => "Actions",
            };
            if last != Some(name) {
                children.push(section(name, t));
                y += SECTION_H;
                last = Some(name);
            }
            row_top.push(y);
            // The selection is child 0, so the rows count from 1.
            row_child.push(children.len() + 1);
            children.push(self.render_row(i, item, i == sel, now, t, cx));
            y += ROW_H;
        }
        self.row_child = row_child;

        let highlight = div()
            .absolute()
            .left(px(0.))
            .right(px(0.))
            .h(px(ROW_H))
            .rounded(px(10.))
            .bg(t.sunk)
            .with_spring(
                "quick-sel",
                gpui::SpringAnimation::new(motion::spring::TOGGLE).to(row_top[sel]),
                |d, y| d.top(px(y)),
            );
        div()
            .id("quick-list")
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(LIST_X))
            .child(div().relative().pt(px(LIST_PAD)).pb(px(6.)).child(highlight).children(children))
            .into_any_element()
    }

    fn render_row(&self, i: usize, item: &Item, selected: bool, now: i64, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (lead, title, note, right): (AnyElement, String, Option<String>, Option<(String, Rgba, bool)>) = match item {
            Item::Session(s) => {
                let right = match s.state {
                    SessionState::AwaitingPermission => Some(("Needs you".to_string(), t.ask, false)),
                    SessionState::Running => {
                        Some((clock::label(s.started_ms, now).unwrap_or_else(|| "Working".into()), t.run, true))
                    }
                    _ => Some(("Idle".to_string(), t.text3, false)),
                };
                let lead = div()
                    .size(px(SQUARE))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(tint::status(&format!("q-{}", s.id), s.state))
                    .into_any_element();
                (lead, s.title.clone(), s.activity.clone().or(s.project.clone()), right)
            }
            Item::Recent(r) => {
                let lead = square("clock-counter-clockwise", Tint::Grey);
                (lead, r.title.clone(), r.project.clone(), Some(("Resume".to_string(), t.text3, false)))
            }
            Item::Action(a) => (action_square(*a), action_label(*a).to_string(), Some(action_note(*a).to_string()), None),
        };
        let row = div()
            .id(ElementId::NamedInteger("quick-row".into(), i as u64))
            .relative()
            .h(px(ROW_H))
            .px(px(ROW_X))
            .flex()
            .items_center()
            .gap(px(SQUARE_GAP))
            .cursor_pointer()
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.sel != i {
                    this.sel = i;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.sel = i;
                this.activate(false, window, cx);
            }))
            .child(lead)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_baseline()
                    .gap(px(10.))
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_none()
                            .max_w(px(300.))
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(SharedString::from(title)),
                    )
                    .when_some(note, |d, n| {
                        d.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(13.))
                                .text_color(if selected { t.text2 } else { t.text3 })
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(n),
                        )
                    }),
            )
            .when_some(right, |d, (label, color, mono)| {
                d.child(
                    div()
                        .flex_none()
                        .text_size(px(12.5))
                        .text_color(color)
                        .when(mono, |d| d.font_family(theme::MONO).text_size(px(12.)))
                        .child(label),
                )
            });
        control(row).into_any_element()
    }
}
