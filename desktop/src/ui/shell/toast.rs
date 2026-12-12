// Toasts: the answer to something you asked for, at the top centre below the
// chrome (the app's actions are at the bottom, so a toast in the usual bottom
// corner would sit on the button you press to try again). The web's
// lib/toast.svelte.ts and Toast.svelte, with the same rules:
//   - an error stays until it is closed, because it usually says what to do next;
//   - anything else dismisses itself, and shows its dwell as a hairline that
//     burns down, so a message that vanishes does not read as a glitch;
//   - identical messages collapse rather than stack;
//   - a toast is a title plus an optional quieter detail line, never a paragraph.
//
// Any part of the app raises one with a plain function, no handle needed:
//     crate::ui::shell::toast::error(cx, "Could not send", Some(reason));
//     crate::ui::shell::toast::info(cx, "Copied", None);
// The queue is a GPUI global; the shell observes it and draws it.

use crate::ui::alert::{self, Alert, Surface};
use crate::ui::motion;
use gpui::{Animation, AnimationExt as _, App, Global, IntoElement, SharedString, div, prelude::*, px};
use std::rc::Rc;
use std::time::{Duration, Instant};

pub use crate::ui::alert::Kind;

#[derive(Clone, Debug)]
pub struct Toast {
    pub id: u64,
    pub kind: Kind,
    pub title: String,
    pub detail: Option<String>,
    pub at: Instant,
    /// Bumped when an identical toast is raised again, so its hairline restarts.
    pub generation: u64,
    /// The one thing it offers to do, when the fix is a click away.
    pub action: Option<Action>,
}

/// A toast's button: its label, and what pressing it does. The toast goes
/// once it has been pressed.
#[derive(Clone)]
pub struct Action {
    pub label: String,
    pub run: alert::Handler,
}

impl std::fmt::Debug for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Action").field("label", &self.label).finish_non_exhaustive()
    }
}

/// How long a toast that is not an error stays.
const DWELL: Duration = Duration::from_millis(3600);
/// More than this many on screen and the oldest goes.
const MAX: usize = 4;

#[derive(Default)]
pub struct Toasts {
    pub items: Vec<Toast>,
    next: u64,
}

impl Global for Toasts {}

impl Toasts {
    fn add(&mut self, kind: Kind, title: String, detail: Option<String>, action: Option<Action>) {
        let detail = detail.filter(|d| !d.trim().is_empty());
        self.next += 1;
        // Pressing a failing button three times is one problem, not three.
        if let Some(same) = self.items.iter_mut().find(|t| t.kind == kind && t.title == title && t.detail == detail) {
            same.at = Instant::now();
            same.generation = self.next;
            return;
        }
        let id = self.next;
        self.items.push(Toast { id, kind, title, detail, at: Instant::now(), generation: id, action });
        while self.items.len() > MAX {
            self.items.remove(0);
        }
    }

    fn expire(&mut self) -> bool {
        let before = self.items.len();
        self.items.retain(|t| t.kind == Kind::Error || t.at.elapsed() < DWELL);
        self.items.len() != before
    }
}

pub fn push(cx: &mut App, kind: Kind, title: impl Into<String>, detail: Option<String>) {
    cx.default_global::<Toasts>().add(kind, title.into(), detail, None);
}

/// An error whose fix is one click away: the toast carries that button.
pub fn error_with(cx: &mut App, title: impl Into<String>, detail: Option<String>, action: Action) {
    cx.default_global::<Toasts>().add(Kind::Error, title.into(), detail, Some(action));
}

pub fn info(cx: &mut App, title: impl Into<String>, detail: Option<String>) {
    push(cx, Kind::Info, title, detail)
}

pub fn success(cx: &mut App, title: impl Into<String>, detail: Option<String>) {
    push(cx, Kind::Success, title, detail)
}

pub fn error(cx: &mut App, title: impl Into<String>, detail: Option<String>) {
    push(cx, Kind::Error, title, detail)
}

