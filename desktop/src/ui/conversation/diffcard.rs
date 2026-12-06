// A file a turn changed, as a row of the turn's list (changes.rs) that folds:
// the row always says which file and how much changed, and the lines beneath
// it open only when the reader clicks. Every file starts folded, however small
// the change: a new 135-line file used to be a wall of green in the middle of
// the reply.

use super::*;

/// Height of one diff line, and the padding above and below them all, as
/// `tools::diff_lines` draws them; the fold animates to this height.
const LINE_H: f32 = 21.;
const LINES_PAD: f32 = 12.;
/// The "N more lines" bar under a long diff.
const MORE_H: f32 = 34.;

/// A card the reader folded or opened, and when, so the change animates and
/// a toggle mid-flight continues from where it was.
#[derive(Clone, Copy, Debug)]
pub(super) struct Fold {
    open: bool,
    at: Instant,
    /// How open it was when this toggle happened (0 folded, 1 open).
    from: f32,
}

/// How open a card is now, 0 to 1, and whether it is still moving.
fn openness(fold: Option<&Fold>, cx: &App) -> (f32, bool) {
    openness_at(fold, motion::reduced(cx))
}

/// `openness` with the reduced-motion setting passed in, so it can be tested
/// without an app.
fn openness_at(fold: Option<&Fold>, reduced: bool) -> (f32, bool) {
    let Some(f) = fold else { return (0., false) };
    let to = if f.open { 1. } else { 0. };
    let dur = if f.open { motion::SETTLE } else { motion::QUICK };
    let t = f.at.elapsed().as_secs_f32() / dur.as_secs_f32();
    if reduced || t >= 1. {
        return (to, false);
    }
    (motion::lerp(f.from, to, motion::ease_out(t.max(0.))), true)
}

/// A card's identity across re-renders: the turn it belongs to and its file.
/// A turn's diffs are one per file, so this does not move as text streams.
fn diff_key(turn: u64, path: &str) -> (u64, u64) {
    (turn, hash_of(|h| path.hash(h)))
}

