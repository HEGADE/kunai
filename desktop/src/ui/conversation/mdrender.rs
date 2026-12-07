// Drawing a parsed reply (markdown.rs) as GPUI text runs, every piece of
// text joining the conversation's selection, and every link (a Markdown one
// or a bare URL, in prose or in code) opening in the browser on a click.

use super::links::style_links;
use super::markdown::{Inline, MdBlock, PROSE_LINE, PROSE_SIZE};
use super::select::{SelHandle, SelKey, Selectable};
use crate::theme::{self, Theme};
use gpui::{
    AnyElement, App, ElementId, Font, FontStyle, FontWeight, InteractiveText, IntoElement, ParentElement, SharedString,
    StrikethroughStyle, Styled, StyledText, TextRun, UnderlineStyle, Window, div, font, prelude::*, px,
};
use std::ops::Range;

/// What a rendered reply needs from the view around it: the selection its
/// text joins, how to draw a picture (the view loads and caches them), and a
/// copy button (the view remembers which one just copied).
pub struct MdCx<'a> {
    /// The row this reply is in; keeps element ids and selection keys unique.
    pub scope: usize,
    pub sel: &'a SelHandle,
    /// (src, alt) -> the picture, framed.
    pub image: &'a dyn Fn(&str, &str) -> AnyElement,
    /// (id, text) -> a button that copies the text.
    pub copy: &'a dyn Fn(ElementId, String) -> AnyElement,
}

fn run(len: usize, font: Font, color: gpui::Hsla) -> TextRun {
    TextRun { len, font, color, background_color: None, underline: None, strikethrough: None }
}

/// Text runs for an inline in the given base family and weight.
fn runs_for(inline: &Inline, family: &'static str, weight: FontWeight, t: &Theme, color: gpui::Hsla) -> Vec<TextRun> {
    inline
        .spans
        .iter()
        .map(|s| {
            let mut f = font(if s.code { theme::MONO } else { family });
            f.weight = if s.bold { FontWeight::SEMIBOLD } else if s.code { FontWeight::NORMAL } else { weight };
            f.style = if s.italic && !s.code { FontStyle::Italic } else { FontStyle::Normal };
            let mut r = run(s.len, f, if s.link { t.run.into() } else { color });
            if s.code || s.pad {
                r.background_color = Some(t.sunk.into());
            }
            if s.link {
                r.underline = Some(UnderlineStyle { color: Some(gpui::Hsla::from(t.run).opacity(0.4)), thickness: px(1.), wavy: false });
            }
            if s.strike {
                r.strikethrough = Some(StrikethroughStyle { color: Some(color), thickness: px(1.) });
            }
            r
        })
        .collect::<Vec<_>>()
}

/// Plain text that can be selected: a bubble, a code block, a tool's output.
pub fn selectable_text(sel: &SelHandle, key: SelKey, text: impl Into<SharedString>, runs: Option<Vec<TextRun>>) -> AnyElement {
    let text: SharedString = text.into();
    let styled = match runs {
        Some(r) => StyledText::new(text.clone()).with_runs(r),
        None => StyledText::new(text.clone()),
    };
    let layout = styled.layout().clone();
    Selectable::new(sel, key, text, layout, styled.into_any_element()).into_any_element()
}

fn inline_element(cx: &MdCx, n: usize, inline: &Inline, family: &'static str, weight: FontWeight, t: &Theme, color: gpui::Hsla) -> AnyElement {
    let runs = runs_for(inline, family, weight, t, color);
    let id = ElementId::NamedInteger(SharedString::new_static("md"), (cx.scope * 10_000 + n) as u64);
    linked_text(cx.sel, (cx.scope, n), id, inline.text.clone(), runs, &inline.links, t)
}

/// Text that can be selected and whose `links` open on a click. A press that
/// became a drag selected something, and must not also open the link it
/// started or ended on, so a link opens only while the selection is empty
/// (a plain click leaves it collapsed at the press).
fn linked_text(
    sel: &SelHandle,
    key: SelKey,
    id: ElementId,
    text: impl Into<SharedString>,
    runs: Vec<TextRun>,
    links: &[(Range<usize>, String)],
    t: &Theme,
) -> AnyElement {
    let text: SharedString = text.into();
    let ranges: Vec<Range<usize>> = links.iter().map(|(r, _)| r.clone()).collect();
    let styled = StyledText::new(text.clone()).with_runs(style_links(runs, &ranges, t.run.into()));
    let layout = styled.layout().clone();
    if links.is_empty() {
        return Selectable::new(sel, key, text, layout, styled.into_any_element()).into_any_element();
    }
    let urls: Vec<String> = links.iter().map(|(_, u)| u.clone()).collect();
    let selection = sel.clone();
    let interactive = InteractiveText::new(id, styled).on_click(ranges, move |ix, _window: &mut Window, cx: &mut App| {
        if selection.borrow().is_empty()
            && let Some(url) = urls.get(ix)
        {
            cx.open_url(url);
        }
    });
    Selectable::new(sel, key, text, layout, interactive.into_any_element()).into_any_element()
}

/// A code block's text: plain selectable text, or linked when it holds a URL.
fn code_text(cx: &MdCx, k: usize, text: &str, links: &[(Range<usize>, String)], t: &Theme) -> AnyElement {
    if links.is_empty() {
        return selectable_text(cx.sel, (cx.scope, k), text.to_string(), None);
    }
    let runs = vec![run(text.len(), font(theme::MONO), t.text.into())];
    let id = ElementId::NamedInteger(SharedString::new_static("md-code-links"), (cx.scope * 10_000 + k) as u64);
    linked_text(cx.sel, (cx.scope, k), id, text.to_string(), runs, links, t)
}

