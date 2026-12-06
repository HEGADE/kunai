// The folder picker, drawn: a path bar you can click up through or type into,
// the folders as comfortable rows (a repository says so, quietly, with its
// branch), the codebases this machine's sessions worked in offered first, and
// one line for every state that is not a list: reading, empty, or a sentence
// with the way on.

use super::super::Shell;
use super::super::forms::sheet_with;
use super::super::overlay::button;
use super::super::sidebar::ico;
use super::plan::{self, Problem};
use super::{Browse, Purpose, Row};
use crate::theme;
use gpui::{AnyElement, ClickEvent, Context, Div, FontWeight, IntoElement, KeyDownEvent, SharedString, Stateful, div, prelude::*, px, rgb};

/// How tall the list is: room for about nine folders before it scrolls.
const LIST_H: f32 = 344.;
/// A row a step lighter than selected, on the dialog's white.
const HOVER: u32 = 0xf6f4f0;

impl Shell {
    pub(in crate::ui::shell) fn render_browse(&self, b: &Browse, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let (title, lede) = match b.purpose {
            Purpose::NewSession => ("Choose a folder", "The new session starts in this folder."),
            Purpose::AddProject => ("Add a project", "Claude sees its layout and path; files are read only when it needs them."),
        };
        let mut body = sheet_with(620., title, Some(format!("on {}", b.machine_label)), lede, cx)
            .track_focus(&b.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, w, cx| this.browse_key(ev, w, cx)))
            .child(self.path_bar(b, cx));
        if let Some(n) = &b.notice {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.5))
                    .text_color(t.text3)
                    .child(ico("info", 14., t.text3))
                    .child(n.clone()),
            );
        }
        body.child(self.browse_list(b, cx)).child(self.browse_footer(b, cx))
    }

    /// Up, then the path as parts you can click back to; or the field, while typing.
    fn path_bar(&self, b: &Browse, cx: &mut Context<Self>) -> Div {
        let t = theme::calm();
        let bar = div()
            .h(px(36.))
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(4.))
            .rounded(px(9.))
            .border_1()
            .border_color(if b.editor.is_some() { t.line_strong } else { t.line })
            .bg(t.canvas);
        let path = b.listing.as_ref().map(|l| l.path.clone()).unwrap_or_default();
        let can_up = b.listing.as_ref().is_some_and(|l| !l.parent.is_empty() && l.parent != l.path);
        let up = icon_button("browse-up", "arrow-up", can_up).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            if can_up {
                this.browse_up(cx);
            }
        }));
        if let Some(e) = &b.editor {
            return bar
                .child(up)
                .child(div().flex_1().min_w_0().font_family(theme::MONO).text_size(px(13.)).child(e.input.clone()))
                .child(div().pr(px(8.)).text_size(px(12.)).text_color(t.text3).child("Enter to go"));
        }
        if b.listing.is_none() {
            return bar
                .child(up)
                .child(div().flex_1().px(px(5.)).text_size(px(13.)).text_color(t.text3).child("Reading\u{2026}"))
                .child(div().px(px(8.)).child(ico("circle-notch", 14., t.text3)));
        }
        let mut crumbs = div().min_w_0().flex().items_center().overflow_hidden().font_family(theme::MONO).text_size(px(13.));
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        // A deep path keeps its root and its last few parts; the middle is
        // one "..." that opens the field, where the whole path is.
        let keep = 4;
        let mut acc = String::new();
        crumbs = crumbs.child(crumb("crumb-root".into(), "/".into(), "/".into(), parts.is_empty(), cx));
        for (i, part) in parts.iter().enumerate() {
            acc.push('/');
            acc.push_str(part);
            if parts.len() > keep + 1 && i == 0 {
                crumbs = crumbs.child(
                    div()
                        .id("crumb-more")
                        .px(px(5.))
                        .py(px(3.))
                        .rounded(px(6.))
                        .text_color(t.text3)
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::calm().sunk))
                        .child("\u{2026}")
                        .on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.browse_edit(None, w, cx))),
                );
            }
            if parts.len() > keep + 1 && i < parts.len() - keep {
                continue;
            }
            if i > 0 || parts.len() > keep + 1 {
                crumbs = crumbs.child(div().text_color(t.line_strong).child("/"));
            }
            crumbs = crumbs.child(crumb(format!("crumb-{i}"), part.to_string(), acc.clone(), i + 1 == parts.len(), cx));
        }
        let tail: AnyElement = if b.loading && b.listing.is_some() {
            div().px(px(8.)).child(ico("circle-notch", 14., t.text3)).into_any_element()
        } else {
            icon_button("browse-type", "pencil-simple", true)
                .on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.browse_edit(None, w, cx)))
                .into_any_element()
        };
        bar.child(up)
            .child(crumbs)
            .child(div().id("crumb-fill").flex_1().h_full().cursor_text().on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.browse_edit(None, w, cx))))
            .child(tail)
    }

    fn browse_list(&self, b: &Browse, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = theme::calm();
        let list = div()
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
        if let Some(f) = &b.failure {
            return list.child(self.failure_block(b, f, cx));
        }
        let Some(l) = &b.listing else {
            return list.child(skeleton());
        };
        let rows = b.rows();
        let recent = rows.iter().filter(|r| r.recent).count();
        let mut list = list;
        for (i, row) in rows.into_iter().enumerate() {
            if recent > 0 && i == 0 {
                list = list.child(section("Recent"));
            }
            if recent > 0 && i == recent {
                list = list.child(section(format!("In {}", plan::leaf(&l.path))));
            }
            list = list.child({
                let held = b.purpose == Purpose::AddProject && row.path.trim_end_matches('/') == b.session_cwd.trim_end_matches('/');
                self.row(i, row, b.sel == Some(i), held, cx)
            });
        }
        if !l.entries.iter().any(super::pickable) {
            if recent > 0 {
                list = list.child(section(format!("In {}", plan::leaf(&l.path))));
            }
            list = list.child(
                div()
                    .when(recent == 0, |d| d.flex_1().justify_center())
                    .flex()
                    .items_center()
                    .px(px(10.))
                    .py(px(10.))
                    .text_size(px(13.))
                    .text_color(t.text3)
                    .child(format!("No folders in {}.", plan::leaf(&l.path))),
            );
        }
        list
    }

    fn row(&self, i: usize, row: Row, on: bool, held: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = theme::calm();
        let tag: Option<AnyElement> = if held {
            Some(div().font_family(theme::SANS).child("in this session").into_any_element())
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
        // A recent codebase is somewhere else on the machine: say where.
        let place = row.recent.then(|| plan::parent(&row.path));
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
            .when(!on, |d| d.hover(|s| s.bg(rgb(HOVER))))
            .child(ico(if on { "folder-simple-fill" } else { "folder-simple" }, 16., if on { t.text2 } else { t.text3 }))
            .child(div().flex_none().text_size(px(13.5)).whitespace_nowrap().child(row.name))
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
                    .children(place),
            )
            .children(tag.map(|g| div().flex_none().font_family(theme::MONO).text_size(px(11.5)).text_color(t.text3).child(g)))
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                if ev.click_count() >= 2 {
                    this.browse_open_row(i, cx);
                } else {
                    this.browse_select(Some(i), cx);
                }
            }))
    }

    /// What went wrong in one sentence, and the ways on from it.
    fn failure_block(&self, b: &Browse, f: &super::Failure, cx: &mut Context<Self>) -> Div {
        let t = theme::calm();
        let mut ways = div().flex().gap(px(6.));
        if let Some(l) = &b.listing {
            let name = plan::leaf(&l.path);
            ways = ways.child(button("browse-back", format!("Back to {name}"), false, true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                if let Some(super::super::overlay::Overlay::Browse(b)) = this.overlay.as_mut() {
                    b.failure = None;
                }
                cx.notify();
            })));
        }
        if plan::retryable(&f.problem) {
            let path = f.path.clone();
            ways = ways.child(button("browse-retry", "Try again", false, true).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if path.is_empty() {
                    this.browse_to(String::new(), cx);
                } else {
                    this.browse_typed(path.clone(), cx);
                }
            })));
        } else {
            let up = plan::parent(&f.path);
            if !up.is_empty() && !up.starts_with('~') && b.listing.as_ref().is_none_or(|l| l.path != up) {
                ways = ways.child(button("browse-up-one", "Up one level", false, true).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.browse_to(up.clone(), cx))));
            }
        }
        if f.problem != Problem::Unreachable {
            ways = ways.child(button("browse-home", "Home folder", false, true).on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.browse_to(String::new(), cx))));
        }
        let detail = match &f.problem {
            Problem::Other(raw) => Some(raw.clone()),
            _ => None,
        };
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .px(px(24.))
            .child(ico("folder-simple", 22., t.text3))
            .child(div().text_size(px(14.)).text_color(t.text).text_center().child(f.sentence.clone()))
            .children(detail.map(|d| div().font_family(theme::MONO).text_size(px(11.5)).text_color(t.text3).text_center().child(d)))
            .child(ways)
    }

    fn browse_footer(&self, b: &Browse, cx: &mut Context<Self>) -> Div {
        let t = theme::calm();
        let chosen = b.chosen().map(|p| plan::leaf(&p)).unwrap_or_default();
        let already = b.already();
        // While nothing can be added (a listing failed, or is still coming), the
        // button names no folder: "Add empty" beside an error named one that was
        // not on screen.
        let label = if already {
            "Already in this session".to_string()
        } else if b.failure.is_some() || b.listing.is_none() || chosen.is_empty() {
            if b.purpose == Purpose::AddProject { "Add".to_string() } else { "Start here".to_string() }
        } else if b.purpose == Purpose::AddProject {
            format!("Add {chosen}")
        } else {
            format!("Start in {chosen}")
        };
        let enabled = b.listing.is_some() && b.failure.is_none() && !already;
        let add = if cfg!(target_os = "macos") { "\u{2318}\u{21b5}" } else { "Ctrl+\u{21b5}" };
        let verb = if b.purpose == Purpose::AddProject { "add" } else { "choose" };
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
                    .child(format!("\u{2191}\u{2193} move \u{b7} \u{21b5} open \u{b7} \u{232b} up \u{b7} {add} {verb}")),
            )
            .child(button("browse-cancel", "Cancel", false, true).on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.close_overlay(w, cx))))
            .child(button("browse-pick", label, true, enabled).on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                if enabled {
                    this.browse_pick(w, cx);
                }
            })))
    }
}

