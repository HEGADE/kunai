// The list: every session, ordered by how much it wants you, with one
// selection that glides between rows.

use super::*;

impl QuickPanel {
    pub(super) fn render_list(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let vis: Vec<QuickSession> = self.visible().into_iter().cloned().collect();
        if vis.is_empty() {
            let msg = if self.sessions.is_empty() { "No sessions yet." } else { "Nothing matches." };
            return div().h(px(ROW_H * 2.)).flex().items_center().justify_center().text_size(px(14.)).text_color(t.text3).child(msg).into_any_element();
        }
        let sel = self.sel.min(vis.len() - 1);
        let mut list = div()
            .id("quick-list")
            .relative()
            .max_h(px(ROW_H * MAX_ROWS as f32 + 8.))
            .overflow_y_scroll()
            .px(px(8.))
            .py(px(4.));
        // The selection is one highlight that glides between rows on a
        // spring, rather than each row lighting up on its own.
        list = list.child(
            div()
                .absolute()
                .left(px(8.))
                .right(px(8.))
                .h(px(ROW_H))
                .rounded(px(12.))
                .bg(t.sunk)
                .with_spring(
                    "quick-sel",
                    gpui::SpringAnimation::new(motion::spring::TOGGLE).to(4. + sel as f32 * ROW_H),
                    |d, y| d.top(px(y)),
                ),
        );
        for (i, s) in vis.iter().enumerate() {
            let id = s.id.clone();
            let right: Option<(String, Rgba)> = match s.state {
                SessionState::AwaitingPermission => Some(("Needs you".into(), t.ask)),
                SessionState::Running => s.clock.clone().map(|c| (c, t.run)),
                _ => None,
            };
            list = list.child(
                div()
                    .id(ElementId::NamedInteger("quick-row".into(), i as u64))
                    .relative()
                    .h(px(ROW_H))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .cursor_pointer()
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if this.sel != i {
                            this.sel = i;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| this.enter(id.clone(), window, cx)))
                    .child(dot(s.state, t))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap(px(8.))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .text_size(px(14.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.text)
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .child(SharedString::from(s.title.clone())),
                                    )
                                    .when_some(s.project.clone(), |d, p| {
                                        d.child(div().flex_none().font_family(theme::MONO).text_size(px(11.5)).text_color(t.text3).child(p))
                                    }),
                            )
                            .when_some(s.activity.clone(), |d, a| {
                                d.child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(t.text2)
                                        .whitespace_nowrap()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .child(a),
                                )
                            }),
                    )
                    .when_some(right, |d, (label, color)| {
                        d.child(div().flex_none().font_family(theme::MONO).text_size(px(12.)).text_color(color).child(label))
                    })
                    .when(i == sel, |d| d.child(svg().path(icon("arrow-elbow-down-left")).size(px(14.)).flex_none().text_color(t.text3))),
            );
        }
        list.into_any_element()
    }
}
