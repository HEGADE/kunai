// "Point at it" (design B1): hold a key, point at something on screen, say
// what you want, let go, and kunai sends a picture of that thing and the
// words to a session.
//
// This is the overlay: a window over the whole display showing a still taken
// the instant the key went down, so the screen looks frozen while you point.
// The window under the pointer wears a clay outline and its name; scrolling
// widens to the window holding it and on to the whole screen; dragging takes
// an area instead; a click holds the selection. A pill at the bottom centre
// says where it is going and that the mic is listening, with the words as
// they are heard in a subtitle above it.
//
// The overlay only knows what is on screen and what is selected. Listening,
// choosing the session and sending belong to whoever opened it (the shell,
// ui/shell/capture.rs), which feeds the card through `set_card` and reads
// `selection` when the key comes up.
//
//   select.rs   what is selected: the widening chain, a dragged area (pure)
//   card.rs     the pill and the subtitle at the bottom centre (pure layout)
//   listen.rs   one hold of the mic for the card: words, level, timer
//   still.rs    the still as an image GPUI can draw
//   window.rs   the overlay's window, over everything on the display
//   notice.rs   the small note after: "Sent to ...", or what is missing
//   dest.rs     which session the picture goes to (pure)

pub mod card;
pub mod dest;
pub mod listen;
pub mod notice;
pub mod select;
pub mod still;
pub mod window;

use crate::theme;
use crate::ui::composer::voice::CLAY;
use card::CardView;
use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, FontWeight, KeyBinding, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ObjectFit, RenderImage, ScrollDelta, ScrollEvent, SharedString, Window, actions,
    div, img, prelude::*, px, rgb, rgba,
};
use kunai_capture::{Rect, Snapshot};
use select::{Choice, Kind, Wheel};
use std::sync::Arc;

actions!(kunai_capture, [CancelCapture]);

const CONTEXT: &str = "CaptureOverlay";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", CancelCapture, Some(CONTEXT))]);
}

pub enum CaptureEvent {
    /// Escape: throw everything away.
    Cancel,
    /// The held key came up while the overlay had the keyboard. The system
    /// shortcut reports the release too; this is for a system that hands the
    /// key-up to the focused window instead.
    Release,
}

/// A press that may yet become a drag.
#[derive(Clone, Copy)]
struct Press {
    at: (f32, f32),
    dragging: bool,
}

pub struct CaptureOverlay {
    snapshot: Snapshot,
    image: Arc<RenderImage>,
    /// The display in logical points: the overlay's own size.
    screen: Rect,
    pointer: (f32, f32),
    /// How many steps up the chain under the pointer.
    level: usize,
    wheel: Wheel,
    press: Option<Press>,
    /// A dragged area, which wins over the windows until the wheel turns.
    area: Option<Rect>,
    /// What a click held.
    held: Option<Choice>,
    card: CardView,
    focus: FocusHandle,
    /// The key that ends the hold, as GPUI names it ("space").
    release_key: Option<String>,
}

impl EventEmitter<CaptureEvent> for CaptureOverlay {}

impl Focusable for CaptureOverlay {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CaptureOverlay {
    pub fn new(snapshot: Snapshot, pointer: (f32, f32), card: CardView, cx: &mut Context<Self>) -> Self {
        let (w, h) = snapshot.frame.size_points();
        let image = still::render_image(&snapshot.frame);
        CaptureOverlay {
            snapshot,
            image,
            screen: Rect { x: 0., y: 0., w, h },
            pointer,
            level: 0,
            wheel: Wheel::default(),
            press: None,
            area: None,
            held: None,
            card,
            focus: cx.focus_handle(),
            release_key: None,
        }
    }

    /// The held shortcut ("alt+shift+space"): its key coming up ends the hold.
    pub fn set_release_key(&mut self, shortcut: &str) {
        self.release_key = crate::hotkey::as_keystroke(shortcut).and_then(|k| k.rsplit('-').next().map(str::to_string));
    }

    /// The still, taken out as the overlay closes, so cropping it costs no copy.
    pub fn take_frame(&mut self) -> kunai_capture::Frame {
        let empty = kunai_capture::Frame { width: 0, height: 0, scale: 1., rgba: Vec::new() };
        std::mem::replace(&mut self.snapshot.frame, empty)
    }

    pub fn set_card(&mut self, card: CardView, cx: &mut Context<Self>) {
        self.card = card;
        self.card.locked = self.held.is_some() || self.area.is_some();
        cx.notify();
    }