pub fn dismiss(cx: &mut App, id: u64) {
    cx.default_global::<Toasts>().items.retain(|t| t.id != id);
}

/// Drops the toasts whose time is up. True when something went.
pub fn expire(cx: &mut App) -> bool {
    // Looked at first: taking the global mutably tells every observer it
    // changed, and the shell repaints the window on that, so asking once a
    // second redrew it once a second with no toast on screen at all.
    let due = cx.try_global::<Toasts>().is_some_and(|q| q.items.iter().any(|t| t.kind != Kind::Error && t.at.elapsed() >= DWELL));
    due && cx.default_global::<Toasts>().expire()
}

/// The toasts, stacked at the top centre, `top` pixels down the window.
/// Each is the app's one alert (ui/alert.rs), the same card the note over
/// other apps uses.
pub fn render(cx: &App, top: f32) -> Option<gpui::AnyElement> {
    let items = cx.try_global::<Toasts>().map(|q| q.items.clone()).unwrap_or_default();
    if items.is_empty() {
        return None;
    }
    let mut col = div().absolute().top(px(top)).left_0().right_0().flex().flex_col().items_center().gap(px(8.));
    let fonts = alert::Fonts(cx);
    let alerts: Vec<Alert> = items
        .iter()
        .map(|t| Alert { kind: t.kind, title: t.title.clone(), detail: t.detail.clone(), action: t.action.as_ref().map(|a| a.label.clone()), closable: t.kind == Kind::Error })
        .collect();
    // One width for the whole stack: the widest one's.
    let width = alerts.iter().map(|a| alert::layout(a, &fonts).width).fold(0., f32::max);
    for (toast, a) in items.into_iter().zip(alerts) {
        let id = toast.id;
        let stays = a.closable;
        let l = alert::layout_at_least(&a, &fonts, width);
        let close: alert::Handler = Rc::new(move |_, cx| dismiss(cx, id));
        // No dwell bar. It was a hairline burning down along the bottom edge,
        // and in a card with a border and rounded corners it could only sit
        // ON the border, inset from the corners: a stray grey line across the
        // foot of every toast. The fade over its last moment already says it
        // is leaving.
        let act: Option<alert::Handler> = toast.action.clone().map(|a| {
            let run = a.run;
            Rc::new(move |window: &mut gpui::Window, cx: &mut App| {
                dismiss(cx, id);
                run(window, cx);
            }) as alert::Handler
        });
        let card = alert::card(&a, &l, format!("toast-{id}"), Surface::Floating, act, Some(close));
        // It drops in from above (toasts live at the top), and one that
        // leaves on its own fades out over its last moment rather than
        // vanishing. An error stays until dismissed, so it only arrives.
        let key = SharedString::from(format!("toast-in-{id}-{}", toast.generation));
        if stays || motion::reduced(cx) {
            col = col.child(motion::appear(key, card, -motion::travel::RISE, motion::SETTLE));
        } else {
            col = col.child(card.with_animation(key, Animation::new(DWELL), |el, delta| {
                let (into, out) = motion::dwell(delta, DWELL);
                el.opacity(into.min(out)).top(px(-motion::travel::RISE * (1. - into)))
            }));
        }
    }
    Some(col.into_any_element())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_toasts_collapse_and_errors_stay() {
        let mut q = Toasts::default();
        q.add(Kind::Error, "Could not close".into(), Some("gone".into()), None);
        q.add(Kind::Error, "Could not close".into(), Some("gone".into()), None);
        q.add(Kind::Info, "Copied".into(), None, None);
        assert_eq!(q.items.len(), 2);
        for t in &mut q.items {
            t.at -= Duration::from_secs(10);
        }
        assert!(q.expire());
        assert_eq!(q.items.len(), 1);
        assert_eq!(q.items[0].kind, Kind::Error);
    }
}
