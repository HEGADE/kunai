// Motion: the few timings, curves and springs every animation in the app uses,
// so the app moves as one thing rather than as a dozen components each with
// its own idea of fast.
//
// Two kinds of motion, chosen by what is moving:
// - A TRANSITION has a known start and end that nobody interrupts: a card
//   appearing, a screen crossfading, a toast leaving. It is a timed Animation
//   with an easing curve.
// - A RESPONSE follows the pointer or a state that can flip back mid-way: a
//   press, a hover, a toggle, the sidebar opening. It is a spring, because a
//   spring keeps its velocity when its target changes, so pressing again or
//   toggling back mid-flight continues smoothly instead of restarting.
//
// GPUI can scale and rotate an SVG but not a box, so a press "gives" through
// a small offset, opacity and colour, and the icon inside does the scaling.
//
// Calm, not flashy: nothing here overshoots by more than a few percent, and
// every duration is short enough that motion never stands between a person
// and what they asked for.

use gpui::{Animation, App, AppContext as _, SpringConfig, ease_in_out};
use std::time::{Duration, Instant};

/// The one switch. False turns every motion in the app off: transitions
/// render their end state, springs land on their target, and nothing asks
/// for another frame. The system's own "reduce motion" setting does the same
/// at run time (see `init`), as does KUNAI_REDUCE_MOTION=1.
pub const ENABLED: bool = true;

/// Reads whether the person asked for less motion and tells GPUI, whose
/// own animations (`with_animation`, `with_spring`) then stop on their own.
/// The app's hand-driven transitions ask `reduced` instead. Read once at
/// start, off the main thread, because asking the system means running a
/// small program; a change while the app runs applies at the next start.
pub fn init(cx: &mut App) {
    if !ENABLED || env_says_reduce() {
        cx.set_reduce_motion(true);
        return;
    }
    cx.spawn(async move |cx| {
        let reduce = cx.background_spawn(async { system_says_reduce() }).await;
        if reduce {
            let _ = cx.update(|cx| cx.set_reduce_motion(true));
        }
    })
    .detach();
}

/// True when motion is off: the switch, the environment or the system said so.
pub fn reduced(cx: &App) -> bool {
    !ENABLED || cx.reduce_motion()
}

fn env_says_reduce() -> bool {
    std::env::var("KUNAI_REDUCE_MOTION").is_ok_and(|v| !v.is_empty() && v != "0")
}

