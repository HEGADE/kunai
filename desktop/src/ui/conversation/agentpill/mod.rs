// The agents and background commands a session is running, as one small pill
// on the canvas just above the composer.
//
// At rest it is a stack of circles and one line saying what is going on
// ("3 agents working", "1 agent · 2 commands running · 1 done") beside the
// longest clock. A circle is numbered for an agent and carries a terminal
// glyph for a command, and the line counts every circle the stack shows. With the pointer over it, it spreads into a pill per agent or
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

mod layout;

use super::parts::{clock, ic};
use layout::*;
pub(super) use layout::ROW;
use super::spinner::Spinner;
use crate::model::{AgentRun, Id};
use crate::theme;
use crate::ui::motion::{self, lerp};
use crate::ui::tip::Tip;
use gpui::{
    AnimationExt, AnyElement, App, ClickEvent, Context, ElementId, FontWeight, IntoElement, Rgba, SharedString, SpringAnimation,
    TextRun, Window, canvas, div, prelude::*, px, rgb,
};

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
    // Agents are numbered among agents; a command carries a terminal glyph
    // instead of a number, so the circles count what the summary beside them
    // counts. Numbering all of them in one run put four numbers beside
    // "3 agents \u{b7} 1 command".
    let mut nth = (0usize, 0usize);
    let mut items: Vec<Item> = agents
        .iter()
        .map(|a| {
            let n = if a.command { &mut nth.1 } else { &mut nth.0 };
            *n += 1;
            let n = *n;
            let title = first_line(&a.title);
            let name: SharedString = if !title.is_empty() {
                title.into()
            } else if a.command {
                "Command".into()
            } else {
                "Agent".into()
            };
            let (family, size) = if a.command { (theme::MONO, MONO_SIZE) } else { (theme::SANS, NAME_SIZE) };
            let natural_w = text_w(window, &name, family, size);
            let clock: SharedString = clock(ms_of(a)).into();
            let clock_w = text_w(window, &clock, theme::MONO, MONO_SIZE);
            let fixed_w = 2. + PAD_L + GLYPH + GLYPH_GAP + DOT + NAME_GAP + CLOCK_GAP + clock_w + PAD_R;
            Item {
                key: a.id.to_string().into(),
                n,
                name,
                command: a.command,
                running: a.running,
                clock,
                activity: first_line(&a.activity).into(),
                tool_use_id: a.tool_use_id.clone(),
                natural_w,
                fixed_w,
                name_w: 0.,
                w: 0.,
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
    squeeze(&mut items, &plus_w, avail);
    let lay = layout(&items, summary_w, clock_w, &plus_w, avail);

    let clicks: Vec<Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>> = items.iter().map(|i| open(i.tool_use_id.clone())).collect();
    // What the spread "+N" stands in for, named in its tooltip so nothing is
    // only a number.
    let hidden: Vec<(usize, SharedString, bool, bool)> = items
        .iter()
        .zip(&lay.spread)
        .filter(|(_, s)| !s.1)
        .map(|(i, _)| (i.n, i.name.clone(), i.command, i.running))
        .collect();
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
            // While spread, the pill never shrinks under where the pointer
            // came in: a short name spreads narrower than the resting summary,
            // and losing the hover there would gather and spread it in a loop.
            let w = lerp(lay.rest_w, lay.spread_w, p);
            let mut d = d.w(px(if spread { w.max(lay.rest_w) } else { w }));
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
            if let Some(el) = plus(lay.plus_rest, lay.plus_spread, p, spread.then_some(hidden)) {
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
                        // The composer's own padding, so the pill starts on its box's
                        // left edge: the same line the dev-server pills start on.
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
    let group: SharedString = format!("agent-pill-{}", item.key).into();
    let circle = div()
        .flex_none()
        .size(px(DOT))
        .rounded_full()
        .border_2()
        .border_color(t.box_bg)
        // The ring is the pill showing through, so it follows the pill's hover.
        .group_hover(group.clone(), |s| s.border_color(theme::calm().canvas))
        .bg(fill)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(NUM_SIZE))
        .font_weight(FontWeight::MEDIUM)
        .text_color(num)
        .when(item.command, |d| d.child(ic("terminal-window", GLYPH - 3., num)))
        .when(!item.command, |d| d.child(SharedString::from(item.n.to_string())));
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
        .id(ElementId::Name(group.clone()))
        .group(group)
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
                // Not the grey other hovers use: a finished agent's circle is
                // that grey and would vanish into it.
                .hover(|s| s.bg(theme::calm().canvas).border_color(theme::calm().line_strong))
                .tooltip(move |_, cx| cx.new(|_| Tip { title: title.clone(), note: note.clone(), mono: true }).into())
                .on_click(move |e, w, cx| click(e, w, cx))
        })
        .into_any_element()
}

/// The "+N": a grey circle closing the stack at rest, a pill standing in for
/// what did not fit once spread. Either may be absent. `hidden`, once
/// spread, names what it stands in for.
fn plus(
    rest: Option<(f32, SharedString)>,
    spread: Option<(f32, f32, SharedString)>,
    p: f32,
    hidden: Option<Vec<(usize, SharedString, bool, bool)>>,
) -> Option<AnyElement> {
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
    let more = slabel.is_some();
    let opacity = lerp(if rest.is_some() { 1. } else { 0. }, if more { 1. } else { 0. }, p);
    if opacity <= 0.001 {
        return None;
    }
    // The label of whichever state it is nearer.
    let label = if p < 0.5 { rlabel.or(slabel.clone()) } else { slabel.or(rlabel) }.unwrap_or_default();
    Some(
        div()
            .id("agent-pill-more")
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
            .when_some(hidden.filter(|h| more && !h.is_empty()), |d, h| {
                let title: SharedString = format!("{} more", h.len()).into();
                d.tooltip(move |_, cx| {
                    let rows = h.iter().map(|(n, name, command, running)| crate::ui::tip::ListRow { n: *n, name: name.clone(), command: *command, running: *running }).collect();
                    cx.new(|_| crate::ui::tip::ListTip { title: title.clone(), rows }).into()
                })
            })
            .into_any_element(),
    )
}