    pub fn card(&self) -> &CardView {
        &self.card
    }

    /// The still the selection is cropped from.
    pub fn frame(&self) -> &kunai_capture::Frame {
        &self.snapshot.frame
    }

    fn chain(&self) -> Vec<Choice> {
        select::chain(&self.snapshot.targets, self.pointer.0, self.pointer.1, self.screen)
    }

    /// What is selected now.
    pub fn selection(&self) -> Choice {
        if let Some(p) = self.press.filter(|p| p.dragging) {
            let rect = select::area(p.at, self.pointer, self.screen);
            return Choice { rect, label: area_label(&rect), kind: Kind::Area };
        }
        if let Some(rect) = self.area {
            return Choice { rect, label: area_label(&rect), kind: Kind::Area };
        }
        if let Some(h) = &self.held {
            return h.clone();
        }
        let chain = self.chain();
        let i = self.level.min(chain.len() - 1);
        chain[i].clone()
    }

    // --- for the stand-in example, which has no pointer to move ---

    /// Widens `n` steps, as `n` notches of the wheel would.
    pub fn widen(&mut self, n: i32, cx: &mut Context<Self>) {
        self.area = None;
        self.held = None;
        self.level = select::step(self.level, n, self.chain().len());
        cx.notify();
    }

    /// Selects an area, as a drag over it would.
    pub fn set_area(&mut self, rect: Rect, cx: &mut Context<Self>) {
        self.area = Some(rect);
        self.card.locked = true;
        cx.notify();
    }

    /// Holds what is selected, as a click would.
    pub fn hold_current(&mut self, cx: &mut Context<Self>) {
        if self.area.is_none() {
            self.held = Some(self.selection());
        }
        self.card.locked = true;
        cx.notify();
    }

    // --- the pointer ---

    fn on_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.pointer = (f32::from(ev.position.x), f32::from(ev.position.y));
        if let Some(p) = self.press.as_mut()
            && !p.dragging
        {
            let (dx, dy) = (self.pointer.0 - p.at.0, self.pointer.1 - p.at.1);
            p.dragging = dx.hypot(dy) >= select::DRAG_FROM;
        }
        cx.notify();
    }

    fn on_down(&mut self, ev: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.pointer = (f32::from(ev.position.x), f32::from(ev.position.y));
        self.press = Some(Press { at: self.pointer, dragging: false });
        cx.notify();
    }

    fn on_up(&mut self, ev: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.pointer = (f32::from(ev.position.x), f32::from(ev.position.y));
        let Some(p) = self.press.take() else { return };
        if p.dragging {
            let rect = select::area(p.at, self.pointer, self.screen);
            // A slip of a drag keeps what was there before it.
            if rect.w >= select::MIN_AREA && rect.h >= select::MIN_AREA {
                self.area = Some(rect);
                self.held = None;
            }
        } else {
            // A click holds what is under the pointer now, so the pointer
            // can go elsewhere; clicking again picks again.
            self.area = None;
            let chain = self.chain();
            self.held = Some(chain[self.level.min(chain.len() - 1)].clone());
        }
        self.card.locked = self.held.is_some() || self.area.is_some();
        cx.notify();
    }

    fn on_wheel(&mut self, ev: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let dy = match ev.delta {
            ScrollDelta::Pixels(p) => f32::from(p.y),
            ScrollDelta::Lines(l) => l.y * select::WHEEL_STEP,
        };
        let steps = self.wheel.feed(dy);
        if steps == 0 {
            return;
        }
        // The wheel is about windows: it lets go of an area or a held pick
        // and walks the chain under the pointer.
        self.area = None;
        self.held = None;
        self.card.locked = false;
        self.level = select::step(self.level, steps, self.chain().len());
        cx.notify();
    }

    fn cancel(&mut self, _: &CancelCapture, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(CaptureEvent::Cancel);
    }

    fn on_key_up(&mut self, ev: &gpui::KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.release_key.as_deref() == Some(ev.keystroke.key.as_str()) {
            cx.emit(CaptureEvent::Release);
        }
    }
}

fn area_label(r: &Rect) -> String {
    format!("Area \u{b7} {} \u{d7} {}", r.w.round() as i64, r.h.round() as i64)
}