/// The system's own setting: Reduce motion in the Mac's Accessibility
/// settings, or animations turned off on a GNOME-style Linux desktop.
fn system_says_reduce() -> bool {
    let out = |cmd: &str, args: &[&str]| {
        std::process::Command::new(cmd)
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    if cfg!(target_os = "macos") {
        out("/usr/bin/defaults", &["read", "com.apple.universalaccess", "reduceMotion"]).is_some_and(|v| v == "1")
    } else if cfg!(windows) {
        // Nothing to ask without a console window flashing up; the
        // environment variable above is the switch there.
        false
    } else {
        out("gsettings", &["get", "org.gnome.desktop.interface", "enable-animations"]).is_some_and(|v| v == "false")
    }
}

/// How far a hand-driven transition that started at `at` has got, eased by
/// `ease`, or None once it is over (and at once when motion is off), so the
/// caller asks for another frame only while this is Some.
pub fn progress(at: Instant, duration: Duration, ease: fn(f32) -> f32, cx: &App) -> Option<f32> {
    if reduced(cx) {
        return None;
    }
    let t = at.elapsed().as_secs_f32() / duration.as_secs_f32();
    (t < 1.).then(|| ease(t.max(0.)))
}

/// Hover and press feedback: fast enough to feel attached to the pointer.
pub const INSTANT: Duration = Duration::from_millis(90);
/// How long the pointer rests on a ranked finding before the preview beside
/// it follows: quick enough to read as following, slow enough that sweeping
/// across the list to somewhere else does not flick through every one.
pub const DWELL: Duration = Duration::from_millis(110);
/// Small things changing state: a chip, a check mark replacing Copy.
pub const QUICK: Duration = Duration::from_millis(160);
/// Things arriving or leaving: a card, a menu, a toast.
pub const SETTLE: Duration = Duration::from_millis(240);
/// A whole surface changing: one screen crossfading into another.
pub const SCENE: Duration = Duration::from_millis(300);
/// A meter filling to its value the first time it is shown: long enough to
/// read as a measurement arriving, short enough not to be waited on.
pub const FILL: Duration = Duration::from_millis(520);
/// A one-off state change worth a glance (a session finishing, one starting
/// to need you) stays marked this long before resting.
pub const NOTICE: Duration = Duration::from_millis(1400);
/// A single "look here" pulse (a session starting to need you).
pub const PULSE: Duration = Duration::from_millis(560);
/// Light to dark and back (shell/reveal.rs): the new theme grows as a
/// circle from the moon/sun button to the farthest corner, eased out (fast
/// off the button, settling at the edges), and shrinks back into it.
pub mod reveal {
    use std::time::Duration;
    /// The whole sweep, button to farthest corner.
    pub const SWEEP: Duration = Duration::from_millis(550);
    /// A reversal mid-sweep covers only the distance back, at the same speed,
    /// but never faster than this share of the sweep.
    pub const MIN_SHARE: f32 = 0.3;
    /// With no picture of the old theme to sweep away (Linux, Windows), the
    /// solid circle hands over to the new content in a short fade.
    pub const HANDOVER: Duration = Duration::from_millis(150);
    /// The circle's edge: a hairline that softens the one-pixel steps.
    pub const EDGE_ALPHA: f32 = 0.22;
}
/// The battery instrument (settings/battery.rs): each full cell fills in
/// this long when the page opens, one after another STAGGER apart, and the
/// next cell breathes over BREATHE while the battery charges.
pub mod battery {
    use std::time::Duration;
    pub const CELL: Duration = Duration::from_millis(450);
    pub const STAGGER: Duration = Duration::from_millis(9);
    pub const BREATHE: Duration = Duration::from_millis(2400);
}
/// A panel docking against the window edge (Settings): the conversation beside
/// it narrows over the same time, so it is a touch longer than a card.
pub const DOCK: Duration = Duration::from_millis(280);

/// "Point at it" (ui/capture): how often the card redraws while listening
/// (the waveform and the timer move, words land); how long the note after a
/// send stays; how long a note that asks for something (Screen Recording
/// access) stays, which is long enough to read and act on.
pub mod capture {
    use std::time::Duration;
    pub const FRAME: Duration = Duration::from_millis(33);
    pub const SENT_FOR: Duration = Duration::from_millis(2600);
    pub const ASK_FOR: Duration = Duration::from_secs(9);
}

/// The welcome deck (ui/onboarding). The one place in the app that is
/// allowed a little theatre, because it is played once: finishing a card
/// stamps it, a beat later it is flicked off the deck while the stack behind
/// springs forward one place.
pub mod deck {
    use std::time::Duration;
    /// The green stamp springing in at the card's corner, and its dot.
    pub const STAMP: Duration = Duration::from_millis(450);
    /// From the stamp landing to the card leaving: long enough to see it.
    pub const BEAT: Duration = Duration::from_millis(420);
    /// The finished card flicking off to the left.
    pub const FLICK: Duration = Duration::from_millis(750);
    /// Its fade, a little quicker than its travel so it is gone before it stops.
    pub const FLICK_FADE: Duration = Duration::from_millis(600);
    /// The stack springing forward one place.
    pub const STEP: Duration = Duration::from_millis(700);
    /// A button becoming the green pill that says it is on.
    pub const MORPH: Duration = Duration::from_millis(450);
    /// One breath of the microphone card's waveform.
    pub const WAVE: Duration = Duration::from_millis(1000);
    /// How often a permission the person is granting in System Settings is
    /// asked about again.
    pub const POLL: Duration = Duration::from_millis(1000);
    /// How far the flicked card travels, as a share of its width, and up.
    pub const FLICK_X: f32 = -1.25;
    pub const FLICK_Y: f32 = -30.;
}

/// A pop: overshoots its end by about a tenth and settles back, for
/// something landing (the stamp, a pill). The CSS curve the design used,
/// cubic-bezier(.34, 1.56, .64, 1), peaks at about the same height.
pub fn ease_out_back(t: f32) -> f32 {
    let c1 = 1.70158;
    let c3 = c1 + 1.;
    let u = t - 1.;
    1. + c3 * u * u * u + c1 * u * u
}

/// A lightly damped spring released from 0 towards 1 and normalised to a
/// fixed duration: it passes its target by a few percent and settles, which
/// is what makes a stack stepping forward read as springy rather than slid.
/// Exactly 1 at t = 1.
pub fn spring_step(t: f32) -> f32 {
    if t >= 1. {
        return 1.;
    }
    let decay = (-6. * t).exp();
    let v = 1. - decay * (std::f32::consts::PI * 1.6 * t).cos();
    // Fade the residual so the end is exact rather than nearly.
    v + (1. - v) * t.powi(6)
}

/// Decelerating curve for things arriving: quick at first, settling gently.
pub fn ease_out(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

/// Accelerating curve for things leaving: they get out of the way.
pub fn ease_in(t: f32) -> f32 {
    t * t * t
}

/// A timed transition for something arriving.
pub fn arrive(duration: Duration) -> Animation {
    Animation::new(duration).with_easing(ease_out)
}

/// A timed transition for something leaving.
pub fn leave(duration: Duration) -> Animation {
    Animation::new(duration).with_easing(ease_in)
}

/// A slow, symmetric breath for things that are waiting on something
/// (a session that needs you, an agent at work). Repeats.
pub fn breathe(period: Duration) -> Animation {
    Animation::new(period).repeat().with_easing(ease_in_out)
}

/// Springs, from most to least eager. Stiffness and damping are tuned so each
/// settles without visible oscillation (critically damped or just under).
pub mod spring {
    use super::SpringConfig;

    /// Press and release: snappy, settles in about 120ms.
    pub const PRESS: SpringConfig = SpringConfig::new(900., 60., 1.);
    /// Toggles, switches, selection moving between items: a hint of give.
    pub const TOGGLE: SpringConfig = SpringConfig::new(500., 38., 1.);
    /// Panels that move a large distance: the sidebar, a sheet.
    pub const PANEL: SpringConfig = SpringConfig::new(260., 32., 1.);
    /// A meter filling to its value: unhurried and without overshoot, since
    /// a meter that swings past its reading says a number it does not mean.
    pub const FILL: SpringConfig = SpringConfig::new(170., 27., 1.);
}

/// Distances, in pixels, that motion travels. Small on purpose: a card that
/// slides in from 6px away reads as arriving; from 40px it reads as thrown.
pub mod travel {
    /// A card or message rising into place.
    pub const RISE: f32 = 6.;
    /// A menu or popover dropping from its button.
    pub const DROP: f32 = 4.;
    /// How far a pressed control sinks.
    pub const PRESS: f32 = 1.;
    /// A message you just sent rises from the composer, a little further
    /// than a reply arrives, because it came from somewhere you can see.
    pub const LIFT: f32 = 14.;
    /// A session row sliding into the sidebar.
    pub const SLIDE: f32 = 8.;
}

/// Press feedback: what a pressed control does. A box cannot scale in GPUI,
/// so a pressed button dims a step and its icon shrinks; the send button,
/// which is a fixed square, insets its fill to the same scale.
pub mod press {
    /// The scale a pressed control reads as (about 0.97 of itself).
    pub const SCALE: f32 = 0.97;
    /// An icon inside a pressed control shrinks further, since it is small.
    pub const ICON: f32 = 0.86;
    /// The opacity of a pressed control's fill.
    pub const DIM: f32 = 0.82;
    /// A tick answering a click grows from this.
    pub const POP_FROM: f32 = 0.55;
    /// A glyph that replaces another (Send becoming Stop) grows from this.
    pub const SWAP_FROM: f32 = 0.6;
    /// The peak of a one-off pulse: a bell swells by a sixth and settles.
    pub const PULSE_SCALE: f32 = 1.16;
}

/// Opacity of a pressed control: an instant, reversible state that costs no
/// frames (it is a style, not an animation).
pub fn pressable<E: gpui::StatefulInteractiveElement>(el: E) -> E {
    use gpui::Styled as _;
    el.active(|s| s.opacity(press::DIM))
}

/// Something appearing: it fades in while moving `rise` pixels into place
/// (positive from below, negative from above, 0 for a fade alone). Each new
/// element plays it once; GPUI drops the state when it leaves the tree, so
/// opening it again plays it again.
pub fn appear<E: gpui::Styled + gpui::IntoElement + 'static>(
    id: impl Into<gpui::ElementId>,
    el: E,
    rise: f32,
    duration: Duration,
) -> gpui::AnimationElement<E> {
    use gpui::AnimationExt as _;
    el.with_animation(id, arrive(duration), move |e, p| {
        let e = e.opacity(p);
        if rise == 0. { e } else { e.relative().top(gpui::px(rise * (1. - p))) }
    })
}

/// A meter's fill at `frac` (0..1) of its track: it grows from empty the
/// first time it is shown and glides to a new reading after, on a spring,
/// so a change mid-glide carries on from where it is.
pub fn fill<E: gpui::Styled + gpui::IntoElement + 'static>(
    id: impl Into<gpui::ElementId>,
    el: E,
    frac: f32,
) -> gpui::SpringAnimationElement<E> {
    use gpui::AnimationExt as _;
    el.with_spring(id, gpui::SpringAnimation::new(spring::FILL).to(frac).from(0.), |e, f| e.w(gpui::relative(f.max(0.))))
}

