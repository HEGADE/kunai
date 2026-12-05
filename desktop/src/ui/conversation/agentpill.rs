// The agents and background commands a session is running, as one small pill
// on the canvas just above the composer.
//
// At rest it is a stack of numbered circles and one line saying what is going
// on ("3 agents working", "1 agent · 2 commands running") beside the longest
// clock. With the pointer over it, it spreads into a pill per agent or
// command, each named and timed, each opening that agent's trace when
// clicked; whatever does not fit the composer's width gathers into a final
// "+N". It replaced a card that took a row per agent to say the same thing
// and called a background agent part of "this turn", which it outlives.
//
// The spread is the top bar's (shell/actions.rs): one spring from rest to
// spread, every position and width interpolated along it. Each circle in the
// stack IS the left end of its spread pill, clipped to the circle, so
// spreading reads as the circles sliding apart and opening up rather than one
// thing swapping for another. Everything is placed absolutely inside a fixed
// 28px row, so spreading never moves the conversation or the composer.

use super::parts::{clock, ic};
use super::spinner::Spinner;
use crate::model::{AgentRun, Id};
use crate::theme;
use crate::ui::motion::{self, lerp};
use crate::ui::tip::Tip;
use gpui::{
    AnimationExt, AnyElement, App, ClickEvent, Context, ElementId, FontWeight, IntoElement, Rgba, SharedString, SpringAnimation,
    TextRun, Window, canvas, div, prelude::*, px, rgb,
};

/// The row the pill occupies, reserved while it is shown.
pub const ROW: f32 = 28.;
/// Where the pill starts, in from the composer box's left edge: level with the
/// start of the composer's text, a hair before it as the design has it.
pub const INSET: f32 = 18.;

/// A numbered circle, its ring included, and how far along the next one sits:
/// 5px of overlap, which the ring keeps legible.
const DOT: f32 = 20.;
const STEP: f32 = 15.;
/// A slot around a circle: the circle plus a 1px border that only shows once
/// the slot is a pill of its own.
const SLOT: f32 = DOT + 2.;
/// The stack's inset from the pill's edge, all round.
const EDGE: f32 = 3.;
/// Circles at rest before the rest gather into "+N".
const REST_MAX: usize = 4;
/// The widest a name gets in a spread pill before it ends in an ellipsis.
const NAME_MAX: f32 = 160.;
/// Space between spread pills: the top bar's hairline, grown for pills.
const GAP: f32 = 6.;
/// Inside a spread pill: left pad, status glyph and its gap, the gap after the
/// circle, before the clock, and the right pad.
const PAD_L: f32 = 7.;
const GLYPH: f32 = 14.;
const GLYPH_GAP: f32 = 6.;
const NAME_GAP: f32 = 7.;
const CLOCK_GAP: f32 = 8.;
const PAD_R: f32 = 11.;
/// Text sizes: names, the summary, the clocks and a circle's number.
const NAME_SIZE: f32 = 13.;
const MONO_SIZE: f32 = 12.;
const NUM_SIZE: f32 = 11.;
/// A running item's circle: clay on a clay tint. A finished one is grey.
const RUN_FILL: u32 = 0xf6e3d8;
/// The spinner's resting ring, the clay tint one step deeper.
const SPIN_RING: u32 = 0xf1d9cf;

/// What the pill says at rest. Agents and background commands are counted
/// apart: the CLI reports both as tasks, and "3 agents working" for one agent
/// and two shell commands overstated what was going on. While anything runs
/// only the running ones are counted; once nothing does, all of them are.
/// Never "for this turn": a background agent outlives its turn.
pub fn summary(agents: &[AgentRun]) -> String {
    let running = agents.iter().any(|a| a.running);
    let count = |cmd: bool| agents.iter().filter(|a| a.command == cmd && (!running || a.running)).count();
    let plural = |n: usize, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
    let (na, nc) = (count(false), count(true));
    let what = match (na, nc) {
        (a, 0) => plural(a, "agent", "agents"),
        (0, c) => plural(c, "command", "commands"),
        (a, c) => format!("{} \u{b7} {}", plural(a, "agent", "agents"), plural(c, "command", "commands")),
    };
    if !running {
        format!("{what} finished")
    } else if nc == 0 {
        format!("{what} working")
    } else {
        format!("{what} running")
    }
}

