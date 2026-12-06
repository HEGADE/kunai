// A reply's blocks: prose, groups of tool steps with each step's detail and
// output, and file diffs (drawn by changes.rs and diffcard.rs).

use super::*;

impl ConversationView {
    pub(super) fn render_block(&mut self, ix: usize, turn: usize, block: usize, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(tn) = self.conversation.turns.get(turn) else {
            return div().into_any_element();
        };
        let tkey = tn.key;
        let Some(b) = tn.blocks.get(block).cloned() else {
            return div().into_any_element();
        };
        match &b {
            Block::Text(s) => {
                let k = hash_of(|h| s.hash(h));
                let md = self.md.get(&k).cloned().unwrap_or_else(|| Arc::new(markdown::parse(s)));
                let pics = self.pic_renderer(&md, window, cx);
                let copy = self.copy_renderer(cx);
                let mcx = MdCx { scope: ix, sel: &self.sel, image: &pics, copy: &copy };
                markdown::render(&md, &mcx)
            }
            Block::Thinking(s) => thinking(s, &self.sel, ix, t),
            Block::Steps { summary, steps } => self.render_steps(ix, tkey, block, summary, steps, t, window, cx),
            // A run of diffs is its own row (RowKind::Changes); one reaching
            // here is drawn the same way, as a list of one.
            Block::Diff(_) => self.render_changes(ix, turn, block..block + 1, t, window, cx),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_steps(
        &mut self,
        ix: usize,
        tkey: u64,
        block: usize,
        summary: &str,
        steps: &[Step],
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.steps_open(tkey, block);
        let count = match steps.len() {
            1 => "1 step".to_string(),
            n => format!("{n} steps"),
        };
        let header = div()
            .id("steps-head")
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(30.))
            .pl(px(8.))
            .pr(px(10.))
            .ml(px(-8.))
            .rounded(px(8.))
            .text_size(px(13.5))
            .text_color(t.text2)
            .cursor_pointer()
            .hover(|s| s.bg(theme::calm().sunk))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_steps(ix, tkey, block, cx)))
            .child(parts::icon_stack(steps, t))
            .child(div().text_color(t.text).font_weight(FontWeight::MEDIUM).child(SharedString::from(summary.to_string())))
            .child(div().text_color(t.text3).child(count))
            .child(ic(if open { "caret-down" } else { "caret-right" }, 14., t.text3));
        let mut rows: Vec<AnyElement> = Vec::new();
        if open {
            for (si, s) in steps.iter().enumerate() {
                let k = (tkey, block, si);
                let step_open = self.open_step.contains(&k);
                rows.push(
                    parts::step_row(s, step_open, t)
                        .id(ElementId::NamedInteger("step".into(), si as u64))
                        .px(px(6.))
                        .ml(px(-6.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(|st| st.bg(theme::calm().sunk))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            Self::toggle_in(&mut this.open_step, k);
                            this.list.remeasure_items(ix..ix + 1);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
                if step_open {
                    rows.push(self.render_step_detail(ix, k, si, s, t, window, cx));
                }
            }
        }
        div()
            .flex()
            .flex_col()
            .items_start()
            .child(header)
            .when(open, |d| {
                d.child(
                    div()
                        .w_full()
                        .mt(px(6.))
                        .ml(px(3.))
                        .pl(px(17.))
                        .border_l_2()
                        .border_color(t.line)
                        .flex()
                        .flex_col()
                        .children(rows),
                )
            })
            .into_any_element()
    }

    /// An opened step: what it asked for, then what came back.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_step_detail(
        &mut self,
        ix: usize,
        k: (u64, usize, usize),
        si: usize,
        s: &Step,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let base = 1000 + si * 10;
        let body = tools::body(&s.body, &self.sel, (ix, base), t);
        let output: AnyElement = match &s.output {
            Some(out) => self.render_output(ix, k, base + 5, out, t, window, cx),
            None if self.conversation.running => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.5))
                .text_color(t.text3)
                .child(spinner::Spinner::new(ElementId::NamedInteger("step-spin".into(), si as u64), t.run_soft, t.run))
                .child(if s.tool == "Agent" || s.tool == "Task" {
                    "Working in the background \u{2014} this can finish after the turn ends."
                } else {
                    "Running\u{2026}"
                })
                .into_any_element(),
            None => div().text_size(px(12.5)).text_color(t.text3).child("No output was recorded.").into_any_element(),
        };
        div()
            .w_full()
            .pt(px(4.))
            .pb(px(12.))
            .pl(px(25.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .children(body)
            .child(output)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_output(
        &mut self,
        ix: usize,
        k: (u64, usize, usize),
        key: usize,
        out: &StepOutput,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lines: Vec<&str> = if out.text.is_empty() { Vec::new() } else { out.text.split('\n').collect() };
        let full = self.full_output.contains(&k);
        let clamped = !full && lines.len() > tools::OUTPUT_LINES;
        let shown = if clamped { lines[..tools::OUTPUT_LINES].join("\n") } else { out.text.to_string() };
        let mut col = div().w_full().flex().flex_col().gap(px(6.)).child(tools::output_bar(out, lines.len(), t));
        if let Some(path) = &out.image {
            col = col.child(self.picture(path, path, true, window, cx));
        } else if out.text.trim().is_empty() {
            col = col.child(div().font_family(theme::MONO).text_size(px(12.)).text_color(t.text3).child("(no output)"));
        } else {
            col = col.child(if out.is_error {
                div()
                    .w_full()
                    .rounded(px(8.))
                    .bg(rgb(parts::DEL_BG))
                    .px(px(12.))
                    .py(px(8.))
                    .font_family(theme::MONO)
                    .text_size(px(12.5))
                    .line_height(px(19.))
                    .text_color(rgb(parts::DEL_T))
                    .child(markdown::selectable_text(&self.sel, (ix, key), shown, None))
                    .into_any_element()
            } else {
                tools::mono_box(&self.sel, (ix, key), None, &shown, t)
            });
            if lines.len() > tools::OUTPUT_LINES {
                let label = if clamped { format!("Show {} more lines", lines.len() - tools::OUTPUT_LINES) } else { "Collapse".into() };
                col = col.child(
                    div()
                        .id(ElementId::NamedInteger("more".into(), key as u64))
                        .text_size(px(12.5))
                        .text_color(t.run)
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.8))
                        .child(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            Self::toggle_in(&mut this.full_output, k);
                            this.list.remeasure_items(ix..ix + 1);
                            cx.notify();
                        })),
                );
            }
        }
        if out.truncated {
            col = col.child(div().text_size(px(12.)).text_color(t.text3).child("output truncated"));
        }
        col.into_any_element()
    }
}
