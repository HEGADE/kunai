// The list: what is live, what ran recently, and what can be started, in
// sections on the glass. Each row leads with the same tinted square the
// sidebar uses, says its title, its project in grey, and its state at the
// far end, and one brighter pane glides between rows as the selection.

use super::*;
use crate::ui::shell::tint::{self, Tint, square_at};

/// A section's name over its rows. The live sessions have none: they are
/// what the panel is for, and they lead.
fn section(label: &'static str) -> AnyElement {
    div()
        .h(px(SECTION_H))
        .pl(px(20.))
        .pt(px(10.))
        .line_height(px(14.))
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(glass::faint())
        .child(label)
        .into_any_element()
}

/// A row's 28px square, inside its half-pixel rim.
fn lead(d: gpui::Div) -> AnyElement {
    d.shadow(glass::square_rim()).into_any_element()
}

fn action_square(a: QuickAction) -> AnyElement {
    let s = |icon, tint| lead(square_at(icon, tint, SQUARE, 8., 15.));
    match a {
        QuickAction::NewSession => s("plus", Tint::Clay),
        QuickAction::OpenApp => s("arrow-square-out", Tint::Grey),
        QuickAction::Reviews => s("eye", Tint::Purple),
        QuickAction::Usage => s("chart-bar", Tint::Green),
        QuickAction::Settings => s("gear-six", Tint::Grey),
    }
}

/// The key an action answers to in the list, shown where a session's state goes.
fn action_key(a: QuickAction) -> Option<String> {
    match a {
        QuickAction::NewSession => Some(format!("{}N", primary())),
        _ => None,
    }
}

/// A session's state, in a word or a time: "Needs you", a running clock, how
/// long a resting one has rested.
fn state_label(s: &QuickSession, now: i64) -> String {
    match s.state {
        SessionState::AwaitingPermission => "Needs you".into(),
        SessionState::Running => clock::label(s.started_ms, now).unwrap_or_else(|| "Working".into()),
        _ => s
            .last_ms
            .map(|t| crate::api::sidebar::short_ago(now - t))
            .filter(|a| !a.is_empty())
            .unwrap_or_else(|| "Idle".into()),
    }
}

impl QuickPanel {
    /// The list view: the search row over the sections.
    pub(super) fn render_list_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let search = div()
            .flex_none()
            .h(px(HEADER_H))
            .px(px(HEAD_X))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(svg().path(icon("magnifying-glass")).size(px(18.)).flex_none().text_color(glass::faint()))
            .child(control(div().flex_1().min_w_0().text_size(px(19.)).text_color(glass::ink())).child(self.query.clone()));
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(search)
            .child(div().flex_none().h(px(1.)).bg(glass::hairline()))
            .child(self.render_rows(cx))
            .into_any_element()
    }

    fn render_rows(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let items = self.items();
        if items.is_empty() {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.5))
                .text_color(glass::quiet())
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
        let mut y = 0.;
        let mut last: Option<Option<&'static str>> = None;
        for (i, item) in items.iter().enumerate() {
            let name = match item {
                Item::Session(_) => None,
                Item::Recent(_) => Some("Recent"),
                Item::Action(_) => Some("Start"),
            };
            if last != Some(name) {
                if let Some(label) = name {
                    children.push(section(label));
                    y += SECTION_H;
                }
                last = Some(name);
            }
            row_top.push(y);
            // The selection is child 0, so the rows count from 1.
            row_child.push(children.len() + 1);
            children.push(self.render_row(i, item, now, cx));
            y += ROW_H;
        }
        self.row_child = row_child;

        // The selection is positioned against the list's padding edge, so it
        // is placed past the padding itself.
        let highlight = div()
            .absolute()
            .left(px(LIST_PAD))
            .right(px(LIST_PAD))
            .h(px(ROW_H))
            .rounded(px(12.))
            .bg(glass::pane())
            .shadow(glass::pane_shadow())
            .with_spring(
                "quick-sel",
                gpui::SpringAnimation::new(motion::spring::TOGGLE).to(LIST_PAD + row_top[sel]),
                |d, y| d.top(px(y)),
            );
        div()
            .id("quick-list")
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .relative()
            .p(px(LIST_PAD))
            // The rows are the scroller's own children, which is what lets the
            // keyboard scroll one into view by its index.
            .child(highlight)
            .children(children)
            .into_any_element()
    }

    fn render_row(&self, i: usize, item: &Item, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let (lead_sq, title, note, right): (AnyElement, String, Option<String>, Option<String>) = match item {
            Item::Session(s) => {
                let sq = lead(tint::status_at(&format!("q-{}", s.id), s.state, SQUARE, 8., 14., 11.));
                (sq, s.title.clone(), s.project.clone(), Some(state_label(s, now)))
            }
            Item::Recent(r) => {
                let sq = lead(square_at("clock-counter-clockwise", Tint::Grey, SQUARE, 8., 15.));
                let age = r.at_ms.map(|t| crate::api::sidebar::short_ago(now - t)).filter(|a| !a.is_empty());
                (sq, r.title.clone(), r.project.clone(), age)
            }
            Item::Action(a) => (action_square(*a), action_label(*a).to_string(), None, action_key(*a)),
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
            .child(lead_sq)
            .child(
                div()
                    .flex_none()
                    .max_w(px(380.))
                    .text_size(px(14.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(glass::ink())
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(SharedString::from(title)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(13.5))
                    .text_color(glass::quiet())
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .children(note),
            )
            .children(right.map(|label| div().flex_none().text_size(px(12.5)).text_color(glass::quiet()).child(label)));
        control(row).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(state: SessionState, started_ms: Option<i64>, last_ms: Option<i64>) -> QuickSession {
        QuickSession { id: "s".into(), title: "t".into(), project: None, state, activity: None, started_ms, last_ms }
    }

    #[test]
    fn a_row_says_its_state_in_a_word_or_a_time() {
        let now = 10_000_000;
        assert_eq!(state_label(&session(SessionState::AwaitingPermission, None, None), now), "Needs you");
        assert_eq!(state_label(&session(SessionState::Running, Some(now - 21_000), None), now), "0:21");
        assert_eq!(state_label(&session(SessionState::Running, None, None), now), "Working");
        assert_eq!(state_label(&session(SessionState::Idle, None, Some(now - 4 * 60_000)), now), "4m");
        assert_eq!(state_label(&session(SessionState::Idle, None, None), now), "Idle");
    }
}