/// How many spread pills fit in `avail`, given each one's width and the width
/// of a "+N" pill for N left over. Pills are taken in order; when some do not
/// fit, room is kept for the "+N" that stands in for them.
pub fn fit(widths: &[f32], plus_w: impl Fn(usize) -> f32, avail: f32) -> usize {
    let n = widths.len();
    let mut used = 0.;
    for (i, w) in widths.iter().enumerate() {
        let end = used + w;
        let rest = n - i - 1;
        let need = if rest == 0 { end } else { end + GAP + plus_w(rest) };
        if need > avail {
            return i;
        }
        used = end + GAP;
    }
    n
}

/// One agent or command, measured.
struct Item {
    key: SharedString,
    n: usize,
    name: SharedString,
    command: bool,
    running: bool,
    clock: SharedString,
    activity: SharedString,
    tool_use_id: Id,
    name_w: f32,
    /// Its width spread.
    w: f32,
}

/// Where everything sits at rest and spread.
struct Layout {
    /// Per item: x at rest and spread, and whether it shows in each.
    rest: Vec<(f32, bool)>,
    spread: Vec<(f32, bool)>,
    /// The "+N" at rest and spread: x, width, label.
    plus_rest: Option<(f32, SharedString)>,
    plus_spread: Option<(f32, f32, SharedString)>,
    summary_x: f32,
    clock_x: f32,
    rest_w: f32,
    spread_w: f32,
}

fn layout(items: &[Item], summary_w: f32, clock_w: f32, plus_w: &dyn Fn(usize) -> f32, avail: f32) -> Layout {
    let n = items.len();
    let shown = if n > REST_MAX { REST_MAX } else { n };
    let plus_at = EDGE + shown as f32 * STEP;
    let rest: Vec<(f32, bool)> = (0..n).map(|i| if i < shown { (EDGE + i as f32 * STEP, true) } else { (plus_at, false) }).collect();
    let plus_rest = (n > shown).then(|| (plus_at, SharedString::from(format!("+{}", n - shown))));
    let slots = shown + usize::from(n > shown);
    let stack_w = SLOT + slots.saturating_sub(1) as f32 * STEP;
    let summary_x = EDGE + stack_w + 6.;
    let clock_x = summary_x + summary_w + 8.;
    let rest_w = clock_x + clock_w + 12.;

    let widths: Vec<f32> = items.iter().map(|i| i.w).collect();
    let m = fit(&widths, plus_w, avail);
    let mut x = 0.;
    let mut xs = Vec::with_capacity(n);
    for w in &widths[..m] {
        xs.push(x);
        x += w + GAP;
    }
    let plus_spread = (m < n).then(|| (x, plus_w(n - m), SharedString::from(format!("+{}", n - m))));
    let spread: Vec<(f32, bool)> = (0..n).map(|i| if i < m { (xs[i], true) } else { (x, false) }).collect();
    let spread_w = match &plus_spread {
        Some((px_, w, _)) => px_ + w,
        None => x - GAP,
    };
    Layout { rest, spread, plus_rest, plus_spread, summary_x, clock_x, rest_w, spread_w }
}