/// The clay outline around a selection: a firm line just outside it and a
/// soft translucent band beyond, so the edge reads on a light screen and a
/// dark one. Borders, not a shadow: a shadow is drawn under the whole box
/// and would tint the very thing being pointed at.
fn outline(r: Rect) -> impl IntoElement {
    const LINE: f32 = 3.;
    const BAND: f32 = 7.;
    const HALO: f32 = 5.;
    let ring = |out: f32, width: f32, radius: f32, color: gpui::Rgba| {
        div()
            .absolute()
            .left(px(r.x - out))
            .top(px(r.y - out))
            .w(px(r.w + 2. * out))
            .h(px(r.h + 2. * out))
            .rounded(px(radius))
            .border(px(width))
            .border_color(color)
    };
    div()
        .absolute()
        .size_full()
        .child(ring(LINE + BAND + HALO, HALO, 10. + BAND + HALO, rgba(0xc9644214)))
        .child(ring(LINE + BAND, BAND, 10. + BAND, rgba(0xc964423d)))
        .child(ring(LINE, LINE, 10., rgb(CLAY)))
}

/// The clay name tag and the dark hint beside it, above the selection's
/// top-left corner (inside it when there is no room above). The hint is two
/// short lines: what the pointer can do, then how to finish, which keeps the
/// pill at the bottom free of instructions.
fn tag(sel: &Choice, locked: bool, key: &str, screen: Rect) -> impl IntoElement {
    let t = theme::calm();
    const H: f32 = 26.;
    /// The hint's height: two lines and its padding.
    const HINT_H: f32 = 42.;
    let above = sel.rect.y - HINT_H - 8. >= screen.y;
    let y = if above { sel.rect.y - HINT_H - 8. } else { sel.rect.y + 8. };
    let x = (sel.rect.x + if above { 0. } else { 8. }).max(screen.x + 6.);
    let hint = match (sel.kind, locked) {
        (Kind::Area, _) => "scroll to go back to windows",
        (_, true) => "held \u{b7} click to pick again",
        (Kind::Screen, false) => "scroll back to narrow \u{b7} drag for an area \u{b7} click to keep",
        (Kind::Window, false) => "scroll to widen \u{b7} drag for an area \u{b7} click to keep",
    };
    let chip = |bg: gpui::Rgba, color: gpui::Rgba, weight: FontWeight, text: SharedString| {
        div()
            .flex_none()
            .h(px(H))
            .px(px(10.))
            .rounded(px(7.))
            .bg(bg)
            .flex()
            .items_center()
            .text_size(px(13.))
            .font_weight(weight)
            .text_color(color)
            .whitespace_nowrap()
            .child(text)
    };
    let mut label = sel.label.clone();
    if label.chars().count() > 48 {
        label = label.chars().take(47).collect::<String>() + "\u{2026}";
    }
    let finish = div()
        .flex()
        .items_center()
        .gap(px(5.))
        .text_color(rgba(0xe9e6dfb3))
        .child("release")
        .child(
            div()
                .px(px(5.))
                .rounded(px(4.))
                .bg(rgba(0xffffff1a))
                .font_family(theme::MONO)
                .text_size(px(11.))
                .text_color(t.canvas)
                .child(SharedString::from(key.to_string())),
        )
        .child("to send \u{b7} esc to cancel");
    let hint = div()
        .flex_none()
        .h(px(HINT_H))
        .px(px(10.))
        .rounded(px(7.))
        .bg(rgba(0x16151ae6))
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(2.))
        .text_size(px(12.))
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.canvas)
        .whitespace_nowrap()
        .child(hint)
        .child(finish);
    div()
        .absolute()
        .left(px(x))
        .top(px(y))
        .flex()
        .when(above, |d| d.items_end())
        .gap(px(6.))
        .font_family(theme::SANS)
        .child(chip(rgb(CLAY), rgb(0xffffff), FontWeight::MEDIUM, label.into()))
        .child(hint)
}

impl Render for CaptureOverlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sel = self.selection();
        let locked = self.held.is_some() || self.area.is_some();
        div()
            .id("capture")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::cancel))
            .on_key_up(cx.listener(Self::on_key_up))
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(rgb(0x000000))
            .on_mouse_move(cx.listener(Self::on_move))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_up))
            .on_scroll(cx.listener(Self::on_wheel))
            .child(img(self.image.clone()).absolute().left_0().top_0().size_full().object_fit(ObjectFit::Fill))
            .child(outline(sel.rect))
            .child(tag(&sel, locked, &self.card.key, self.screen))
            .child(card::render(&self.card, self.screen, window))
    }
}