/// An icon that answers a click (Copy's tick, a step done): it grows in from
/// a little over half its size, ending exactly at rest, so the eye catches
/// that the click landed. Keyed by `id`, so each new answer replays it.
pub fn pop(id: impl Into<gpui::ElementId>, icon: gpui::Svg) -> gpui::AnimationElement<gpui::Svg> {
    use gpui::AnimationExt as _;
    icon.with_animation(id, arrive(QUICK), |svg, p| {
        let s = lerp(press::POP_FROM, 1., p);
        svg.with_transformation(gpui::Transformation::scale(gpui::size(s, s)))
    })
}

/// Something that arrives, stays and leaves on its own over `total` (a
/// toast): how far it has arrived and how far it is from gone, both 0..1,
/// for a progress `delta` through the whole stay.
pub fn dwell(delta: f32, total: Duration) -> (f32, f32) {
    let total = total.as_secs_f32();
    let into = ease_out((delta * total / SETTLE.as_secs_f32()).min(1.));
    let out = (((1. - delta) * total) / SETTLE.as_secs_f32()).clamp(0., 1.);
    (into, ease_out(out))
}

/// One gentle pulse that rises and settles back, for a single "look here"
/// (a session starting to need you). 0 at both ends, 1 in the middle.
pub fn pulse_once(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    (t * std::f32::consts::PI).sin().powi(2)
}