/// The width `text` sets at `size` in `family`, rounded up.
fn text_w(window: &Window, text: &SharedString, family: &'static str, size: f32) -> f32 {
    let run = TextRun {
        len: text.len(),
        font: gpui::font(family),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(window.text_system().shape_line(text.clone(), px(size), &[run], None).width).ceil() + 1.
}

/// The first line of `s`, trimmed: a command handed in as its own title can
/// run to several lines.
fn first_line(s: &str) -> String {
    s.lines().next().unwrap_or("").trim().to_string()
}

fn mix(a: Rgba, b: Rgba, p: f32) -> Rgba {
    Rgba { r: lerp(a.r, b.r, p), g: lerp(a.g, b.g, p), b: lerp(a.b, b.b, p), a: lerp(a.a, b.a, p) }
}

fn fade(c: Rgba, a: f32) -> Rgba {
    Rgba { a: c.a * a, ..c }
}

/// The pill, for `agents` (never empty). `extra_ms` is how long ago the
/// clocks were read, `spread` whether the pointer is over it, `avail` the room
/// it may spread into. `hover` hears the pointer arrive and leave; `open`
/// makes the click that opens an agent's trace, given its Agent call.
#[allow(clippy::too_many_arguments)]
pub fn agent_pill(
    agents: &[AgentRun],
    extra_ms: u64,
    spread: bool,
    avail: f32,
    window: &Window,
    hover: impl Fn(&bool, &mut Window, &mut App) + 'static,
    open: impl Fn(Id) -> Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
) -> AnyElement {
    let t = theme::calm();
    let ms_of = |a: &AgentRun| if a.running { a.elapsed_ms + extra_ms } else { a.elapsed_ms };
    let items: Vec<Item> = agents
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let title = first_line(&a.title);
            let name: SharedString = if !title.is_empty() {
                title.into()
            } else if a.command {
                "Command".into()
            } else {
                "Agent".into()
            };
            let (family, size) = if a.command { (theme::MONO, MONO_SIZE) } else { (theme::SANS, NAME_SIZE) };
            let name_w = text_w(window, &name, family, size).min(NAME_MAX);
            let clock: SharedString = clock(ms_of(a)).into();
            let clock_w = text_w(window, &clock, theme::MONO, MONO_SIZE);
            let w = 2. + PAD_L + GLYPH + GLYPH_GAP + DOT + NAME_GAP + name_w + CLOCK_GAP + clock_w + PAD_R;
            Item {
                key: a.id.to_string().into(),
                n: i + 1,
                name,
                command: a.command,
                running: a.running,
                clock,
                activity: first_line(&a.activity).into(),
                tool_use_id: a.tool_use_id.clone(),
                name_w,
                w,
            }
        })
        .collect();

    // The clock at rest is the longest running one's, or the longest of all
    // once nothing runs.
    let any_running = agents.iter().any(|a| a.running);
    let longest = agents.iter().filter(|a| a.running || !any_running).map(ms_of).max().unwrap_or(0);
    let said: SharedString = summary(agents).into();
    let long_clock: SharedString = clock(longest).into();
    let summary_w = text_w(window, &said, theme::SANS, NAME_SIZE);
    let clock_w = text_w(window, &long_clock, theme::MONO, MONO_SIZE);
    let plus_label_w = |k: usize| text_w(window, &SharedString::from(format!("+{k}")), theme::SANS, NAME_SIZE);
    let plus_w = move |k: usize| 2. + 11. + plus_label_w(k) + 11.;
    let lay = layout(&items, summary_w, clock_w, &plus_w, avail);

    let clicks: Vec<Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>> = items.iter().map(|i| open(i.tool_use_id.clone())).collect();
    let target = if spread { 1. } else { 0. };
    div()
        .id("agent-pill")
        .absolute()
        .left(px(INSET))
        .top_0()
        .h(px(ROW))
        .on_hover(hover)
        .with_spring("agent-pill-spread", SpringAnimation::new(motion::spring::TOGGLE).to(target), move |d, p| {
            let p = p.clamp(0., 1.);
            let rest = 1. - p;
            let mut d = d.w(px(lerp(lay.rest_w, lay.spread_w, p)));
            // The resting pill's chrome dissolves as the circles become pills.
            d = d.child(
                div().absolute().top_0().left_0().size_full().rounded_full().border_1().border_color(fade(t.line, rest)).bg(fade(t.box_bg, rest)),
            );
            if rest > 0.001 {
                d = d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left(px(lay.summary_x))
                        .h(px(ROW))
                        .flex()
                        .items_center()
                        .opacity(rest)
                        .whitespace_nowrap()
                        .text_size(px(NAME_SIZE))
                        .text_color(t.text)
                        .child(said),
                );
                d = d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left(px(lay.clock_x))
                        .h(px(ROW))
                        .flex()
                        .items_center()
                        .opacity(rest)
                        .font_family(theme::MONO)
                        .text_size(px(MONO_SIZE))
                        .text_color(t.text3)
                        .child(long_clock),
                );
            }
            for ((item, click), (r, s)) in items.into_iter().zip(clicks).zip(lay.rest.into_iter().zip(lay.spread)) {
                let opacity = lerp(if r.1 { 1. } else { 0. }, if s.1 { 1. } else { 0. }, p);
                if opacity <= 0.001 {
                    continue;
                }
                let w = lerp(SLOT, if s.1 { item.w } else { SLOT }, p);
                d = d.child(slot(item, click, lerp(r.0, s.0, p), w, p, opacity, spread && s.1));
            }
            if let Some(el) = plus(lay.plus_rest, lay.plus_spread, p) {
                d = d.child(el);
            }
            d
        })
        .into_any_element()
}

