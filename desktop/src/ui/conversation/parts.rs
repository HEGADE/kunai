// The pieces of a conversation that hold no state: the user's bubble, the
// avatar, step rows, the file card, the live line, the agents card. Sizes and
// colours are the mockup's (conv.css, comp-final.css).

use super::spinner::Spinner;
use crate::assets::icon;
use crate::model::{AgentRun, DiffKind, FileDiff, Step, StepKind, UserMessage};
use crate::theme::{self, Theme};
use gpui::{AnyElement, FontWeight, IntoElement, ParentElement, Rgba, SharedString, Styled, div, prelude::*, px, rgb, svg};

// Colours the mockup uses that are not shared tokens.
pub const DEL_BG: u32 = 0xf8ebe6;
pub const DEL_T: u32 = 0x8e3420;
pub const OK_BG: u32 = 0xebf3ea;
pub const OK_T: u32 = 0x2c6a3c;
pub const AGENTS_LINE: u32 = 0xe6e2d9;
pub const AGENT_ROW: u32 = 0xfaf8f4;
pub const ACC_RING: u32 = 0xf1d9cf;
pub const QUEUED_LINE: u32 = 0xd8d2c5;

/// Width of the avatar column plus its gap: replies, the live line and the
/// agents card all start here.
pub const GUTTER: f32 = 28. + 14.;

pub fn ic(name: &str, size: f32, color: Rgba) -> gpui::Svg {
    svg().path(icon(name)).flex_none().size(px(size)).text_color(color)
}

/// m:ss, or h:mm:ss past an hour.
pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

pub fn user_bubble(msg: &UserMessage, t: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .items_end()
        .gap(px(6.))
        .child(
            div()
                .max_w(px(560.))
                .bg(t.me_bg)
                .rounded(px(16.))
                .px(px(16.))
                .py(px(11.))
                .text_size(px(15.))
                .line_height(px(24.))
                .child(SharedString::from(msg.text.clone())),
        )
        .when(!msg.attachments.is_empty(), |d| {
            d.child(div().flex().flex_wrap().justify_end().gap(px(6.)).children(msg.attachments.iter().map(|a| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(26.))
                    .px(px(9.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(t.line)
                    .text_size(px(12.5))
                    .font_family(theme::MONO)
                    .text_color(t.text2)
                    .child(ic("paperclip", 14., t.text3))
                    .child(SharedString::from(a.clone()))
            })))
        })
        .into_any_element()
}

/// The clay circle beside a reply (the final kunai mark comes later).
pub fn avatar(t: &Theme) -> AnyElement {
    div()
        .flex_none()
        .size(px(28.))
        .rounded_full()
        .bg(t.accent)
        .flex()
        .items_center()
        .justify_center()
        .child(ic("sparkle-fill", 16., rgb(0xffffff)))
        .into_any_element()
}

pub fn step_icon(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Read => "file-text",
        StepKind::Run => "terminal-window",
        StepKind::Edit => "pencil-simple-line",
        StepKind::Check => "check-circle",
        StepKind::Other => "lightning",
    }
}

/// The overlapping icon stack on a folded step group: one per kind, in order.
pub fn icon_stack(steps: &[Step], t: &Theme) -> AnyElement {
    let mut kinds: Vec<StepKind> = Vec::new();
    for s in steps {
        if !kinds.contains(&s.kind) {
            kinds.push(s.kind);
        }
    }
    kinds.truncate(3);
    div()
        .flex()
        .children(kinds.into_iter().enumerate().map(|(i, k)| {
            div()
                .size(px(22.))
                .rounded(px(6.))
                .bg(t.canvas)
                .border_1()
                .border_color(t.line)
                .flex()
                .items_center()
                .justify_center()
                .when(i > 0, |d| d.ml(px(-5.)))
                .child(ic(step_icon(k), 14., t.text2))
        }))
        .into_any_element()
}

