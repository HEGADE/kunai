// A finished turn's footer (duration, tokens, cost, Copy), the token
// explanation, and reverting a turn's changes.

use super::*;

/// What the token numbers mean (the web footer's info popover).
pub(super) fn explain_panel(f: &TurnFooter, t: &Theme) -> AnyElement {
    let row = |k: &'static str, v: i64| {
        div()
            .flex()
            .justify_between()
            .child(div().child(k))
            .child(div().font_family(theme::MONO).child(crate::api::chat::format_tokens(v)))
    };
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .p(px(12.))
        .max_w(px(360.))
        .rounded(px(10.))
        .border_1()
        .border_color(t.line)
        .bg(t.box_bg)
        .text_size(px(12.5))
        .line_height(px(18.))
        .text_color(t.text2)
        .child(row("New", f.new_tokens))
        .child(row("Cached", f.cached_tokens))
        .child(row("Output", f.output_tokens))
        .child(div().pt(px(4.)).text_color(t.text3).child(
            "Claude re-sends the whole conversation on every tool call, so a long turn reads the same context many times over. Those re-reads are cached and cost a fraction of new input, which is why the cached number runs far ahead of the price.",
        ))
        .into_any_element()
}

impl ConversationView {
    /// The footer under a finished reply (the web's TurnFooter): its numbers,
    /// Copy, Revert (or Undo revert), and what the token numbers mean.
    pub(super) fn render_footer(&mut self, ix: usize, ti: usize, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(turn) = self.conversation.turns.get(ti) else { return div().into_any_element() };
        let Some(f) = turn.footer.clone() else { return div().into_any_element() };
        let (tkey, seq) = (turn.key, turn.seq);
        let copy_id = format!("reply-{tkey}");
        let copied = self.just_copied(&copy_id);
        let small = |id: SharedString, icon: &'static str, label: String, color: gpui::Rgba| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(5.))
                .h(px(26.))
                .px(px(7.))
                .rounded(px(7.))
                .text_size(px(12.5))
                .text_color(color)
                .cursor_pointer()
                .hover(|s| s.bg(theme::calm().sunk).text_color(theme::calm().text))
                .active(|s| s.opacity(motion::press::DIM))
                .child(parts::ic_answer(icon, 13., color))
                .child(label)
        };
        let mut row = div().flex().items_center().gap(px(4.)).ml(px(-7.));
        if !f.meta.is_empty() {
            row = row.child(
                div().px(px(7.)).font_family(theme::MONO).text_size(px(12.)).text_color(t.text3).child(SharedString::from(f.meta.clone())),
            );
        }
        if !f.reply.is_empty() {
            let reply = f.reply.clone();
            row = row.child(
                small(
                    format!("fcopy-{tkey}").into(),
                    if copied { "check" } else { "copy" },
                    if copied { "Copied".into() } else { "Copy".into() },
                    if copied { t.ok } else { t.text3 },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(reply.clone()));
                    this.mark_copied(copy_id.clone(), cx);
                })),
            );
        }
        let mut panel: Option<AnyElement> = None;
        if let Some(seq) = seq {
            if let Some(safety) = self.reverted.get(&seq).cloned() {
                let busy = self.revert.as_ref().is_some_and(|r| r.seq == seq && r.busy);
                row = row.child(
                    small(format!("undo-{tkey}").into(), "arrow-counter-clockwise", if busy { "Undoing\u{2026}".into() } else { "Undo revert".into() }, t.text3)
                        .on_click(cx.listener(move |this, _, _, cx| this.undo_revert(seq, safety.clone(), cx))),
                );
            } else if self.checkpoints.contains(&seq) {
                let done = self.revert_done.is_some_and(|(s, at)| s == seq && at.elapsed() < Duration::from_millis(2400));
                row = row.child(
                    small(
                        format!("revert-{tkey}").into(),
                        if done { "check" } else { "arrow-counter-clockwise" },
                        if done { "Reverted".into() } else { "Revert".into() },
                        if done { t.ok } else { t.text3 },
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.ask_revert(ix, seq, cx))),
                );
                if self.revert.as_ref().is_some_and(|r| r.seq == seq) {
                    panel = Some(self.render_revert(ix, t, cx));
                }
            }
        }
        if f.new_tokens > 0 || f.cached_tokens > 0 || f.output_tokens > 0 {
            row = row.child(
                div()
                    .id(SharedString::from(format!("explain-{tkey}")))
                    .size(px(24.))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::calm().sunk))
                    .child(ic("info", 14., t.text3))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.explain = if this.explain == Some(tkey) { None } else { Some(tkey) };
                        this.list.remeasure_items(ix..ix + 1);
                        cx.notify();
                    })),
            );
            if self.explain == Some(tkey) && panel.is_none() {
                panel = Some(explain_panel(&f, t));
            }
        }
        div().flex().flex_col().gap(px(8.)).child(row).children(panel).into_any_element()
    }

    pub(super) fn ask_revert(&mut self, ix: usize, seq: u64, cx: &mut Context<Self>) {
        if self.revert.as_ref().is_some_and(|r| r.seq == seq) {
            self.revert = None;
            self.list.remeasure_items(ix..ix + 1);
            cx.notify();
            return;
        }
        let (Some(server), Some(id)) = (self.conversation.server.clone(), self.conversation.id.clone()) else { return };
        self.revert = Some(RevertAsk { seq, preview: None, busy: false });
        self.remeasure_kind(|k| matches!(k, RowKind::Footer(_)));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::Client::new(&server).revert_preview(&id, seq) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(r) = this.revert.as_mut().filter(|r| r.seq == seq) {
                    r.preview = Some(res);
                }
                this.remeasure_kind(|k| matches!(k, RowKind::Footer(_)));
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn confirm_revert(&mut self, cx: &mut Context<Self>) {
        let (Some(server), Some(id)) = (self.conversation.server.clone(), self.conversation.id.clone()) else { return };
        let Some(r) = self.revert.as_mut().filter(|r| !r.busy) else { return };
        r.busy = true;
        let seq = r.seq;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::Client::new(&server).revert(&id, seq, None) }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(done) => {
                        this.revert = None;
                        this.reverted.insert(seq, done.safety_ref);
                        this.revert_done = Some((seq, Instant::now()));
                        // "Reverted" says so for a moment; nothing else
                        // repaints an idle window to take it away.
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(Duration::from_millis(2450)).await;
                            let _ = this.update(cx, |this, cx| {
                                this.remeasure_kind(|k| matches!(k, RowKind::Footer(_)));
                                cx.notify();
                            });
                        })
                        .detach();
                    }
                    Err(e) => {
                        if let Some(r) = this.revert.as_mut() {
                            r.busy = false;
                            r.preview = Some(Err(e));
                        }
                    }
                }
                this.remeasure_kind(|k| matches!(k, RowKind::Footer(_)));
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn undo_revert(&mut self, seq: u64, safety: String, cx: &mut Context<Self>) {
        let (Some(server), Some(id)) = (self.conversation.server.clone(), self.conversation.id.clone()) else { return };
        self.revert = Some(RevertAsk { seq, preview: None, busy: true });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { crate::api::Client::new(&server).revert(&id, seq, Some(&safety)) }).await;
            let _ = this.update(cx, |this, cx| {
                this.revert = None;
                match res {
                    Ok(_) => {
                        this.reverted.remove(&seq);
                    }
                    Err(e) => cx.emit(ConversationEvent::Error("Could not undo the revert".into(), Some(e.to_string()))),
                }
                this.remeasure_kind(|k| matches!(k, RowKind::Footer(_)));
                cx.notify();
            });
        })
        .detach();
    }

    /// The question a revert asks before it acts, answered by git: a revert
    /// resets the whole repository, so the turn's own file list understates it.
    pub(super) fn render_revert(&mut self, ix: usize, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(r) = self.revert.as_ref() else { return div().into_any_element() };
        let panel = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(14.))
            .max_w(px(560.))
            .rounded(px(12.))
            .border_1()
            .border_color(t.line)
            .bg(t.box_bg)
            .text_size(px(13.))
            .line_height(px(19.))
            .text_color(t.text2);
        let button = |id: &'static str, label: &'static str, primary: bool| {
            div()
                .id(id)
                .h(px(30.))
                .px(px(13.))
                .rounded(px(9.))
                .flex()
                .items_center()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .when(primary, |d| d.bg(t.del).text_color(rgb(0xffffff)).hover(|s| s.opacity(0.9)))
                .when(!primary, |d| d.border_1().border_color(t.line_strong).text_color(t.text).hover(|s| s.bg(theme::calm().sunk)))
                .child(label)
        };
        match &r.preview {
            None => panel
                .child(div().flex().items_center().gap(px(8.)).child(spinner::Spinner::new("rv-spin", t.line, t.text3)).child("Asking git what this would change\u{2026}"))
                .into_any_element(),
            Some(Err(e)) => panel
                .child(div().text_color(t.del).child(SharedString::from(e.clone())))
                .child(div().flex().child(button("rv-close", "Close", false).on_click(cx.listener(move |this, _, _, cx| {
                    this.revert = None;
                    this.list.remeasure_items(ix..ix + 1);
                    cx.notify();
                }))))
                .into_any_element(),
            Some(Ok(p)) if p.changed.is_empty() && p.removed.is_empty() => panel
                .child("Nothing to undo: the repository already matches how it was before this turn.")
                .child(div().flex().child(button("rv-close", "Close", false).on_click(cx.listener(move |this, _, _, cx| {
                    this.revert = None;
                    this.list.remeasure_items(ix..ix + 1);
                    cx.notify();
                }))))
                .into_any_element(),
            Some(Ok(p)) => {
                let busy = r.busy;
                let rows = p.changed.iter().take(12).map(|c| {
                    div()
                        .flex()
                        .gap(px(8.))
                        .font_family(theme::MONO)
                        .text_size(px(12.))
                        .child(
                            div()
                                .w(px(14.))
                                .text_color(match c.status.as_str() {
                                    "A" => t.del,
                                    "D" => t.ok,
                                    _ => t.ask,
                                })
                                .child(SharedString::from(c.status.clone())),
                        )
                        .child(div().text_color(t.text).child(SharedString::from(c.path.clone())))
                });
                panel
                    .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(t.text).child("Restore the repository to before this turn?"))
                    .children(rows)
                    .when(p.changed.len() > 12, |d| {
                        d.child(div().font_family(theme::MONO).text_size(px(12.)).child(format!("+{} more", p.changed.len() - 12)))
                    })
                    .when(!p.removed.is_empty(), |d| {
                        let n = p.removed.len();
                        let names = p.removed.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
                        let extra = if n > 3 { format!(", +{} more", n - 3) } else { String::new() };
                        d.child(div().text_color(t.ask).child(SharedString::from(format!(
                            "{n} untracked {} will be deleted: {names}{extra}",
                            if n == 1 { "file" } else { "files" }
                        ))))
                    })
                    .child("This resets the whole repository, so anything changed after this turn goes too, including edits you made yourself. The conversation is untouched.")
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.))
                            .child(button("rv-cancel", "Cancel", false).on_click(cx.listener(move |this, _, _, cx| {
                                this.revert = None;
                                this.list.remeasure_items(ix..ix + 1);
                                cx.notify();
                            })))
                            .child(
                                button("rv-go", if busy { "Reverting\u{2026}" } else { "Revert" }, true)
                                    .on_click(cx.listener(|this, _, _, cx| this.confirm_revert(cx))),
                            ),
                    )
                    .into_any_element()
            }
        }
    }
}