impl super::ConversationView {
    /// The pill's row under the log, while anything runs or has just
    /// finished (chat.rs decides which agents those are). Laid out like the
    /// composer box below it, so the pill starts level with its text at
    /// every width.
    pub(super) fn render_agents(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.conversation.agents.is_empty() {
            // Nothing is left to hear the pointer leave.
            self.agents_spread = false;
            return None;
        }
        let room = self.pill_room.clone();
        let avail = (room.get() - 2. * INSET).max(0.);
        let pill = agent_pill(
            &self.conversation.agents,
            self.received.elapsed().as_millis() as u64,
            self.agents_spread,
            avail,
            window,
            cx.listener(|this, hovered: &bool, _, cx| {
                if this.agents_spread != *hovered {
                    this.agents_spread = *hovered;
                    cx.notify();
                }
            }),
            |id| Box::new(cx.listener(move |_, _: &ClickEvent, _, cx| cx.emit(super::ConversationEvent::OpenAgent(id.clone())))),
        );
        // The row's width, measured as it is laid out; a change draws again so
        // the spread never works from a stale width for long.
        let measure = canvas(
            move |bounds, window, _| {
                let w = f32::from(bounds.size.width);
                if (room.get() - w).abs() > 0.5 {
                    room.set(w);
                    window.on_next_frame(|w, _| w.refresh());
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        Some(
            div()
                .flex_none()
                .w_full()
                .px(px(28.))
                .pt(px(8.))
                .flex()
                .justify_center()
                .child(
                    div()
                        .w_full()
                        .max_w(px(760.))
                        .px(px(28.))
                        .child(div().relative().w_full().h(px(ROW)).child(measure).child(pill)),
                )
                .with_animation("agent-pill-in", motion::arrive(motion::SETTLE), |d, p| d.opacity(p))
                .into_any_element(),
        )
    }
}

/// One agent's slot: its circle at rest, its own pill spread.
fn slot(
    item: Item,
    click: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    x: f32,
    w: f32,
    p: f32,
    opacity: f32,
    live: bool,
) -> AnyElement {
    let t = theme::calm();
    let (fill, num) = if item.running { (rgb(RUN_FILL), t.accent) } else { (t.sunk, t.text2) };
    let status: Option<AnyElement> = (p > 0.001).then(|| {
        let glyph = if item.running {
            Spinner::new(ElementId::Name(format!("agent-spin-{}", item.key).into()), rgb(SPIN_RING), t.accent).into_any_element()
        } else {
            ic("check", GLYPH, t.ok).into_any_element()
        };
        div()
            .flex_none()
            .w(px(lerp(0., GLYPH, p)))
            .mr(px(lerp(0., GLYPH_GAP, p)))
            .overflow_hidden()
            .opacity(p)
            .child(glyph)
            .into_any_element()
    });
    let circle = div()
        .flex_none()
        .size(px(DOT))
        .rounded_full()
        .border_2()
        .border_color(t.box_bg)
        .bg(fill)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(NUM_SIZE))
        .font_weight(FontWeight::MEDIUM)
        .text_color(num)
        .child(SharedString::from(item.n.to_string()));
    let name = div()
        .flex_none()
        .w(px(item.name_w))
        .ml(px(NAME_GAP))
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .text_color(t.text)
        .text_size(px(NAME_SIZE))
        .when(item.command, |d| d.font_family(theme::MONO).text_size(px(MONO_SIZE)))
        .child(item.name.clone());
    let clock = div()
        .flex_none()
        .ml(px(CLOCK_GAP))
        .font_family(theme::MONO)
        .text_size(px(MONO_SIZE))
        .text_color(t.text3)
        .child(item.clock.clone());
    let (title, note) = (item.name.clone(), (!item.activity.is_empty()).then(|| item.activity.clone()));
    div()
        .id(ElementId::Name(format!("agent-pill-{}", item.key).into()))
        .absolute()
        .left(px(x))
        .top(px(lerp(EDGE, 0., p)))
        .w(px(w))
        .h(px(lerp(SLOT, ROW, p)))
        .opacity(opacity)
        .rounded_full()
        .border_1()
        .border_color(fade(t.line, p))
        .bg(fade(t.box_bg, p))
        .overflow_hidden()
        .flex()
        .items_center()
        .pl(px(lerp(0., PAD_L, p)))
        .whitespace_nowrap()
        .children(status)
        .child(circle)
        .child(name)
        .child(clock)
        // Only a spread pill answers: at rest the circles are one thing.
        .when(live, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(theme::calm().sunk))
                .tooltip(move |_, cx| cx.new(|_| Tip { title: title.clone(), note: note.clone(), mono: true }).into())
                .on_click(move |e, w, cx| click(e, w, cx))
        })
        .into_any_element()
}