/// Renders a parsed reply.
pub fn render(blocks: &[MdBlock], cx: &MdCx) -> AnyElement {
    render_sized(blocks, cx, PROSE_SIZE, PROSE_LINE)
}

/// Renders a parsed reply with its body set at `size` on `line`, for a
/// surface narrower than the conversation (the quick panel). Headings set
/// their own sizes and are left as they are.
pub fn render_sized(blocks: &[MdBlock], cx: &MdCx, size: f32, line: f32) -> AnyElement {
    let t = theme::calm();
    let mut n = 0usize;
    div()
        .flex()
        .flex_col()
        .gap(px((size * 0.7).round()))
        .font_family(theme::SERIF)
        .text_size(px(size))
        .line_height(px(line))
        .text_color(t.text)
        .children(blocks.iter().map(|b| render_block(b, &t, cx, &mut n, t.text.into())))
        .into_any_element()
}

fn next(n: &mut usize) -> usize {
    *n += 1;
    *n
}

fn render_block(b: &MdBlock, t: &Theme, cx: &MdCx, n: &mut usize, color: gpui::Hsla) -> AnyElement {
    match b {
        MdBlock::Para(inline) => {
            let k = next(n);
            div().child(inline_element(cx, k, inline, theme::SERIF, FontWeight::NORMAL, t, color)).into_any_element()
        }
        MdBlock::Heading(level, inline) => {
            let (size, line, top) = match level {
                1 => (24., 32., 6.),
                2 => (21., 29., 4.),
                3 => (19., 27., 2.),
                _ => (17., PROSE_LINE, 0.),
            };
            let k = next(n);
            div()
                .pt(px(top))
                .text_size(px(size))
                .line_height(px(line))
                .child(inline_element(cx, k, inline, theme::SERIF, FontWeight::MEDIUM, t, color))
                .into_any_element()
        }
        MdBlock::Code { lang, text, links } => {
            let k = next(n);
            let id = ElementId::NamedInteger(SharedString::new_static("md-code"), (cx.scope * 10_000 + k) as u64);
            let copy_id = ElementId::NamedInteger(SharedString::new_static("md-copy"), (cx.scope * 10_000 + k) as u64);
            div()
                .relative()
                .w_full()
                .bg(t.sunk)
                .rounded(px(10.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .h(px(30.))
                        .pl(px(14.))
                        .pr(px(4.))
                        .font_family(theme::SANS)
                        .text_size(px(12.))
                        .text_color(t.text3)
                        .child(div().flex_1().child(SharedString::from(lang.clone().unwrap_or_default())))
                        .child((cx.copy)(copy_id, text.clone())),
                )
                .child(
                    div()
                        .id(id)
                        .w_full()
                        .overflow_x_scroll()
                        .px(px(14.))
                        .pb(px(11.))
                        .font_family(theme::MONO)
                        .text_size(px(13.))
                        .line_height(px(21.))
                        .text_color(t.text)
                        .child(div().whitespace_nowrap().child(code_text(cx, k, text, links, t))),
                )
                .into_any_element()
        }
        MdBlock::Quote(blocks) => {
            let quoted: gpui::Hsla = t.text2.into();
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .border_l_2()
                .border_color(t.line_strong)
                .pl(px(14.))
                .text_color(t.text2)
                .children(blocks.iter().map(|b| render_block(b, t, cx, n, quoted)))
                .into_any_element()
        }
        MdBlock::List { start, items } => div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .children(items.iter().enumerate().map(|(i, item)| {
                let marker: SharedString = match start {
                    Some(s) => format!("{}.", s + i as u64).into(),
                    None => "\u{2022}".into(),
                };
                div()
                    .flex()
                    .child(div().flex_none().w(px(24.)).pl(px(4.)).text_color(t.text3).child(marker))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .children(item.iter().map(|b| render_block(b, t, cx, n, color))),
                    )
            }))
            .into_any_element(),
        MdBlock::Table { head, rows } => {
            let cell = |inline: &Inline, bold: bool, n: &mut usize| {
                let k = next(n);
                div().flex_1().min_w_0().px(px(10.)).py(px(6.)).child(inline_element(
                    cx,
                    k,
                    inline,
                    theme::SANS,
                    if bold { FontWeight::MEDIUM } else { FontWeight::NORMAL },
                    t,
                    color,
                ))
            };
            let mut table = div()
                .flex()
                .flex_col()
                .border_1()
                .border_color(t.line)
                .rounded(px(10.))
                .overflow_hidden()
                .font_family(theme::SANS)
                .text_size(px(14.))
                .line_height(px(21.));
            table = table.child(div().flex().bg(t.box_bg).border_b_1().border_color(t.line).children(head.iter().map(|c| cell(c, true, n))));
            for (i, row) in rows.iter().enumerate() {
                let mut r = div().flex().children(row.iter().map(|c| cell(c, false, n)));
                if i + 1 < rows.len() {
                    r = r.border_b_1().border_color(t.line);
                }
                table = table.child(r);
            }
            table.into_any_element()
        }
        MdBlock::Rule => div().h(px(1.)).my(px(6.)).bg(t.line).into_any_element(),
        MdBlock::Image { src, alt } => (cx.image)(src, alt),
    }
}

