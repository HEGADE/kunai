// The small note after pointing: "Sent to <session>" with a way back to it,
// or what is missing (Screen Recording access) with the button that fixes it.
//
// It has a window of its own at the top of the display, because the person
// is in another app (that is the point of the feature) and kunai's own toasts
// live in kunai's window, which may be behind everything. It never takes the
// keyboard and goes by itself. The card is the app's one alert (ui/alert.rs),
// the same one the toasts are, so the two cannot drift apart.
//
// The window is exactly as big as it needs to be. Where something composites
// the windows (a Mac, Wayland, an X11 desktop running a compositor) it is
// see-through, with just enough room around the card for its shadow and its
// slide in. Where nothing does, a see-through window shows black, so the
// window IS the card: the same bounds, square, no shadow, nothing around it.
// That was the black box the note used to sit in.

use crate::ui::alert::{self, Alert, Kind, Layout, Surface};
use crate::ui::motion;
use gpui::{
    Animation, AnimationExt as _, App, AppContext as _, Bounds, Context, IntoElement, Render, Size, Window, WindowBackgroundAppearance,
    WindowBounds, WindowKind, WindowOptions, div, point, prelude::*, px, size,
};
use std::rc::Rc;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub enum Tone {
    Sent,
    Problem,
}

/// Something the app does when the button is pressed.
pub type Run = Rc<dyn Fn(&mut App)>;

/// What the note's one button does.
#[derive(Clone)]
pub enum Act {
    /// Opens a pane of the system's Privacy & Security settings.
    Pane(crate::privacy::Pane),
    /// Runs something in the app (bring kunai forward on the session).
    Run(Run),
}

#[derive(Clone)]
pub struct Note {
    pub tone: Tone,
    pub title: String,
    pub detail: Option<String>,
    /// A button: its label and what it does.
    pub action: Option<(String, Act)>,
}

/// How far down the display the card's top edge sits.
const TOP: f32 = 44.;

// The slide in starts inside the room around the card, so it is not clipped.
const _: () = assert!(motion::travel::RISE < alert::SHADOW_ROOM);

impl Note {
    fn alert(&self) -> Alert {
        Alert {
            kind: if self.tone == Tone::Sent { Kind::Success } else { Kind::Error },
            title: self.title.clone(),
            detail: self.detail.clone(),
            action: self.action.as_ref().map(|a| a.0.clone()),
            // It goes by itself, so it has no close button.
            closable: false,
        }
    }
}

/// "Sent to <title>": the title is the session's and can be long, so the
/// card cuts it with an ellipsis. `open` brings kunai forward on it.
pub fn sent(to: &str, open: Option<Run>) -> Note {
    Note { tone: Tone::Sent, title: format!("Sent to {to}"), detail: None, action: open.map(|f| ("Open".to_string(), Act::Run(f))) }
}

/// The note's window size for a card of `card` size: the card and nothing
/// else when the window cannot be see-through, else room for the shadow.
pub fn window_size(card: &Layout, see_through: bool) -> (f32, f32) {
    let room = if see_through { alert::SHADOW_ROOM } else { 0. };
    (card.width + 2. * room, card.height + 2. * room)
}

/// Whether a window here can be see-through: something composites it.
pub fn composited() -> bool {
    if cfg!(target_os = "macos") {
        return true;
    }
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            return true;
        }
        x11_compositor()
    }
    #[cfg(not(target_os = "linux"))]
    false
}

/// An X11 compositor announces itself by owning the _NET_WM_CM_S<screen>
/// selection (the EWMH rule); with no owner, nothing blends windows.
#[cfg(target_os = "linux")]
fn x11_compositor() -> bool {
    use x11rb::protocol::xproto::ConnectionExt as _;
    let Ok((conn, screen)) = x11rb::connect(None) else { return false };
    let name = format!("_NET_WM_CM_S{screen}");
    let Some(atom) = conn.intern_atom(true, name.as_bytes()).ok().and_then(|c| c.reply().ok()).map(|r| r.atom) else {
        return false;
    };
    atom != 0 && conn.get_selection_owner(atom).ok().and_then(|c| c.reply().ok()).is_some_and(|r| r.owner != 0)
}