/// The "+N": a grey circle closing the stack at rest, a pill standing in for
/// what did not fit once spread. Either may be absent.
fn plus(rest: Option<(f32, SharedString)>, spread: Option<(f32, f32, SharedString)>, p: f32) -> Option<AnyElement> {
    let t = theme::calm();
    let (rx, rlabel) = match (&rest, &spread) {
        (Some((x, l)), _) => (*x, Some(l.clone())),
        (None, Some((x, _, _))) => (*x, None),
        (None, None) => return None,
    };
    let (sx, sw, slabel) = match spread {
        Some((x, w, l)) => (x, w, Some(l)),
        None => (rx, SLOT, None),
    };
    let opacity = lerp(if rest.is_some() { 1. } else { 0. }, if slabel.is_some() { 1. } else { 0. }, p);
    if opacity <= 0.001 {
        return None;
    }
    // The label of whichever state it is nearer.
    let label = if p < 0.5 { rlabel.or(slabel.clone()) } else { slabel.or(rlabel) }.unwrap_or_default();
    Some(
        div()
            .absolute()
            .left(px(lerp(rx, sx, p)))
            .top(px(lerp(EDGE, 0., p)))
            .w(px(lerp(SLOT, sw, p)))
            .h(px(lerp(SLOT, ROW, p)))
            .opacity(opacity)
            .rounded_full()
            .border_1()
            .border_color(fade(t.line, p))
            .child(
                div()
                    .size_full()
                    .rounded_full()
                    .border_2()
                    .border_color(t.box_bg)
                    .bg(mix(t.sunk, t.box_bg, p))
                    .flex()
                    .items_center()
                    .justify_center()
                    .whitespace_nowrap()
                    .text_size(px(if p < 0.5 { NUM_SIZE } else { NAME_SIZE }))
                    .font_weight(if p < 0.5 { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                    .text_color(t.text2)
                    .child(label),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(id: &str, command: bool, running: bool) -> AgentRun {
        AgentRun { id: id.into(), title: id.into(), activity: String::new(), elapsed_ms: 0, running, tool_use_id: id.into(), command }
    }

    #[test]
    fn the_summary_counts_agents_and_commands_apart_and_never_says_this_turn() {
        assert_eq!(summary(&[run("a", false, true)]), "1 agent working");
        assert_eq!(summary(&[run("a", false, true), run("b", false, true), run("c", false, true)]), "3 agents working");
        assert_eq!(summary(&[run("a", false, true), run("b", true, true), run("c", true, true)]), "1 agent \u{b7} 2 commands running");
        assert_eq!(summary(&[run("a", true, true)]), "1 command running");
        // While something runs, the finished ones are not counted...
        assert_eq!(summary(&[run("a", false, true), run("b", false, false)]), "1 agent working");
        // ...and once nothing runs, they all are.
        assert_eq!(summary(&[run("a", false, false), run("b", false, false), run("c", false, false)]), "3 agents finished");
        for s in [summary(&[run("a", false, true)]), summary(&[run("a", false, false)])] {
            assert!(!s.contains("turn"));
        }
    }

    #[test]
    fn spread_pills_that_do_not_fit_gather_into_a_plus() {
        let plus = |_: usize| 30.;
        // Everything fits: no +N.
        assert_eq!(fit(&[100., 100., 100.], plus, 400.), 3);
        // Exactly fits, gaps included.
        assert_eq!(fit(&[100., 100.], plus, 100. + GAP + 100.), 2);
        // The third does not fit, and the second only fits if a +N follows it.
        assert_eq!(fit(&[100., 100., 100.], plus, 200.), 1);
        assert_eq!(fit(&[100., 100., 100.], plus, 100. + GAP + 100. + GAP + 30.), 2);
        // Nothing fits: only the +N.
        assert_eq!(fit(&[300.], plus, 100.), 0);
    }

    fn item(n: usize, w: f32) -> Item {
        Item {
            key: n.to_string().into(),
            n,
            name: "x".into(),
            command: false,
            running: true,
            clock: "0:01".into(),
            activity: SharedString::default(),
            tool_use_id: "t".into(),
            name_w: 10.,
            w,
        }
    }

    #[test]
    fn the_stack_overlaps_and_the_spread_stays_inside_its_room() {
        let items: Vec<Item> = (1..=7).map(|n| item(n, 120.)).collect();
        let plus = |_: usize| 36.;
        let lay = layout(&items, 110., 30., &plus, 500.);
        // Four circles at rest, each 15px after the last, then "+3" in the fifth place.
        assert_eq!(lay.rest.iter().filter(|r| r.1).count(), REST_MAX);
        assert!((lay.rest[1].0 - lay.rest[0].0 - STEP).abs() < 1e-3);
        assert_eq!(lay.plus_rest.as_ref().map(|p| p.1.to_string()), Some("+3".into()));
        // Spread: three pills fit 500px with a +4 after them, and the row stays inside.
        assert_eq!(lay.spread.iter().filter(|s| s.1).count(), 3);
        assert_eq!(lay.plus_spread.as_ref().map(|p| p.2.to_string()), Some("+4".into()));
        assert!(lay.spread_w <= 500.);
        // Few enough to fit: no +N in either state.
        let lay = layout(&items[..3], 110., 30., &plus, 500.);
        assert!(lay.plus_rest.is_none() && lay.plus_spread.is_none());
        assert!((lay.spread_w - (3. * 120. + 2. * GAP)).abs() < 1e-3);
    }
}