impl ConversationView {
    fn toggle_diff(&mut self, ix: usize, key: (u64, u64), cx: &mut Context<Self>) {
        let (now, _) = openness(self.diff_open.get(&key), cx);
        let open = !self.diff_open.get(&key).is_some_and(|f| f.open);
        self.diff_open.insert(key, Fold { open, at: Instant::now(), from: now });
        self.list.remeasure_items(ix..ix + 1);
        cx.notify();
        // Measured once more when it settles, in case it moved out of view
        // mid-animation (the list only re-lays-out rows it can see).
        let settle = if open { motion::SETTLE } else { motion::QUICK };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(settle + Duration::from_millis(20)).await;
            let _ = this.update(cx, |this, cx| {
                if ix < this.rows.len() {
                    this.list.remeasure_items(ix..ix + 1);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// One changed file as a row of the turn's list (changes.rs): which
    /// file and how much changed, its actions while the pointer is on it, and
    /// its lines folding open beneath it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_file(
        &mut self,
        ix: usize,
        tkey: u64,
        i: usize,
        at: (usize, usize),
        d: &FileDiff,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = diff_key(tkey, &d.path);
        let (open, moving) = openness(self.diff_open.get(&key), cx);
        if moving {
            window.request_animation_frame();
        }
        let hovered = self.file_hover == Some(key);
        let copy_id = format!("diff-copy-{}-{}", key.0, key.1);
        let copied = self.just_copied(&copy_id);
        // The actions show on the row under the pointer (and stay while a copy
        // says it copied); at rest a row is only the file and its counts.
        let actions = (hovered || copied).then(|| {
            let button = |id: &'static str, name: &'static str, tip_color: gpui::Rgba| {
                div()
                    .id(id)
                    .size(px(24.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    // A step darker than the row's own hover, which is sunk.
                    .hover(|s| s.bg(theme::calm().line))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(parts::ic_answer(name, 14., tip_color))
            };
            let copy_text: String = d
                .lines
                .iter()
                .map(|l| {
                    let m = match l.kind {
                        crate::model::DiffKind::Added => '+',
                        crate::model::DiffKind::Removed => '-',
                        crate::model::DiffKind::Context => ' ',
                    };
                    format!("{m}{}\n", l.text)
                })
                .collect();
            div()
                .flex()
                .flex_none()
                .gap(px(2.))
                .child(button("copy", if copied { "check" } else { "copy" }, if copied { t.ok } else { t.text2 }).on_click(
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                        this.mark_copied(copy_id.clone(), cx);
                    }),
                ))
                .child(button("open", "arrows-out", t.text2).on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.open_diff_at(at, cx);
                })))
        });
        let (name, dir) = changes::split_path(&d.path, &self.conversation.cwd);
        let head = changes::file_line(&name, &dir, d.added, d.removed, open, actions.map(IntoElement::into_any_element), t)
            .id("diff-head")
            .cursor_pointer()
            .hover(|s| s.bg(theme::calm().sunk))
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                if *over {
                    this.file_hover = Some(key);
                } else if this.file_hover == Some(key) {
                    this.file_hover = None;
                }
                cx.notify();
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_diff(ix, key, cx)));
        let more = d.lines.len().saturating_sub(INLINE_DIFF);
        let body = (open > 0.).then(|| {
            let full = LINES_PAD + LINE_H * d.lines.len().min(INLINE_DIFF) as f32 + if more > 0 { MORE_H } else { 0. };
            div()
                .flex()
                .flex_col()
                .overflow_hidden()
                .border_t_1()
                .border_color(t.line)
                // While it moves, the body is clipped to a share of its height
                // and fades with it; at rest it takes its own height.
                .when(open < 1., |el| el.h(px(full * open)).opacity(open))
                .child(div().id("diff-body").flex_none().overflow_x_scroll().child(tools::diff_lines(&d.lines, INLINE_DIFF, t)))
                .when(more > 0, |el| {
                    el.child(
                        div()
                            .id("diff-more")
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(6.))
                            .h(px(MORE_H))
                            .px(px(14.))
                            .border_t_1()
                            .border_color(t.line)
                            .bg(t.box_bg)
                            .text_size(px(12.5))
                            .text_color(t.text2)
                            .cursor_pointer()
                            .hover(|s| s.text_color(theme::calm().text))
                            .child(format!("{more} more line{} \u{b7} Open the whole change", if more == 1 { "" } else { "s" }))
                            .on_click(cx.listener(move |this, _, _, cx| this.open_diff_at(at, cx))),
                    )
                })
        });
        div()
            .id(ElementId::NamedInteger("file".into(), i as u64))
            .flex()
            .flex_col()
            .when(i > 0, |el| el.border_t_1().border_color(t.line))
            .child(head)
            .children(body)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_nobody_touched_is_folded() {
        assert_eq!(openness_at(None, false), (0., false));
    }

    #[test]
    fn a_toggle_moves_then_settles() {
        let start = Fold { open: true, at: Instant::now(), from: 0. };
        let (f, moving) = openness_at(Some(&start), false);
        assert!(moving && f < 0.5);
        let done = Fold { open: false, at: Instant::now() - Duration::from_secs(1), from: 1. };
        assert_eq!(openness_at(Some(&done), false), (0., false));
        // Reduced motion: the end state at once, no frames asked for.
        assert_eq!(openness_at(Some(&start), true), (1., false));
    }

    #[test]
    fn the_key_follows_the_file_not_the_position() {
        assert_eq!(diff_key(7, "a.go"), diff_key(7, "a.go"));
        assert_ne!(diff_key(7, "a.go"), diff_key(7, "b.go"));
        assert_ne!(diff_key(7, "a.go"), diff_key(8, "a.go"));
    }
}
