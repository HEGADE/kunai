// What an opened step shows (the web's ToolBody and ResultView): the request,
// drawn as what it is (a command, a diff, the content written, labelled
// fields, a checklist, else the input as JSON), then what came back.

use super::markdown::selectable_text;
use super::parts::ic;
use super::scrollbox::scroll_box;
use super::select::SelHandle;
use crate::model::{DiffKind, DiffLine, StepBody, StepOutput, Todo};
use crate::theme::{self, Theme};
use gpui::{AnyElement, FontWeight, IntoElement, ParentElement, SharedString, Styled, div, prelude::*, px};

/// Output lines shown before the box scrolls instead of growing.
pub const OUTPUT_LINES: usize = 18;
/// How tall a box of mono text grows before it scrolls: OUTPUT_LINES lines of
/// 19px plus the box's own 8px above and below.
pub const MONO_MAX_H: f32 = OUTPUT_LINES as f32 * 19. + 16.;

/// A mono box: a command, code, raw JSON, or a tool's output. Long lines
/// scroll sideways and a long text scrolls inside the box (scrollbox.rs).
pub fn mono_box(sel: &SelHandle, key: (usize, usize), label: Option<&str>, text: &str, t: &Theme) -> AnyElement {
    div()
        .w_full()
        .rounded(px(8.))
        .bg(t.sunk)
        .overflow_hidden()
        .when_some(label.map(str::to_string), |d, l| {
            d.child(div().px(px(12.)).pt(px(7.)).text_size(px(10.5)).font_weight(FontWeight::MEDIUM).text_color(t.text3).child(l))
        })
        .child(
            scroll_box(
                format!("mono-{}-{}", key.0, key.1),
                Some(MONO_MAX_H),
                div()
                    .px(px(12.))
                    .py(px(8.))
                    .whitespace_nowrap()
                    .child(selectable_text(sel, key, text.trim_end_matches('\n').replace('\t', "    "), None)),
            )
            .font_family(theme::MONO)
            .text_size(px(12.5))
            .line_height(px(19.))
            .text_color(t.text),
        )
        .into_any_element()
}

/// How tall a step's diff grows before it scrolls: 16 lines of 21px.
pub const DIFF_MAX_H: f32 = 16. * 21. + 12.;

/// Diff lines in the card's style; `max` caps how many are drawn.
pub fn diff_lines(lines: &[DiffLine], max: usize, t: &Theme) -> AnyElement {
    diff_rows(lines, max, t).py(px(6.)).into_any_element()
}

/// The rows alone, with no padding around them: a virtual list draws one per
/// item, and padding there would open a gap between every pair of lines.
pub fn diff_rows(lines: &[DiffLine], max: usize, t: &Theme) -> gpui::Div {
    div()
        .font_family(theme::MONO)
        .text_size(px(12.5))
        .line_height(px(21.))
        .children(lines.iter().take(max).map(|l| {
            let (bg, fg, mark) = match l.kind {
                DiffKind::Removed => (Some(theme::calm().del_bg), theme::calm().del_ink, "\u{2212}"),
                DiffKind::Added => (Some(theme::calm().add_bg), theme::calm().add_ink, "+"),
                DiffKind::Context => (None, t.text, " "),
            };
            div()
                .flex()
                .when_some(bg, |d, bg| d.bg(bg))
                .text_color(fg)
                .child(
                    div()
                        .flex_none()
                        .w(px(46.))
                        .pr(px(12.))
                        .flex()
                        .justify_end()
                        .text_color(t.text3)
                        .opacity(0.7)
                        .child(l.number.map(|n| n.to_string()).unwrap_or_default()),
                )
                .child(div().flex_none().w(px(14.)).child(mark))
                .child(div().flex_1().whitespace_nowrap().child(SharedString::from(l.text.replace('\t', "    "))))
        }))
}

fn path_line(path: &str, t: &Theme) -> AnyElement {
    div()
        .font_family(theme::MONO)
        .text_size(px(12.))
        .text_color(t.text2)
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(SharedString::from(path.to_string()))
        .into_any_element()
}

fn todos(items: &[Todo], t: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .children(items.iter().map(|todo| {
            let (icon, color, done) = match todo.status.as_str() {
                "completed" => ("check-square", t.ok, true),
                "in_progress" => ("circle-notch", t.run, false),
                _ => ("square", t.text3, false),
            };
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .text_size(px(13.5))
                .line_height(px(20.))
                .child(div().pt(px(2.)).child(ic(icon, 15., color)))
                .child(
                    div()
                        .flex_1()
                        .text_color(if done { t.text3 } else { t.text })
                        .when(done, |d| d.line_through())
                        .child(SharedString::from(todo.text.clone())),
                )
        }))
        .into_any_element()
}

/// The request half. `key` is the first selection key this may use; it uses
/// at most two.
pub fn body(b: &StepBody, sel: &SelHandle, key: (usize, usize), t: &Theme) -> Option<AnyElement> {
    Some(match b {
        StepBody::None => return None,
        StepBody::Command { description, command } => div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .when(!description.is_empty(), |d| {
                d.child(div().text_size(px(13.)).text_color(t.text2).child(SharedString::from(description.clone())))
            })
            .child(mono_box(sel, key, Some("SHELL"), command, t))
            .into_any_element(),
        StepBody::Diff { path, lines } => div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(path_line(path, t))
            .child(
                div()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(t.line)
                    .bg(t.canvas)
                    .overflow_hidden()
                    .child(scroll_box(format!("sdiff-box-{}-{}", key.0, key.1), Some(DIFF_MAX_H), diff_lines(lines, 400, t))),
            )
            .into_any_element(),
        StepBody::Code { path, text } => {
            div().flex().flex_col().gap(px(6.)).child(path_line(path, t)).child(mono_box(sel, key, None, text, t)).into_any_element()
        }
        StepBody::Fields { fields, quote } => div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .children(fields.iter().map(|(k, v)| {
                div()
                    .flex()
                    .gap(px(10.))
                    .text_size(px(13.))
                    .child(div().flex_none().w(px(64.)).text_color(t.text3).child(SharedString::from(k.clone())))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(theme::MONO)
                            .text_size(px(12.5))
                            .text_color(t.text)
                            .child(SharedString::from(v.clone())),
                    )
            }))
            .when(!quote.is_empty(), |d| {
                d.child(
                    div()
                        .border_l_2()
                        .border_color(t.line_strong)
                        .pl(px(12.))
                        .text_size(px(13.5))
                        .line_height(px(20.))
                        .text_color(t.text2)
                        .child(selectable_text(sel, (key.0, key.1 + 1), quote.clone(), None)),
                )
            })
            .into_any_element(),
        StepBody::Todos(items) => todos(items, t),
        StepBody::Json(json) => mono_box(sel, key, None, json, t),
    })
}

/// The bar over a tool's output: Output or Error, and how many lines.
pub fn output_bar(out: &StepOutput, lines: usize, t: &Theme) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(7.))
        .text_size(px(12.))
        .text_color(if out.is_error { t.del } else { t.text3 })
        .child(div().size(px(6.)).rounded_full().bg(if out.is_error { t.del } else { t.line_strong }))
        .child(div().font_weight(FontWeight::MEDIUM).child(if out.is_error { "Error" } else { "Output" }))
        .when(lines > 0, |d| {
            d.child(div().font_family(theme::MONO).text_color(t.text3).child(if lines == 1 {
                "1 line".to_string()
            } else {
                format!("{lines} lines")
            }))
        })
        .into_any_element()
}
