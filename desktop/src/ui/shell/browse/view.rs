// The folder picker, drawn: a search field, one list under it, and the
// footer. The list's rows read the same in every mode (a folder's name, the
// characters that matched it marked, where it is said quietly, its branch if
// it is a checkout); only before anything is typed are there section labels.
// Every state that is not a list is one line, or a sentence with the way on.

use super::super::Shell;
use super::super::forms::sheet_with;
use super::super::overlay::button;
use super::super::sidebar::ico;
use super::plan::{self, Problem};
use super::{Browse, Mode, Purpose, Row, Source, search};
use crate::theme;
use gpui::{
    AnyElement, ClickEvent, Context, Div, FontWeight, HighlightStyle, IntoElement, KeyDownEvent, SharedString, Stateful, StyledText, div,
    prelude::*, px,
};
use std::ops::Range;

/// How tall the list is: room for about nine folders before it scrolls.
const LIST_H: f32 = 344.;

impl Shell {
    pub(in crate::ui::shell) fn render_browse(&self, b: &Browse, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, lede) = match b.purpose {
            Purpose::NewSession => ("Choose a folder", "The new session starts in this folder."),
            Purpose::AddProject => ("Add a project", "Claude sees its layout and path; files are read only when it needs them."),
        };
        sheet_with(620., title, Some(format!("on {}", b.machine_label)), lede, cx)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, w, cx| this.browse_key(ev, w, cx)))
            .child(self.search_field(b))
            .child(self.browse_list(b, cx))
            .child(self.browse_footer(b, cx))
    }

    /// The field, with a magnifier while it searches and a folder while it
    /// holds a path, so which of the two it is doing is never a guess.
    fn search_field(&self, b: &Browse) -> Div {
        let t = theme::calm();
        let path = search::is_path(&b.query);
        let busy = matches!(b.source, Source::Loading) && !path || matches!(b.mode(), Mode::Path(_) | Mode::PathWaiting) && b.typed_listing().is_none();
        div()
            .h(px(38.))
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(11.))
            .rounded(px(9.))
            .border_1()
            .border_color(t.line_strong)
            .bg(t.canvas)
            .child(ico(if path { "folder-simple" } else { "magnifying-glass" }, 15., t.text3))
            .child(div().flex_1().min_w_0().text_size(px(14.)).when(path, |d| d.font_family(theme::MONO).text_size(px(13.))).child(b.input.clone()))
            .when(busy, |d| d.child(ico("circle-notch", 14., t.text3)))
    }

    fn browse_list(&self, b: &Browse, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = theme::calm();
        let mut list = div()
            .id("browse-list")
            .track_scroll(&b.scroll)
            .h(px(LIST_H))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p(px(4.))
            .rounded(px(10.))
            .border_1()
            .border_color(t.line);
        let mode = b.mode();
        // A machine that does not answer cannot be searched or listed.
        if let Source::Failed(p) = &b.source
            && *p == Problem::Unreachable
        {
            return list.child(sentence(plan::explain(p, "", &b.machine_label, false)));
        }
        if let Mode::Path(q) = &mode
            && let Some(Err(p)) = b.typed_listing()
        {
            let shown = search::compact(&q.dir, b.home());
            return list.child(sentence(plan::explain(p, &shown, &b.machine_label, true)));
        }
        for (i, row) in b.rows.iter().enumerate() {
            if let Some(s) = row.section {
                list = list.child(section(s));
            }
            let held = b.purpose == Purpose::AddProject && row.path.trim_end_matches('/') == b.session_cwd.trim_end_matches('/');
            list = list.child(self.row(i, row, b.sel == Some(i), held, cx));
        }
        let note: Option<String> = match &mode {
            Mode::Empty if matches!(b.source, Source::Loading) => Some("Finding projects\u{2026}".into()),
            Mode::Empty if b.rows.is_empty() => Some("Type a folder's name, or a path starting with / or ~.".into()),
            Mode::Search if b.rows.is_empty() && matches!(b.source, Source::Loading) => Some("Searching\u{2026}".into()),
            Mode::Search if b.rows.is_empty() => {
                Some(format!("No folder matches \u{201c}{}\u{201d}. A path starting with / or ~ reaches the rest.", b.query.trim()))
            }
            Mode::PathWaiting => Some("Reading\u{2026}".into()),
            Mode::Path(_) if b.typed_listing().is_none() => Some("Reading\u{2026}".into()),
            Mode::Path(q) if b.rows.iter().all(|r| r.here) => {
                let at = plan::leaf(&q.dir);
                Some(if q.seg.is_empty() { format!("No folders in {at}.") } else { format!("Nothing in {at} matches \u{201c}{}\u{201d}.", q.seg) })
            }
            _ => None,
        };
        if let Some(n) = note {
            let alone = b.rows.is_empty();
            list = list.child(
                div()
                    .when(alone, |d| d.flex_1().justify_center())
                    .flex()
                    .items_center()
                    .px(px(10.))
                    .py(px(10.))
                    .text_size(px(13.))
                    .text_color(t.text3)
                    .child(n),
            );
        }
        list
    }

    fn row(&self, i: usize, row: &Row, on: bool, held: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = theme::calm();
        let tag: Option<AnyElement> = if held {
            Some(div().font_family(theme::SANS).child("in this session").into_any_element())
        } else if row.here {
            Some(div().font_family(theme::SANS).child("this folder").into_any_element())
        } else if !row.branch.is_empty() {
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .max_w(px(180.))
                    .child(ico("git-branch", 12., t.text3))
                    .child(div().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(row.branch.clone()))
                    .into_any_element(),
            )
        } else if row.repo {
            Some(div().child("git").into_any_element())
        } else {
            None
        };
        let strong = HighlightStyle { color: Some(t.text.into()), font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() };
        let marked = HighlightStyle { color: Some(t.text.into()), ..Default::default() };
        div()
            .id(SharedString::from(format!("browse-row-{i}")))
            .flex_none()
            .h(px(34.))
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(10.))
            .rounded(px(8.))
            .cursor_pointer()
            .when(on, |d| d.bg(t.sunk))
            .when(!on, |d| d.hover(|s| s.bg(theme::calm().hov)))
            .child(ico(if on { "folder-simple-fill" } else { "folder-simple" }, 16., if on { t.text2 } else { t.text3 }))
            .child(div().flex_none().text_size(px(13.5)).whitespace_nowrap().child(styled(&row.name, &row.name_hits, strong)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .font_family(theme::MONO)
                    .text_size(px(11.5))
                    .text_color(t.text3)
                    .child(styled(&row.place, &row.place_hits, marked)),
            )
            .children(tag.map(|g| div().flex_none().font_family(theme::MONO).text_size(px(11.5)).text_color(t.text3).child(g)))
            .on_click(cx.listener(move |this, ev: &ClickEvent, w, cx| this.browse_click(i, ev.click_count(), w, cx)))
    }

    fn browse_footer(&self, b: &Browse, cx: &mut Context<Self>) -> Div {
        let t = theme::calm();
        let chosen = b.chosen().map(|p| plan::leaf(&p));
        let already = b.already();
        let add = b.purpose == Purpose::AddProject;
        // With nothing highlighted the button names no folder: a name beside
        // an empty list would be one that is not on screen.
        let label = match &chosen {
            _ if already => "Already in this session".to_string(),
            Some(name) if add => format!("Add {name}"),
            Some(name) => format!("Start in {name}"),
            None if add => "Add".to_string(),
            None => "Start here".to_string(),
        };
        let enabled = chosen.is_some() && !already;
        let verb = if add { "add" } else { "start" };
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(12.))
                    .text_color(t.text3)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(format!("type to search \u{b7} \u{2191}\u{2193} move \u{b7} \u{21b5} {verb} \u{b7} tab complete \u{b7} esc close")),
            )
            .child(button("browse-cancel", "Cancel", false, true).on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.close_overlay(w, cx))))
            .child(button("browse-pick", label, true, enabled).on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                if enabled {
                    this.browse_pick(w, cx);
                }
            })))
    }
}

