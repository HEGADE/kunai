// A delegate call in the reply: this session handed a task to another account
// or provider, which runs it as a session of its own. The card says where it
// went and how it is going ("Delegated to Codex · gpt-6.3-astra · Working
// 1:12"), opens the child, and keeps the task and the reply a click away
// rather than printing both a second time (the model quotes what it needs).

use super::*;
use crate::model::{DelegateCard, DelegatePhase};
use crate::ui::brand;

impl ConversationView {
    pub(super) fn render_delegate(&mut self, ix: usize, c: Arc<DelegateCard>, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let id = c.tool_id.clone();
        let working = matches!(c.phase, DelegatePhase::Starting | DelegatePhase::Working);
        let bad = matches!(c.phase, DelegatePhase::Failed | DelegatePhase::Refused);
        // One border colour in GPUI, so the edge says the state: running, gone
        // wrong, or settled.
        let edge = if working { t.run_soft } else if bad { t.del } else { t.line };
        let mark = brand::brand_of(&c.account, None, Some(&c.model));
        let target = if c.model.is_empty() || c.model == c.account { c.account.clone() } else { format!("{} · {}", c.account, c.model) };
        let elapsed = match (c.phase, c.since_ms) {
            (DelegatePhase::Working, Some(since)) => {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(since);
                Some(parts::clock((now - since).max(0) as u64))
            }
            _ => None,
        };
        let sep = || div().text_color(t.faint).child("·");

        let mut head = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(13.))
            .child(brand::mark(mark, 14.))
            .child(div().text_color(t.text3).child("Delegated to"))
            .child(div().font_family(theme::MONO).text_size(px(12.5)).text_color(t.text).child(SharedString::from(target)))
            .child(sep())
            .child(div().text_color(t.text2).child(SharedString::from(c.status.clone())));
        if let Some(e) = elapsed {
            head = head.child(div().font_family(theme::MONO).text_size(px(12.)).text_color(t.text3).child(SharedString::from(e)));
        }
        if let Some(cost) = &c.cost {
            head = head.child(sep()).child(div().font_family(theme::MONO).text_size(px(12.)).text_color(t.text3).child(SharedString::from(cost.clone())));
        }
        head = head.child(div().flex_1());
        if working {
            head = head.child(spinner::Spinner::new(SharedString::from(format!("dg-spin-{id}")), t.spin_ring, t.run));
        }
        if let Some(child) = c.child.clone() {
            head = head.child(
                div()
                    .id(SharedString::from(format!("dg-open-{id}")))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .h(px(24.))
                    .px(px(8.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(t.line)
                    .text_size(px(12.))
                    .text_color(t.text2)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::calm().sunk).text_color(theme::calm().text))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(ConversationEvent::OpenSession(child.clone()))))
                    .child("Open")
                    .child(ic("arrow-square-out", 12., t.text3)),
            );
        }

        let open = self.delegate_open.get(&id).copied();
        let toggle = |label: &'static str, which: bool, cx: &mut Context<Self>| {
            let on = open == Some(which);
            let key = id.clone();
            div()
                .id(SharedString::from(format!("dg-{label}-{id}")))
                .px(px(6.))
                .h(px(22.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .text_size(px(12.))
                .text_color(if on { t.text } else { t.text3 })
                .when(on, |d| d.bg(theme::calm().sunk))
                .cursor_pointer()
                .hover(|s| s.bg(theme::calm().sunk).text_color(theme::calm().text))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.delegate_open.get(&key) == Some(&which) {
                        this.delegate_open.remove(&key);
                    } else {
                        this.delegate_open.insert(key.clone(), which);
                    }
                    this.list.remeasure_items(ix..ix + 1);
                    cx.notify();
                }))
                .child(label)
        };
        let mut meta = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(22.))
            .text_size(px(11.5))
            .text_color(t.faint)
            .child(div().font_family(theme::MONO).child(if c.edit { "edit" } else { "read only" }));
        if !c.branch.is_empty() {
            meta = meta.child(div().font_family(theme::MONO).text_color(t.text3).child(SharedString::from(c.branch.clone())));
        }
        if !c.reason.is_empty() {
            meta = meta.child(div().text_color(t.text3).overflow_hidden().text_ellipsis().whitespace_nowrap().min_w_0().child(SharedString::from(c.reason.clone())));
        }
        meta = meta.child(div().flex_1());
        if !c.task.is_empty() {
            meta = meta.child(toggle("Task", false, cx));
        }
        if !c.reply.is_empty() {
            meta = meta.child(toggle("Reply", true, cx));
        }

        let mut card = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .py(px(10.))
            .px(px(12.))
            .rounded(px(10.))
            .bg(t.box_bg)
            .border_1()
            .border_color(edge)
            .child(head)
            .child(meta);
        if let Some(which) = open {
            let text = if which { c.reply.clone() } else { c.task.clone() };
            card = card.child(
                div()
                    .ml(px(22.))
                    .pl(px(10.))
                    .border_l_1()
                    .border_color(t.line)
                    .text_size(px(13.))
                    .text_color(t.text2)
                    .child(SharedString::from(text)),
            );
        }
        div().w_full().py(px(6.)).child(card).into_any_element()
    }
}