/// Interpolates between two values by an eased progress.
pub fn lerp(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_start_and_end_where_they_should() {
        for f in [ease_out, ease_in] {
            assert!(f(0.).abs() < 1e-6);
            assert!((f(1.) - 1.).abs() < 1e-6);
        }
        // Arriving is front-loaded, leaving is back-loaded.
        assert!(ease_out(0.5) > 0.5);
        assert!(ease_in(0.5) < 0.5);
    }

    #[test]
    fn a_dwell_arrives_stays_and_leaves() {
        let total = Duration::from_millis(3600);
        let (into, out) = dwell(0., total);
        assert!(into < 0.01 && out > 0.99);
        let (into, out) = dwell(0.5, total);
        assert!(into > 0.99 && out > 0.99);
        let (_, out) = dwell(1., total);
        assert!(out < 0.01);
    }

    #[test]
    fn a_pulse_rests_at_both_ends() {
        assert!(pulse_once(0.).abs() < 1e-6);
        assert!(pulse_once(1.).abs() < 1e-6);
        assert!((pulse_once(0.5) - 1.).abs() < 1e-6);
    }

    #[test]
    fn the_deck_curves_land_exactly_and_overshoot_a_little() {
        for f in [ease_out_back, spring_step] {
            assert!(f(0.).abs() < 1e-5);
            assert!((f(1.) - 1.).abs() < 1e-5);
            let peak = (0..=100).map(|i| f(i as f32 / 100.)).fold(0f32, f32::max);
            assert!(peak > 1.01 && peak < 1.15, "peak {peak}");
        }
    }

    #[test]
    fn every_transition_is_quick() {
        // Calm means quick: nothing a person waits on runs past a third of a
        // second; only a meter filling (watched, not waited on) is longer.
        for d in [INSTANT, QUICK, SETTLE, SCENE, DOCK] {
            assert!(d <= Duration::from_millis(300));
        }
        assert!(FILL <= Duration::from_millis(600));
    }

    #[test]
    fn springs_settle_without_ringing() {
        // A spring released from 0 towards 1 should not overshoot by more
        // than a few percent: calm, not bouncy.
        for config in [spring::PRESS, spring::TOGGLE, spring::PANEL, spring::FILL] {
            let mut state = gpui::SpringState { position: 0., velocity: 0. };
            let mut peak: f32 = 0.;
            for _ in 0..240 {
                state = config.step(state, 1., 1. / 120.);
                peak = peak.max(state.position);
            }
            assert!(peak < 1.04, "overshoot {peak} for {config:?}");
            assert!((state.position - 1.).abs() < 0.01, "did not settle for {config:?}");
        }
    }
}

/// "Add a machine" (ui/addmachine): the dot that travels the curve between
/// the two machines while work is under way, the curve filling with ink once
/// they are linked, and the check that pops in on the new machine after it.
pub mod addmachine {
    use std::time::Duration;
    /// One trip of the dot along the curve, start to end.
    pub const TRAVEL: Duration = Duration::from_millis(2400);
    /// The curve filling with ink, start to end.
    pub const FILL: Duration = Duration::from_millis(620);
    /// The check growing in, once the fill has landed.
    pub const POP: Duration = Duration::from_millis(260);
    /// How far past its size the check grows before it settles.
    pub const POP_OVERSHOOT: f32 = 0.12;

    /// The check's scale at `t` of the pop (0..1): up past 1 and back.
    pub fn pop(t: f32) -> f32 {
        let t = t.clamp(0., 1.);
        if t < 0.7 { (t / 0.7) * (1. + POP_OVERSHOOT) } else { 1. + POP_OVERSHOOT * (1. - (t - 0.7) / 0.3) }
    }
}
