// A chart in the reply (ui/chart), with the one thing the conversation adds
// around it: a small Spec disclosure under the plot, holding the input as the
// model wrote it, which is every number the chart draws as text.

use super::*;
use crate::ui::chart::{self, Chart};

impl ConversationView {
    pub(super) fn render_chart(&mut self, ix: usize, c: Arc<Chart>, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let id = c.id.clone();
        let hover = self.chart_hover.as_ref().filter(|(k, _)| *k == id).map(|(_, s)| *s);
        let view = cx.entity().downgrade();
        let key = id.clone();
        let on_hover: chart::OnHover = Rc::new(move |slot, _, cx| {
            let key = key.clone();
            let _ = view.update(cx, |this, cx| {
                // Leaving one chart must not clear another's hover.
                if slot.is_none() && this.chart_hover.as_ref().is_none_or(|(k, _)| *k != key) {
                    return;
                }
                let next = slot.map(|s| (key, s));
                if this.chart_hover != next {
                    this.chart_hover = next;
                    cx.notify();
                }
            });
        });
        let open = self.chart_spec_open.contains(&id);
        let toggle_id = id.clone();
        let spec_toggle = div()
            .id(SharedString::from(format!("chart-spec-{id}")))
            .flex()
            .items_center()
            .gap(px(4.))
            .mt(px(8.))
            .px(px(6.))
            .ml(px(-6.))
            .h(px(24.))
            .rounded(px(6.))
            .text_size(px(12.))
            .text_color(t.text3)
            .cursor_pointer()
            .hover(|s| s.bg(theme::calm().sunk).text_color(theme::calm().text2))
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.chart_spec_open.remove(&toggle_id) {
                    this.chart_spec_open.insert(toggle_id.clone());
                }
                this.list.remeasure_items(ix..ix + 1);
                cx.notify();
            }))
            .child(ic(if open { "caret-down" } else { "caret-right" }, 13., t.text3))
            .child("Spec");
        let mut out = div()
            .flex()
            .flex_col()
            .w_full()
            .py(px(6.))
            .child(chart::view(c.clone(), hover, on_hover, t))
            .child(div().flex().child(spec_toggle));
        if open {
            out = out.child(div().mt(px(4.)).child(tools::mono_box(&self.sel, (ix, 900_000), None, &c.json, t)));
        }
        out.into_any_element()
    }
}
