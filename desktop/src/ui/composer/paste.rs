// A long paste becomes a chip rather than text in the box. Pasting a log or a
// file put every line of it into the field, which then had to be scrolled
// through to find what you were writing about it, and into the conversation,
// where it had to be scrolled past for minutes. Past PASTE_LINES lines or
// PASTE_CHARS characters it is held as "Pasted text · 312 lines" beside the
// files, opened by a click to read it (v1 is a read view, not an editor), and
// taken out with its ×. Each paste is its own chip, and Undo takes one back
// like any other edit, since the chips live in the field's own history.
//
// On Send the whole text goes to the agent after what was typed, each paste
// under a "Pasted text" heading in a fence longer than any it contains, so the
// model reads it as quoted material and not as more of the instruction.

use super::{Composer, field::EditKind};
use crate::assets::icon;
use crate::theme;
use gpui::{AnyElement, Context, ElementId, FontWeight, IntoElement, ParentElement, SharedString, Styled, Window, div, prelude::*, px, svg};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// A paste longer than this many lines becomes a chip.
pub const PASTE_LINES: usize = 20;
/// Or longer than this many characters.
pub const PASTE_CHARS: usize = 2000;

/// Lines the open chip shows; past this it says how many more.
const VIEW_LINES: usize = 400;

/// One long paste on its way into the next message.
#[derive(Clone, Debug)]
pub struct Pasted {
    pub id: u64,
    /// Shared, because every undo step holds a copy of the chips.
    pub text: Arc<str>,
    pub lines: usize,
}

/// Same chip, same paste: the text cannot change under an id.
impl PartialEq for Pasted {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Pasted {}

static IDS: AtomicU64 = AtomicU64::new(1);

/// Whether a paste is long enough to become a chip.
pub fn is_long(text: &str) -> bool {
    text.lines().count() > PASTE_LINES || text.chars().count() > PASTE_CHARS
}

/// What Send sends: the typed text, then each paste under its heading.
pub fn assemble(typed: &str, pastes: &[Pasted]) -> String {
    let mut out = typed.trim().to_string();
    for p in pastes {
        let body = p.text.trim_end_matches('\n');
        let fence = "`".repeat(longest_backtick_run(body).max(2) + 1);
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&format!("Pasted text:\n{fence}\n{body}\n{fence}"));
    }
    out
}

fn longest_backtick_run(s: &str) -> usize {
    let (mut best, mut run) = (0, 0);
    for c in s.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        best = best.max(run);
    }
    best
}

/// "312 lines", or the characters when it is one long line.
pub fn size_label(p: &Pasted) -> String {
    if p.lines > 1 { format!("{} lines", p.lines) } else { format!("{} characters", p.text.chars().count()) }
}

impl Composer {
    /// Holds a long paste as a chip, as one undoable step.
    pub(super) fn paste_as_chip(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.field.record(EditKind::Other);
        let lines = text.trim_end_matches('\n').lines().count();
        self.field.pastes.push(Pasted { id: IDS.fetch_add(1, Ordering::Relaxed), text: text.into(), lines });
        self.changed(window, cx);
    }

    fn remove_paste(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.field.record(EditKind::Other);
        self.field.pastes.retain(|p| p.id != id);
        if self.open_paste == Some(id) {
            self.open_paste = None;
        }
        self.changed(window, cx);
    }

