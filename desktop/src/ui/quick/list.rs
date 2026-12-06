// The list: the search row over what is live now, what ran recently, and
// what can be started, in sections on the glass. One soft pane glides
// between rows as the selection, inset inside the list's padding rather than
// a full-width slab. Each row is drawn in rows.rs.

use super::sizing::{Entry, entries};
use super::*;

/// A section's name over its rows, its text on the panel's one left edge.
fn section(label: &'static str) -> AnyElement {
    div()
        .flex_none()
        .h(px(SECTION_H))
        .pl(px(ROW_X))
        .pt(px(10.))
        .line_height(px(14.))
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(glass::t3())
        .child(label)
        .into_any_element()
}

impl QuickPanel {
    /// The list view: the search row, its hairline, and the sections.
    pub(super) fn render_list_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let chip = self.shortcut.clone().map(|s| {
            div()
                .flex_none()
                .py(px(3.))
                .px(px(8.))
                .rounded(px(6.))
                .bg(glass::chip())
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(glass::t3())
                .child(s)
        });
        let search = div()
            .flex_none()
            .h(px(SEARCH_H))
            .px(px(EDGE))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(svg().path(icon("magnifying-glass")).size(px(SLOT)).flex_none().text_color(glass::t3()))
            .child(control(div().flex_1().min_w_0().text_size(px(17.)).text_color(glass::ink())).child(self.query.clone()))
            .children(chip);
        div()
            .flex_none()
            .flex()
            .flex_col()
            .child(search)
            .child(div().flex_none().h(px(1.)).bg(glass::hairline()))
            .child(self.render_rows(cx))
            .into_any_element()
    }

    fn render_rows(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let items = self.items();
        let view_h = self.list_h(&items);
        if items.is_empty() {
            return div()
                .flex_none()
                .h(px(view_h))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.5))
                .text_color(glass::t3())
                .child("Nothing matches.")
                .into_any_element();
        }
        let sel = self.sel.min(items.len() - 1);
        let now = clock::now();

        // Lay the rows out first: where each one sits, so the selection can
        // glide to it, and which child it is, so the keyboard can scroll to it.
        let mut children: Vec<AnyElement> = Vec::new();
        let mut row_top: Vec<f32> = vec![0.; items.len()];
        let mut row_child: Vec<usize> = vec![0; items.len()];
        let mut y = 0.;
        for e in entries(&items) {
            match e {
                Entry::Label(label) => children.push(section(label)),
                Entry::Row(i) => {
                    row_top[i] = y;
                    // The selection is child 0, so the entries count from 1.
                    row_child[i] = children.len() + 1;
                    children.push(self.render_row(i, &items[i], now, cx));
                }
            }
            y += e.height(&items);
        }
        self.row_child = row_child;

        // The selection is positioned against the list's outer edge, so it
        // is placed past the padding itself.
        let sel_h = Entry::Row(sel).height(&items);
        let highlight = div()
            .absolute()
            .left(px(LIST_X))
            .right(px(LIST_X))
            .h(px(sel_h))
            .rounded(px(11.))
            .bg(glass::sel())
            .shadow(glass::sel_shadow())
            .with_spring(
                "quick-sel",
                gpui::SpringAnimation::new(motion::spring::TOGGLE).to(LIST_TOP + row_top[sel]),
                |d, y| d.top(px(y)),
            );
        div()
            .id("quick-list")
            .track_scroll(&self.scroll)
            .flex_none()
            .h(px(view_h))
            .overflow_y_scroll()
            .relative()
            .pt(px(LIST_TOP))
            .pb(px(LIST_BOTTOM))
            .px(px(LIST_X))
            // The rows are the scroller's own children, which is what lets the
            // keyboard scroll one into view by its index.
            .child(highlight)
            .children(children)
            .into_any_element()
    }
}