/// One part of the path: a step back up, or (the last) where you are.
fn crumb(id: String, label: String, go: String, here: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let t = theme::calm();
    div()
        .id(SharedString::from(id))
        .flex_none()
        .px(px(5.))
        .py(px(3.))
        .rounded(px(6.))
        .whitespace_nowrap()
        .when(here, |d| d.text_color(t.text).font_weight(FontWeight::MEDIUM))
        .when(!here, |d| d.text_color(t.text2).cursor_pointer().hover(|s| s.bg(theme::calm().sunk)))
        .child(label)
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            if !here {
                this.browse_to(go.clone(), cx);
            }
        }))
}

fn icon_button(id: &'static str, icon: &'static str, enabled: bool) -> Stateful<Div> {
    let t = theme::calm();
    div()
        .id(id)
        .flex_none()
        .size(px(28.))
        .rounded(px(7.))
        .flex()
        .items_center()
        .justify_center()
        .when(enabled, |d| d.cursor_pointer().hover(|s| s.bg(theme::calm().sunk)).active(|s| s.opacity(crate::ui::motion::press::DIM)))
        .child(ico(icon, 15., if enabled { t.text2 } else { t.line_strong }))
}

fn section(label: impl Into<SharedString>) -> Div {
    let t = theme::calm();
    div()
        .flex_none()
        .px(px(10.))
        .pt(px(8.))
        .pb(px(4.))
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.text3)
        .child(label.into())
}

/// While the first listing is on its way: the shape of a list, not an empty box.
fn skeleton() -> Div {
    let t = theme::calm();
    let mut d = div().flex().flex_col();
    for (i, w) in [132., 188., 96., 160., 118., 174., 104., 146.].into_iter().enumerate() {
        d = d.child(
            div()
                .h(px(34.))
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(10.))
                .opacity(1. - i as f32 * 0.09)
                .child(div().size(px(16.)).rounded(px(4.)).bg(t.sunk))
                .child(div().w(px(w)).h(px(10.)).rounded(px(5.)).bg(t.sunk)),
        );
    }
    d
}