    /// The chips, in the same row and style as staged files.
    pub(super) fn paste_chips(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = theme::calm();
        self.field
            .pastes
            .iter()
            .map(|p| {
                let id = p.id;
                let open = self.open_paste == Some(id);
                div()
                    .id(ElementId::NamedInteger("paste".into(), id))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(44.))
                    .pl(px(5.))
                    .pr(px(5.))
                    .max_w(px(300.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(if open { t.line_strong } else { t.line })
                    .bg(if open { t.sunk } else { t.canvas })
                    .cursor_pointer()
                    .hover(|s| s.border_color(theme::calm().line_strong))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_paste = if this.open_paste == Some(id) { None } else { Some(id) };
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex_none()
                            .size(px(34.))
                            .rounded(px(7.))
                            .bg(t.sunk)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(svg().path(icon("file-text")).size(px(16.)).text_color(t.text3)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().whitespace_nowrap().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(t.text).child("Pasted text"))
                            .child(
                                div()
                                    .whitespace_nowrap()
                                    .font_family(theme::MONO)
                                    .text_size(px(11.5))
                                    .text_color(t.text3)
                                    .child(SharedString::from(size_label(p))),
                            ),
                    )
                    .child(
                        div()
                            .id(ElementId::NamedInteger("unpaste".into(), id))
                            .flex_none()
                            .size(px(22.))
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|st| st.bg(theme::calm().sunk))
                            .child(svg().path(icon("x")).size(px(13.)).text_color(t.text2))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.remove_paste(id, window, cx);
                            })),
                    )
                    .into_any_element()
            })
            .collect()
    }

    /// The open chip's text, to read before sending: a bounded box that
    /// scrolls, under the chips.
    pub(super) fn paste_view(&self) -> Option<AnyElement> {
        let t = theme::calm();
        let p = self.field.pastes.iter().find(|p| Some(p.id) == self.open_paste)?;
        let shown: String = p.text.lines().take(VIEW_LINES).collect::<Vec<_>>().join("\n");
        let more = p.lines.saturating_sub(VIEW_LINES);
        Some(
            div()
                .px(px(14.))
                .pt(px(8.))
                .child(
                    div()
                        .id(ElementId::NamedInteger("paste-view".into(), p.id))
                        .max_h(px(220.))
                        .overflow_y_scroll()
                        .px(px(12.))
                        .py(px(9.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(t.line)
                        .bg(t.canvas)
                        .font_family(theme::MONO)
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(t.text2)
                        .child(SharedString::from(shown))
                        .when(more > 0, |d| {
                            d.child(div().pt(px(6.)).font_family(theme::SANS).text_color(t.text3).child(format!("{more} more lines, all of which are sent")))
                        }),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pasted(text: &str) -> Pasted {
        Pasted { id: IDS.fetch_add(1, Ordering::Relaxed), text: text.into(), lines: text.lines().count() }
    }

    #[test]
    fn short_pastes_stay_text() {
        assert!(!is_long("one line"));
        assert!(!is_long(&vec!["x"; PASTE_LINES].join("\n")));
        assert!(!is_long(&"y".repeat(PASTE_CHARS)));
    }

    #[test]
    fn long_pastes_become_chips() {
        assert!(is_long(&vec!["x"; PASTE_LINES + 1].join("\n")));
        assert!(is_long(&"y".repeat(PASTE_CHARS + 1)));
    }

    #[test]
    fn the_paste_follows_what_was_typed() {
        let p = pasted("panic: boom\n  at main.go:12\n");
        assert_eq!(assemble("  why does this fail? ", &[p]), "why does this fail?\n\nPasted text:\n```\npanic: boom\n  at main.go:12\n```");
    }

    #[test]
    fn a_paste_alone_has_no_leading_gap_and_several_stay_in_order() {
        let (a, b) = (pasted("first"), pasted("second"));
        assert_eq!(assemble("", &[a, b]), "Pasted text:\n```\nfirst\n```\n\nPasted text:\n```\nsecond\n```");
    }

    #[test]
    fn a_fence_inside_the_paste_cannot_close_it() {
        let p = pasted("readme\n```sh\nmake\n```");
        let out = assemble("", &[p]);
        assert!(out.starts_with("Pasted text:\n````\n"), "{out}");
        assert!(out.ends_with("\n````"), "{out}");
    }

    #[test]
    fn nothing_pasted_is_just_the_text() {
        assert_eq!(assemble("hi", &[]), "hi");
    }
}
