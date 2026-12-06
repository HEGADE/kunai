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
use gpui::{Animation, AnimationExt as _, App, Global, IntoElement, SharedString, div, prelude::*, px, relative, rgb};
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
    fn add(&mut self, kind: Kind, title: String, detail: Option<String>) {
        let detail = detail.filter(|d| !d.trim().is_empty());
        self.next += 1;
        // Pressing a failing button three times is one problem, not three.
        if let Some(same) = self.items.iter_mut().find(|t| t.kind == kind && t.title == title && t.detail == detail) {
            same.at = Instant::now();
            same.generation = self.next;
            return;
        }
        let id = self.next;
        self.items.push(Toast { id, kind, title, detail, at: Instant::now(), generation: id });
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
    cx.default_global::<Toasts>().add(kind, title.into(), detail);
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
        .map(|t| Alert { kind: t.kind, title: t.title.clone(), detail: t.detail.clone(), action: None, closable: t.kind == Kind::Error })
        .collect();
    // One width for the whole stack: the widest one's.
    let width = alerts.iter().map(|a| alert::layout(a, &fonts).width).fold(0., f32::max);
    for (toast, a) in items.into_iter().zip(alerts) {
        let id = toast.id;
        let stays = a.closable;
        let l = alert::layout_at_least(&a, &fonts, width);
        let close: alert::Handler = Rc::new(move |_, cx| dismiss(cx, id));
        let mut card = alert::card(&a, &l, format!("toast-{id}"), Surface::Floating, None, Some(close));
        if !stays {
            // The dwell as a hairline along the bottom edge that burns down
            // to nothing, inset so it stays clear of the rounded corners.
            card = card.child(
                div().absolute().bottom_0().left(px(alert::RADIUS)).right(px(alert::RADIUS)).h(px(2.)).child(
                    div().h_full().w_full().rounded(px(1.)).bg(rgb(0xcfcac0)).with_animation(
                        SharedString::from(format!("toast-burn-{id}-{}", toast.generation)),
                        Animation::new(DWELL),
                        |el, delta| el.w(relative(1. - delta)),
                    ),
                ),
            );
        }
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
        q.add(Kind::Error, "Could not close".into(), Some("gone".into()));
        q.add(Kind::Error, "Could not close".into(), Some("gone".into()));
        q.add(Kind::Info, "Copied".into(), None);
        assert_eq!(q.items.len(), 2);
        for t in &mut q.items {
            t.at -= Duration::from_secs(10);
        }
        assert!(q.expire());
        assert_eq!(q.items.len(), 1);
        assert_eq!(q.items[0].kind, Kind::Error);
    }
}