struct NoteView {
    note: Note,
    layout: Layout,
    see_through: bool,
    stay: Duration,
}

impl Render for NoteView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let act = self.note.action.as_ref().map(|a| a.1.clone());
        let on_action: Option<alert::Handler> = act.map(|act| {
            Rc::new(move |window: &mut Window, cx: &mut App| {
                match &act {
                    Act::Pane(pane) => crate::privacy::open(*pane),
                    Act::Run(f) => f(cx),
                }
                // Done with: the person is on their way.
                window.remove_window();
            }) as alert::Handler
        });
        let surface = if self.see_through { Surface::Floating } else { Surface::Flush };
        let card = alert::card(&self.note.alert(), &self.layout, "notice", surface, on_action, None);
        let room = if self.see_through { alert::SHADOW_ROOM } else { 0. };
        let root = div().size_full().relative();
        // Nothing to see through: the window is the card, filled, so a fade
        // shows only the card's contents arriving and leaving.
        let root = if self.see_through { root } else { root.bg(crate::theme::calm().box_bg) };
        let placed = div().absolute().top(px(room)).left(px(room)).child(card);
        if motion::reduced(cx) {
            return root.child(placed).into_any_element();
        }
        // Arrives from just above, stays, and leaves the way it came, over
        // exactly the time the window is open.
        let (stay, slide) = (self.stay, self.see_through);
        root.child(placed.with_animation("notice-dwell", Animation::new(stay), move |el, delta| {
            let (into, out) = motion::dwell(delta, stay);
            let shown = into.min(out);
            let el = el.opacity(shown);
            if slide { el.top(px(room - motion::travel::RISE * (1. - shown))) } else { el }
        }))
        .into_any_element()
    }
}

/// Shows `note` at the top centre of the display `on` (the overlay's), for
/// as long as its tone says, then closes it.
pub fn show(note: Note, on: Option<gpui::DisplayId>, cx: &mut App) {
    let stay = if note.tone == Tone::Problem { motion::capture::ASK_FOR } else { motion::capture::SENT_FOR };
    show_for(note, on, stay, cx)
}

/// `show`, for a given time (a screenshot wants it to stay).
pub fn show_for(note: Note, on: Option<gpui::DisplayId>, stay: Duration, cx: &mut App) {
    let display = on.and_then(|id| cx.find_display(id)).or_else(|| cx.primary_display());
    let screen = display.as_ref().map(|d| d.bounds()).unwrap_or_else(|| Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.))));
    let layout = alert::layout(&note.alert(), &alert::Fonts(cx));
    let see_through = composited();
    let (w, h) = window_size(&layout, see_through);
    let room = (w - layout.width) / 2.;
    let at = point(screen.origin.x + (screen.size.width - px(w)) / 2., screen.origin.y + px(TOP - room));
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(at, Size { width: px(w), height: px(h) }))),
            display_id: display.map(|d| d.id()),
            titlebar: None,
            kind: WindowKind::PopUp,
            focus: false,
            show: true,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: if see_through { WindowBackgroundAppearance::Transparent } else { WindowBackgroundAppearance::Opaque },
            ..Default::default()
        },
        |_, cx| cx.new(|_| NoteView { note, layout, see_through, stay }),
    );
    let Ok(window) = opened else { return };
    cx.spawn(async move |cx| {
        cx.background_executor().timer(stay).await;
        let _ = window.update(cx, |_, w, _| w.remove_window());
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_is_the_card_unless_it_can_be_see_through() {
        let card = Layout { width: 312., height: 44., action_below: false, detail_lines: 0 };
        assert_eq!(window_size(&card, false), (312., 44.));
        let (w, h) = window_size(&card, true);
        assert_eq!((w - 312., h - 44.), (2. * alert::SHADOW_ROOM, 2. * alert::SHADOW_ROOM));
    }

    #[test]
    fn a_sent_note_offers_the_way_back_and_never_a_close_button() {
        let n = sent("Share gate drops the first dial", Some(Rc::new(|_: &mut App| {})));
        let a = n.alert();
        assert_eq!(a.title, "Sent to Share gate drops the first dial");
        assert_eq!(a.action.as_deref(), Some("Open"));
        assert_eq!(a.kind, Kind::Success);
        assert!(!a.closable);
    }
}
