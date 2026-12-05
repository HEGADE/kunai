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

use gpui::{Animation, SpringConfig, ease_in_out};
use std::time::Duration;

/// Hover and press feedback: fast enough to feel attached to the pointer.
pub const INSTANT: Duration = Duration::from_millis(90);
/// Small things changing state: a chip, a check mark replacing Copy.
pub const QUICK: Duration = Duration::from_millis(160);
/// Things arriving or leaving: a card, a menu, a toast.
pub const SETTLE: Duration = Duration::from_millis(240);
/// A whole surface changing: one screen crossfading into another.
pub const SCENE: Duration = Duration::from_millis(300);
/// A panel docking against the window edge (Settings): the conversation beside
/// it narrows over the same time, so it is a touch longer than a card.
pub const DOCK: Duration = Duration::from_millis(280);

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
    fn springs_settle_without_ringing() {
        // A spring released from 0 towards 1 should not overshoot by more
        // than a few percent: calm, not bouncy.
        for config in [spring::PRESS, spring::TOGGLE, spring::PANEL] {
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
