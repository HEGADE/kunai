// What just happened to a session row, so the sidebar can say so once and
// then rest: a row that arrived slides in, a session that finished shows a
// tick for a moment before its resting dot, and one that starts to need you
// pulses its bell once. Nothing here loops: each change plays one short
// transition, keyed by the change, and nothing is drawn after it settles.
//
// The changes are worked out from what the sidebar renders, compared with
// what it rendered last time, so the first look at the list (opening the
// app) animates nothing: nothing changed, it was loaded.

use super::tint::{self, Tint};
use crate::assets::icon;
use crate::model::SessionState;
use crate::ui::motion;
use gpui::{AnimationExt as _, AnyElement, ElementId, IntoElement, Transformation, div, prelude::*, px, size, svg};
use std::collections::HashMap;
use std::time::Instant;

/// One row's recent change.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Change {
    /// The row appeared (a new session, or its folder was opened).
    pub arrived: Option<Instant>,
    /// It stopped working and is resting: the tick shows until NOTICE.
    pub finished: Option<Instant>,
    /// It started to need you: the bell pulses once.
    pub needs: Option<Instant>,
    /// Bumped on every change, so each plays its own animation.
    pub n: u64,
}

#[derive(Default)]
pub(super) struct RowMotion {
    seen: HashMap<String, SessionState>,
    changes: HashMap<String, Change>,
    /// Folders and machines opened just now, by their fold key.
    opened: HashMap<String, Instant>,
    /// Rows have been shown once; until then nothing is "new".
    primed: bool,
}

impl RowMotion {
    /// Records the row's state as rendered now and returns what changed
    /// recently (within the time its animation needs).
    pub fn observe(&mut self, id: &str, state: SessionState, now: Instant) -> Change {
        let before = self.seen.insert(id.to_string(), state);
        let mut c = self.changes.get(id).copied().unwrap_or_default();
        match before {
            None if self.primed => {
                c.arrived = Some(now);
                c.n += 1;
            }
            Some(prev) if prev != state => {
                c.n += 1;
                if prev == SessionState::Running && matches!(state, SessionState::Idle) {
                    c.finished = Some(now);
                }
                if state == SessionState::AwaitingPermission {
                    c.needs = Some(now);
                }
                if state != SessionState::Idle {
                    c.finished = None;
                }
            }
            _ => {}
        }
        // Forget what is over, so a row re-rendered later (the sidebar shut
        // and opened again) does not replay it.
        let fresh = |at: Option<Instant>, for_ms: u128| at.filter(|t| now.duration_since(*t).as_millis() < for_ms);
        c.arrived = fresh(c.arrived, motion::SETTLE.as_millis() * 3);
        c.needs = fresh(c.needs, motion::PULSE.as_millis() * 2);
        c.finished = fresh(c.finished, motion::NOTICE.as_millis() + motion::SETTLE.as_millis() * 3);
        if c == Change::default() {
            self.changes.remove(id);
        } else {
            self.changes.insert(id.to_string(), c);
        }
        c
    }

    /// Called after the list is drawn: from now on a row not seen before is
    /// one that arrived.
    pub fn prime(&mut self) {
        if !self.seen.is_empty() {
            self.primed = true;
        }
    }

    /// A folder or machine was opened: its rows come in.
    pub fn opened(&mut self, key: &str, now: Instant) {
        self.opened.insert(key.to_string(), now);
    }

    /// When the group with this fold key was opened, if just now.
    pub fn opened_at(&mut self, key: &str, now: Instant) -> Option<Instant> {
        let at = self.opened.get(key).copied()?;
        if now.duration_since(at) < motion::SETTLE * 3 {
            Some(at)
        } else {
            self.opened.remove(key);
            None
        }
    }
}

