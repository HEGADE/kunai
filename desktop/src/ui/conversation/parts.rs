// The pieces of a conversation that hold no state: the user's bubble, the
// avatar, step rows, the file card, the live line, the agents card. Sizes and
// colours are the mockup's (conv.css, comp-final.css).

use super::markdown::selectable_text;
use super::select::SelHandle;
use super::spinner::Spinner;
use crate::assets::icon;
use crate::model::{AgentRun, Divider, FileChip, FileDiff, LiveActivity, Step, StepKind, UserMessage};
use crate::theme::{self, Theme};
use gpui::{AnyElement, FontWeight, IntoElement, ParentElement, Rgba, SharedString, Styled, div, prelude::*, px, rgb, svg};

// Colours the mockup uses that are not shared tokens.
pub const DEL_BG: u32 = 0xf8ebe6;
pub const DEL_T: u32 = 0x8e3420;
pub const OK_BG: u32 = 0xebf3ea;
pub const OK_T: u32 = 0x2c6a3c;
pub const AGENTS_LINE: u32 = 0xe6e2d9;
pub const AGENT_ROW: u32 = 0xfaf8f4;
/// An agent row under the pointer: it opens the agent's trace.
pub const AGENT_ROW_HOVER: u32 = 0xf2efe9;
pub const ACC_RING: u32 = 0xf1d9cf;
pub const QUEUED_LINE: u32 = 0xd8d2c5;

/// Width of the avatar column plus its gap: replies, the live line and the
/// agents card all start here.
pub const GUTTER: f32 = 28. + 14.;

pub fn ic(name: &str, size: f32, color: Rgba) -> gpui::Svg {
    svg().path(icon(name)).flex_none().size(px(size)).text_color(color)
}

/// An icon that answers a click: when it becomes the check mark (Copy just
/// copied), the check pops in from small rather than swapping silently, so the
/// eye catches that the click landed. Any other icon draws as usual. The
/// animation is keyed inside its button, so each copy replays it.
pub fn ic_answer(name: &'static str, size: f32, color: Rgba) -> AnyElement {
    use crate::ui::motion;
    use gpui::{AnimationExt as _, Transformation, size as gsize};
    if name != "check" {
        return ic(name, size, color).into_any_element();
    }
    ic(name, size, color)
        .with_animation("answer", motion::arrive(motion::QUICK), |svg, p| {
            // From 55% to full, ending exactly at rest.
            let s = motion::lerp(0.55, 1., p);
            svg.with_transformation(Transformation::scale(gsize(s, s)))
        })
        .into_any_element()
}

/// m:ss, or h:mm:ss past an hour.
pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

pub fn user_bubble(msg: &UserMessage, sel: &SelHandle, row: usize, t: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .items_end()
        .gap(px(6.))
        .when(!msg.attachments.is_empty(), |d| {
            d.child(div().flex().flex_wrap().justify_end().gap(px(6.)).children(msg.attachments.iter().map(|a| file_chip(a, t))))
        })
        .when(!msg.text.trim().is_empty(), |d| {
            d.child(
                div()
                    .max_w(px(560.))
                    .bg(t.me_bg)
                    .rounded(px(16.))
                    .px(px(16.))
                    .py(px(11.))
                    .text_size(px(15.))
                    .line_height(px(24.))
                    .child(selectable_text(sel, (row, 0), msg.text.clone(), None)),
            )
        })
        .into_any_element()
}

/// What rode along with a message (the web's FileChips): metadata only, the
/// bytes went to the model and are never served back.
pub fn file_chip(f: &FileChip, t: &Theme) -> AnyElement {
    let kind = f.kind();
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(28.))
        .pl(px(8.))
        .pr(px(9.))
        .max_w(px(280.))
        .rounded(px(8.))
        .border_1()
        .border_color(t.line)
        .bg(t.box_bg)
        .text_size(px(12.5))
        .text_color(t.text2)
        .child(ic(if f.is_image() { "image" } else { "file" }, 14., t.text3))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .font_family(theme::MONO)
                .child(SharedString::from(f.name.clone())),
        )
        .when(!kind.is_empty(), |d| {
            d.child(
                div()
                    .flex_none()
                    .px(px(5.))
                    .rounded(px(4.))
                    .bg(t.sunk)
                    .text_size(px(10.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text3)
                    .child(kind),
            )
        })
        .into_any_element()
}

/// A boundary between turns: a hairline with a label in the middle (a
/// compaction, a loop's lap).
pub fn rule(label: SharedString, detail: Option<SharedString>, t: &Theme) -> AnyElement {
    let line = || div().flex_1().h(px(1.)).bg(t.line);
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .py(px(4.))
        .child(line())
        .child(
            div()
                .flex()
                .gap(px(8.))
                .font_family(theme::MONO)
                .text_size(px(11.5))
                .text_color(t.text3)
                .child(label)
                .when_some(detail, |d, n| d.child(div().text_color(t.text2).child(n))),
        )
        .child(line())
        .into_any_element()
}

