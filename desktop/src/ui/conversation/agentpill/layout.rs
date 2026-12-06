// The pill's words and geometry, apart from drawing it: what it says at rest,
// where each circle and spread pill sits, and how many fit.

use crate::model::{AgentRun, Id};
use gpui::SharedString;

/// The row the pill occupies, reserved while it is shown.
pub const ROW: f32 = 28.;
/// Where the pill starts, in from the composer box's left edge: on the edge
/// itself, so it lines up with the dev-server pills in the row beneath it.
pub const INSET: f32 = 0.;

/// A numbered circle, its ring included, and how far along the next one sits:
/// 5px of overlap, which the ring keeps legible.
pub(super) const DOT: f32 = 20.;
pub(super) const STEP: f32 = 15.;
/// A slot around a circle: the circle plus a 1px border that only shows once
/// the slot is a pill of its own.
pub(super) const SLOT: f32 = DOT + 2.;
/// The stack's inset from the pill's edge, all round.
pub(super) const EDGE: f32 = 3.;
/// Circles at rest before the rest gather into "+N".
pub(super) const REST_MAX: usize = 4;
/// The widest a name gets in a spread pill before it ends in an ellipsis.
pub(super) const NAME_MAX: f32 = 160.;
/// The narrowest a name is squeezed to before pills gather into "+N".
pub(super) const NAME_MIN: f32 = 96.;
/// Space between spread pills: the top bar's hairline, grown for pills.
pub(super) const GAP: f32 = 6.;
/// Inside a spread pill: left pad, status glyph and its gap, the gap after the
/// circle, before the clock, and the right pad.
pub(super) const PAD_L: f32 = 7.;
pub(super) const GLYPH: f32 = 14.;
pub(super) const GLYPH_GAP: f32 = 6.;
pub(super) const NAME_GAP: f32 = 7.;
pub(super) const CLOCK_GAP: f32 = 8.;
pub(super) const PAD_R: f32 = 11.;
/// Text sizes: names, the summary, the clocks and a circle's number.
pub(super) const NAME_SIZE: f32 = 13.;
pub(super) const MONO_SIZE: f32 = 12.;
pub(super) const NUM_SIZE: f32 = 11.;
/// A running item's circle: clay on a clay tint. A finished one is grey.
pub(super) const RUN_FILL: u32 = 0xf6e3d8;
/// The spinner's resting ring, the clay tint one step deeper.
pub(super) const SPIN_RING: u32 = 0xf1d9cf;

/// What the pill says at rest. Agents and background commands are counted
/// apart: the CLI reports both as tasks, and "3 agents working" for one agent
/// and two shell commands overstated what was going on. While anything runs
/// the running ones are named and the finished ones still on the stack are
/// "N done", so every circle beside the words is counted by them (four
/// circles beside "3 agents working" read as a miscount); once nothing runs,
/// all of them are finished. Never "for this turn": a background agent
/// outlives its turn.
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
    let done = if running { agents.iter().filter(|a| !a.running).count() } else { 0 };
    let verb = if !running {
        "finished"
    } else if nc == 0 {
        "working"
    } else {
        "running"
    };
    if done > 0 { format!("{what} {verb} \u{b7} {done} done") } else { format!("{what} {verb}") }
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
pub(super) struct Item {
    pub(super) key: SharedString,
    pub(super) n: usize,
    pub(super) name: SharedString,
    pub(super) command: bool,
    pub(super) running: bool,
    pub(super) clock: SharedString,
    pub(super) activity: SharedString,
    pub(super) tool_use_id: Id,
    /// The name as wide as it sets, and the rest of a spread pill around it.
    pub(super) natural_w: f32,
    pub(super) fixed_w: f32,
    /// The room its name gets and its width spread, once `squeeze` has run.
    pub(super) name_w: f32,
    pub(super) w: f32,
}

/// Narrows the names, a step at a time down to NAME_MIN, until as many pills
/// fit `avail` as ever can. A name cut shorter still says which agent it is;
/// one hidden behind "+N" says nothing, so the names give way before the pills
/// do. But only as far as that buys another pill: when the narrowest names
/// still leave some behind "+N", the names stay as long as the same count allows.
pub(super) fn squeeze(items: &mut [Item], plus_w: &dyn Fn(usize) -> f32, avail: f32) {
    let fits = |items: &mut [Item], cap: f32| {
        for i in items.iter_mut() {
            i.name_w = i.natural_w.min(cap);
            i.w = i.fixed_w + i.name_w;
        }
        fit(&items.iter().map(|i| i.w).collect::<Vec<_>>(), plus_w, avail)
    };
    let most = fits(items, NAME_MIN);
    let mut cap = NAME_MAX;
    while cap > NAME_MIN && fits(items, cap) < most {
        cap = (cap - 8.).max(NAME_MIN);
    }
}

/// Where everything sits at rest and spread.
pub(super) struct Layout {
    /// Per item: x at rest and spread, and whether it shows in each.
    pub(super) rest: Vec<(f32, bool)>,
    pub(super) spread: Vec<(f32, bool)>,
    /// The "+N" at rest and spread: x, width, label.
    pub(super) plus_rest: Option<(f32, SharedString)>,
    pub(super) plus_spread: Option<(f32, f32, SharedString)>,
    pub(super) summary_x: f32,
    pub(super) clock_x: f32,
    pub(super) rest_w: f32,
    pub(super) spread_w: f32,
}

pub(super) fn layout(items: &[Item], summary_w: f32, clock_w: f32, plus_w: &dyn Fn(usize) -> f32, avail: f32) -> Layout {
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
        // While something runs, the finished ones still on the stack are
        // counted apart, so the words account for every circle...
        assert_eq!(summary(&[run("a", false, true), run("b", false, false)]), "1 agent working \u{b7} 1 done");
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
            natural_w: 10.,
            fixed_w: w - 10.,
            name_w: 10.,
            w,
        }
    }

    #[test]
    fn names_give_way_before_pills_gather() {
        let plus = |_: usize| 36.;
        // Three 160px names in 100px of chrome each: 3 x 260 + gaps is too wide
        // for 700, so the names narrow until all three fit.
        let mut items: Vec<Item> = (1..=3).map(|n| Item { natural_w: 200., fixed_w: 100., ..item(n, 0.) }).collect();
        squeeze(&mut items, &plus, 700.);
        assert!(items.iter().all(|i| i.name_w < NAME_MAX && i.name_w >= NAME_MIN));
        assert_eq!(fit(&items.iter().map(|i| i.w).collect::<Vec<_>>(), plus, 700.), 3);
        // With room to spare a name keeps its full cap, and a short one its own width.
        let mut items = vec![Item { natural_w: 200., fixed_w: 100., ..item(1, 0.) }, Item { natural_w: 40., fixed_w: 100., ..item(2, 0.) }];
        squeeze(&mut items, &plus, 2000.);
        assert_eq!((items[0].name_w, items[1].name_w), (NAME_MAX, 40.));
        // Too narrow for all five even at the floor: two fit either way, so the
        // names keep their full length and the rest gather into "+3".
        let mut items: Vec<Item> = (1..=5).map(|n| Item { natural_w: 200., fixed_w: 100., ..item(n, 0.) }).collect();
        squeeze(&mut items, &plus, 600.);
        assert!(items.iter().all(|i| i.name_w == NAME_MAX));
        assert_eq!(fit(&items.iter().map(|i| i.w).collect::<Vec<_>>(), plus, 600.), 2);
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