/// Text with the characters at `hits` (char indices) drawn in `style`.
fn styled(text: &str, hits: &[usize], style: HighlightStyle) -> StyledText {
    StyledText::new(text.to_string()).with_highlights(ranges(text, hits).into_iter().map(|r| (r, style)))
}

/// Char indices as byte ranges, neighbours merged.
fn ranges(text: &str, hits: &[usize]) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for (ci, (bi, ch)) in text.char_indices().enumerate() {
        if !hits.contains(&ci) {
            continue;
        }
        let r = bi..bi + ch.len_utf8();
        match out.last_mut() {
            Some(last) if last.end == r.start => last.end = r.end,
            _ => out.push(r),
        }
    }
    out
}

/// What went wrong, as one sentence in the middle of the list.
fn sentence(text: String) -> Div {
    let t = theme::calm();
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(10.))
        .px(px(24.))
        .child(ico("folder-simple", 22., t.text3))
        .child(div().text_size(px(14.)).text_color(t.text).text_center().child(text))
}

fn section(label: &'static str) -> Div {
    let t = theme::calm();
    div()
        .flex_none()
        .px(px(10.))
        .pt(px(8.))
        .pb(px(4.))
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.text3)
        .child(label)
}

#[cfg(test)]
mod tests {
    use super::ranges;

    #[test]
    fn hits_become_merged_byte_ranges() {
        assert_eq!(ranges("kunai", &[0, 1, 2]), [0..3]);
        assert_eq!(ranges("kunai-site", &[0, 6]), [0..1, 6..7]);
        // A wide character is one char and several bytes.
        assert_eq!(ranges("caf\u{e9}s", &[3, 4]), [3..6]);
        assert!(ranges("x", &[]).is_empty());
    }
}