/// The row's status square, saying what just happened if anything did.
pub(super) fn status(id: &str, state: SessionState, c: Change, now: Instant) -> AnyElement {
    let since = |at: Instant| now.duration_since(at);
    match (state, c.finished, c.needs) {
        // Just finished: a green square with a tick that pops in, for a moment.
        (SessionState::Idle, Some(at), _) if since(at) < motion::NOTICE => {
            let (fill, glyph) = Tint::Green.colors();
            let tick = svg().path(icon("check")).size(px(12.)).text_color(glyph).with_animation(
                ElementId::Name(format!("rs-done-{id}-{}", c.n).into()),
                motion::arrive(motion::QUICK),
                |s, p| {
                    let k = motion::lerp(motion::press::SWAP_FROM, 1., p);
                    s.with_transformation(Transformation::scale(size(k, k)))
                },
            );
            square(fill).child(tick).into_any_element()
        }
        // ...then the resting dot fades in where the tick was.
        (SessionState::Idle, Some(_), _) => motion::appear(
            ElementId::Name(format!("rs-rest-{id}-{}", c.n).into()),
            div().child(tint::status(id, state)),
            0.,
            motion::SETTLE,
        )
        .into_any_element(),
        // Started to need you: the bell swells once and settles.
        (SessionState::AwaitingPermission, _, Some(_)) => {
            let (fill, glyph) = Tint::Peach.colors();
            let bell = svg().path(icon("bell")).size(px(12.)).text_color(glyph).with_animation(
                ElementId::Name(format!("rs-needs-{id}-{}", c.n).into()),
                gpui::Animation::new(motion::PULSE),
                |s, t| {
                    let k = 1. + (motion::press::PULSE_SCALE - 1.) * motion::pulse_once(t);
                    s.with_transformation(Transformation::scale(size(k, k)))
                },
            );
            square(fill).child(bell).into_any_element()
        }
        _ => tint::status(id, state),
    }
}

fn square(fill: gpui::Rgba) -> gpui::Div {
    div().flex_none().size(px(22.)).rounded(px(7.)).flex().items_center().justify_center().bg(fill)
}

/// A row that just arrived slides in from the left as it fades; rows of a
/// folder just opened come down from its heading instead. Anything else is
/// returned as it is.
pub(super) fn arrive<E: IntoElement + gpui::Styled + 'static>(id: &str, row: E, c: Change, opened: Option<Instant>) -> AnyElement {
    if let Some(at) = opened {
        let key = ElementId::Name(format!("row-open-{id}-{at:?}").into());
        return motion::appear(key, row, -motion::travel::RISE, motion::SETTLE).into_any_element();
    }
    if c.arrived.is_some() {
        let key = ElementId::Name(format!("row-in-{id}-{}", c.n).into());
        return row
            .with_animation(key, motion::arrive(motion::SETTLE), |r, p| {
                r.opacity(p).relative().left(px(-motion::travel::SLIDE * (1. - p)))
            })
            .into_any_element();
    }
    row.into_any_element()
}

/// The chevron of a machine or folder heading: one caret that turns a
/// quarter as the group folds or opens, on a spring, so a quick second click
/// turns it back from where it is.
pub(super) fn caret(key: &str, folded: bool, color: gpui::Rgba) -> impl IntoElement {
    svg().path(icon("caret-right")).flex_none().size(px(10.)).text_color(color).with_spring(
        ElementId::Name(format!("caret-{key}").into()),
        gpui::SpringAnimation::new(motion::spring::TOGGLE).to(if folded { 0. } else { 90. }),
        |s, deg: f32| s.with_transformation(Transformation::rotate(gpui::radians(deg.to_radians()))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_first_look_animates_nothing_and_a_later_row_arrives() {
        let mut m = RowMotion::default();
        let t0 = Instant::now();
        assert_eq!(m.observe("a", SessionState::Idle, t0), Change::default());
        m.prime();
        let c = m.observe("b", SessionState::Running, t0);
        assert_eq!(c.arrived, Some(t0));
        // Long after, the arrival is forgotten.
        let later = t0 + Duration::from_secs(5);
        assert_eq!(m.observe("b", SessionState::Running, later).arrived, None);
    }

    #[test]
    fn finishing_ticks_and_needing_you_pulses_once() {
        let mut m = RowMotion::default();
        let t0 = Instant::now();
        m.observe("a", SessionState::Running, t0);
        m.prime();
        let t1 = t0 + Duration::from_millis(100);
        let c = m.observe("a", SessionState::AwaitingPermission, t1);
        assert_eq!(c.needs, Some(t1));
        assert_eq!(c.finished, None);
        let t2 = t1 + Duration::from_millis(100);
        m.observe("a", SessionState::Running, t2);
        let t3 = t2 + Duration::from_millis(100);
        let c = m.observe("a", SessionState::Idle, t3);
        assert_eq!(c.finished, Some(t3));
        // Stopping from "needs you" without running is not a finish.
        let mut m = RowMotion::default();
        m.observe("x", SessionState::AwaitingPermission, t0);
        assert_eq!(m.observe("x", SessionState::Idle, t1).finished, None);
    }
}