/// A divider as the web draws it: CompactDivider, LoopCard, ProjectCard.
pub fn divider(d: &Divider, t: &Theme) -> AnyElement {
    match d {
        Divider::Compact { pre, post, auto } => {
            let label = if *auto { "Auto-compacted" } else { "Compacted" };
            let shrank = *pre > 0 && *post > 0 && post < pre;
            let nums = shrank.then(|| {
                SharedString::from(format!("{} \u{2192} {}", crate::api::chat::format_context(*pre), crate::api::chat::format_context(*post)))
            });
            rule(label.into(), nums, t)
        }
        Divider::LoopLap(n) => rule(format!("#{n}").into(), None, t),
        Divider::LoopStarted { prompt, facts } => card(
            "Loop started",
            None,
            vec![
                div().text_size(px(14.)).line_height(px(21.)).text_color(t.text).child(SharedString::from(prompt.clone())).into_any_element(),
                div().font_family(theme::MONO).text_size(px(12.)).text_color(t.text2).child(SharedString::from(facts.clone())).into_any_element(),
                div()
                    .text_size(px(12.5))
                    .line_height(px(18.))
                    .text_color(t.text3)
                    .child("Claude re-reads the task each time a turn ends, and accepts its own file edits until the loop stops. It keeps running if you close the app.")
                    .into_any_element(),
            ],
            t,
        ),
        Divider::LoopEnded { title, ran, reason } => card(
            title,
            Some(ran.clone()),
            if reason.is_empty() {
                vec![]
            } else {
                vec![div().text_size(px(13.)).text_color(t.text2).child(SharedString::from(format!("{reason}."))).into_any_element()]
            },
            t,
        ),
        Divider::Project { name, path } => card(
            "Project added",
            None,
            vec![
                div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(t.text).child(SharedString::from(name.clone())).into_any_element(),
                div().font_family(theme::MONO).text_size(px(12.)).text_color(t.text3).child(SharedString::from(path.clone())).into_any_element(),
            ],
            t,
        ),
    }
}

fn card(eyebrow: &str, right: Option<String>, body: Vec<AnyElement>, t: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .px(px(14.))
        .py(px(11.))
        .rounded(px(12.))
        .border_1()
        .border_color(t.line)
        .bg(t.box_bg)
        .child(
            div()
                .flex()
                .items_center()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text3)
                .child(div().flex_1().child(SharedString::from(eyebrow.to_string())))
                .when_some(right, |d, r| d.child(div().font_family(theme::MONO).font_weight(FontWeight::NORMAL).child(SharedString::from(r)))),
        )
        .children(body)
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

pub fn step_row(s: &Step, open: bool, t: &Theme) -> gpui::Div {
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
        .child(ic(if open { "caret-down" } else { "caret-right" }, 13., t.text3))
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

/// The line under the reply while a turn runs: the call happening now (or
/// just answered, with a tick), how many came before, and the turn's clock.
pub fn live_line(live: &LiveActivity, elapsed_ms: u64, t: &Theme) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .text_size(px(14.))
        .text_color(t.text2)
        .child(Spinner::new("live-spin", t.run_soft, t.run))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .when(live.settled, |d| d.text_color(t.text3))
                .child(SharedString::from(live.label.clone())),
        )
        .when(live.settled, |d| d.child(ic("check", 13., t.text3)))
        .when(live.done > 0, |d| {
            d.child(div().flex_none().font_family(theme::MONO).text_size(px(12.)).text_color(t.text3).child(format!("{} done", live.done)))
        })
        .child(div().flex_none().text_size(px(13.)).text_color(t.text3).child(clock(elapsed_ms)))
        .into_any_element()
}

/// Each row opens that agent's trace through `open`, given the Agent call that
/// started it.
pub fn agents_card(
    agents: &[AgentRun],
    extra_ms: u64,
    t: &Theme,
    open: impl Fn(crate::model::Id) -> Box<dyn Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App)>,
) -> AnyElement {
    // Agents and background commands are counted apart: the CLI reports both
    // as tasks, and "3 agents working" for one agent and two shell commands
    // overstated what was going on.
    let running = agents.iter().filter(|a| a.running).count();
    let count = |cmd: bool, live: bool| agents.iter().filter(|a| a.command == cmd && (!live || a.running)).count();
    let plural = |n: usize, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
    let (na, nc) = if running > 0 { (count(false, true), count(true, true)) } else { (count(false, false), count(true, false)) };
    let what = match (na, nc) {
        (a, 0) => plural(a, "agent", "agents"),
        (0, c) => plural(c, "command", "commands"),
        (a, c) => format!("{} \u{b7} {}", plural(a, "agent", "agents"), plural(c, "command", "commands")),
    };
    let title = if running > 0 {
        if na > 0 && nc == 0 { format!("{what} working") } else { format!("{what} running") }
    } else {
        format!("{what} finished")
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
            let on_click = open(a.tool_use_id.clone());
            div()
                .id(SharedString::from(format!("agent-{}", a.id)))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(AGENT_ROW_HOVER)))
                .on_click(move |e, w, cx| on_click(e, w, cx))
                .mt(px(4.))
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(10.))
                .py(px(9.))
                .rounded(px(10.))
                .bg(rgb(AGENT_ROW))
                .child(ic(if a.command { "terminal-window" } else { "robot" }, 16., t.accent))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            // One line, whatever the title is: a command handed in
                            // as its own title ran to six lines and took the card over.
                            div()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(13.5))
                                .line_height(px(17.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.text)
                                .when(a.command, |d| d.font_family(theme::MONO).text_size(px(12.5)))
                                .child(SharedString::from(a.title.lines().next().unwrap_or("").trim().to_string())),
                        )
                        .child(
                            div()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .font_family(theme::MONO)
                                .text_size(px(12.))
                                .line_height(px(24.))
                                .text_color(t.text3)
                                .child(SharedString::from(a.activity.lines().next().unwrap_or("").trim().to_string())),
                        ),
                )
                .child(div().flex_none().text_size(px(12.5)).text_color(t.text3).child(clock(ms)))
        }))
        .into_any_element()
}
