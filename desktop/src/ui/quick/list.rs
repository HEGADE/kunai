// The list: every session, ordered by how much it wants you, with one
// selection that glides between rows.

use super::*;

impl QuickPanel {
    /// The list view: the search header over the rows.
    pub(super) fn render_list_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let overall = self.sessions.iter().map(|s| s.state).min_by_key(|s| rank(*s)).filter(|s| rank(*s) < 2);
        let search = div()
            .flex_none()
            .h(px(HEADER_H))
            .px(px(22.))
            .flex()
            .items_center()
            .gap(px(16.))
            .border_b_1()
            .border_color(t.line)
            .child(horizon(overall, t))
            .child(control(div().flex_1().min_w_0().text_size(px(16.5))).child(self.query.clone()));
        div().flex_1().min_h_0().flex().flex_col().child(search).child(self.render_rows(t, cx)).into_any_element()
    }

    fn render_rows(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let vis: Vec<QuickSession> = self.visible().into_iter().cloned().collect();
        if vis.is_empty() {
            let msg = if self.sessions.is_empty() { "No sessions yet." } else { "Nothing matches." };
            return div().flex_1().flex().items_center().justify_center().text_size(px(14.)).text_color(t.text3).child(msg).into_any_element();
        }
        let sel = self.sel.min(vis.len() - 1);
        let now = clock::now();
        let mut list = div().id("quick-list").flex_1().min_h_0().relative().overflow_y_scroll().px(px(10.)).py(px(LIST_PAD));
        // The selection is one highlight that glides between rows on a
        // spring, rather than each row lighting up on its own. A short clay
        // rule at its edge is the one place the panel spends the accent.
        list = list.child(
            div()
                .absolute()
                .left(px(10.))
                .right(px(10.))
                .h(px(ROW_H))
                .rounded(px(12.))
                .bg(t.sunk)
                .flex()
                .items_center()
                .child(div().ml(px(5.)).w(px(3.)).h(px(20.)).rounded(px(2.)).bg(t.accent))
                .with_spring(
                    "quick-sel",
                    gpui::SpringAnimation::new(motion::spring::TOGGLE).to(LIST_PAD + sel as f32 * ROW_H),
                    |d, y| d.top(px(y)),
                ),
        );
        for (i, s) in vis.iter().enumerate() {
            let id = s.id.clone();
            let right: Option<(String, Rgba)> = match s.state {
                SessionState::AwaitingPermission => Some(("Needs you".into(), t.ask)),
                SessionState::Running => Some((clock::label(s.started_ms, now).unwrap_or_else(|| "Working".into()), t.run)),
                _ => None,
            };
            let selected = i == sel;
            let row = div()
                .id(ElementId::NamedInteger("quick-row".into(), i as u64))
                .relative()
                .h(px(ROW_H))
                .pl(px(16.))
                .pr(px(14.))
                .flex()
                .items_center()
                .gap(px(14.))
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
                        .gap(px(3.))
                        .child(
                            div()
                                .flex()
                                .items_baseline()
                                .gap(px(10.))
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
                                    .text_size(px(13.))
                                    .text_color(if selected { t.text2 } else { t.text3 })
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
                .child(
                    // Always laid out, shown only on the selection, so moving
                    // the selection never shifts the row's text.
                    svg()
                        .path(icon("arrow-elbow-down-left"))
                        .size(px(14.))
                        .flex_none()
                        .text_color(t.text3)
                        .opacity(if selected { 1. } else { 0. }),
                );
            list = list.child(control(row));
        }
        list.into_any_element()
    }
}