pub fn step_row(s: &Step, t: &Theme) -> AnyElement {
    let green = s.ok == Some(true);
    let red = s.ok == Some(false);
    div()
        .flex()
        .items_center()
        .gap(px(9.))
        .h(px(30.))
        .text_size(px(13.5))
        .text_color(t.text2)
        .child(ic(step_icon(s.kind), 16., t.text3))
        .child(div().flex_none().child(SharedString::from(s.verb.clone())))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .font_family(theme::MONO)
                .text_size(px(12.5))
                .text_color(t.text)
                .child(SharedString::from(s.target.clone())),
        )
        .when_some(s.note.clone(), |d, note| {
            d.child(
                div()
                    .flex_none()
                    .pl(px(8.))
                    .text_size(px(12.5))
                    .text_color(if green {
                        t.ok
                    } else if red {
                        t.del
                    } else {
                        t.text3
                    })
                    .child(SharedString::from(note)),
            )
        })
        .into_any_element()
}

pub fn file_header(diff: &FileDiff, t: &Theme) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .h(px(40.))
        .pl(px(14.))
        .pr(px(6.))
        .bg(t.box_bg)
        .border_b_1()
        .border_color(t.line)
        .text_size(px(13.))
        .text_color(t.text2)
        .child(ic("pencil-simple-line", 16., t.text2))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .font_family(theme::MONO)
                .text_size(px(12.5))
                .text_color(t.text)
                .child(SharedString::from(diff.path.clone())),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .gap(px(4.))
                .text_size(px(12.5))
                .child(div().text_color(t.ok).font_weight(FontWeight::MEDIUM).child(format!("+{}", diff.added)))
                .child(div().text_color(t.del).child(format!("\u{2212}{}", diff.removed))),
        )
}

pub fn diff_body(diff: &FileDiff, t: &Theme) -> AnyElement {
    div()
        .py(px(6.))
        .font_family(theme::MONO)
        .text_size(px(12.5))
        .line_height(px(22.5))
        .children(diff.lines.iter().map(|l| {
            let (bg, fg, mark) = match l.kind {
                DiffKind::Removed => (Some(rgb(DEL_BG)), rgb(DEL_T), "\u{2212}"),
                DiffKind::Added => (Some(rgb(OK_BG)), rgb(OK_T), "+"),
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
        .into_any_element()
}

pub fn live_line(label: &str, elapsed_ms: u64, t: &Theme) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .text_size(px(14.))
        .text_color(t.text2)
        .child(Spinner::new("live-spin", t.run_soft, t.run))
        .child(SharedString::from(label.to_string()))
        .child(div().text_size(px(13.)).text_color(t.text3).child(clock(elapsed_ms)))
        .into_any_element()
}

pub fn agents_card(agents: &[AgentRun], extra_ms: u64, t: &Theme) -> AnyElement {
    let running = agents.iter().filter(|a| a.running).count();
    let title = match running {
        0 => format!("{} agent{} finished", agents.len(), if agents.len() == 1 { "" } else { "s" }),
        1 => "1 agent working".to_string(),
        n => format!("{n} agents working"),
    };
    div()
        .border_1()
        .border_color(rgb(AGENTS_LINE))
        .rounded(px(16.))
        .bg(t.box_bg)
        .p(px(6.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(9.))
                .px(px(10.))
                .py(px(8.))
                .text_size(px(13.5))
                .text_color(t.text3)
                .when(running > 0, |d| d.child(Spinner::new("agents-spin", rgb(ACC_RING), t.accent)))
                .when(running == 0, |d| d.child(ic("check-circle", 14., t.ok)))
                .child(div().text_color(t.text).font_weight(FontWeight::MEDIUM).child(title))
                .child("for this turn"),
        )
        .children(agents.iter().map(|a| {
            let ms = if a.running { a.elapsed_ms + extra_ms } else { a.elapsed_ms };
            div()
                .mt(px(4.))
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(10.))
                .py(px(9.))
                .rounded(px(10.))
                .bg(rgb(AGENT_ROW))
                .child(ic("robot", 16., t.accent))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(13.5))
                                .line_height(px(17.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.text)
                                .child(SharedString::from(a.title.clone())),
                        )
                        .child(
                            div()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .font_family(theme::MONO)
                                .text_size(px(12.))
                                .line_height(px(19.))
                                .text_color(t.text3)
                                .child(SharedString::from(a.activity.clone())),
                        ),
                )
                .child(div().flex_none().text_size(px(12.5)).text_color(t.text3).child(clock(ms)))
        }))
        .into_any_element()
}
