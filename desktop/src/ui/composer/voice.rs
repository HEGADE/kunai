// The mic in the box (design VO1): hold it, or hold a key, and talk; the
// words type into the box at the cursor as they are recognised, the settled
// ones in ordinary text and the still-changing tail in grey. Releasing stops
// and leaves the text to edit; it is never sent by itself. Escape while
// holding takes back what this hold typed and nothing else.
//
// While listening the mic turns solid clay with a white glyph, a clay
// waveform drawn from the real microphone level and a timer sit beside it,
// the box takes a soft clay ring, Send dims, and a quiet line above the box
// says how to stop. A failure is one short sentence in that same place, with
// the thing to do about it.
//
// The engine is crate::voice; this file is only the box's side of it.

use super::Composer;
use crate::assets::icon;
use crate::theme;
use crate::voice::{self, Fix, VoiceError, session::{Event, Hold}, transcript::Dictation};
use gpui::{
    AnyElement, App, BoxShadow, Context, FontWeight, KeyBinding, KeyDownEvent, KeyUpEvent, MouseButton, SharedString, Task, Window,
    actions, div, point, prelude::*, px, rgb, rgba, svg,
};
use std::time::{Duration, Instant};

actions!(kunai_voice, [DiscardVoice, OpenVoiceSettings]);

/// The waveform's bars, newest on the right.
const BARS: usize = 16;
/// How often the box redraws while a hold is live: the waveform and the
/// timer move, and recognised words land.
const FRAME: Duration = Duration::from_millis(33);
/// How long a failure stays on screen.
const ERROR_FOR: Duration = Duration::from_secs(12);

pub const CLAY: u32 = 0xc96442;
/// The interim words: the design's grey.
pub const INTERIM: u32 = 0xa29d93;
const MIC_REST_BG: u32 = 0xf0ece5;
const KBD_BG: u32 = 0xf0ece5;
const RING_LINE: u32 = 0xe3b9a6;
/// Send while listening.
pub const SEND_DIM: u32 = 0xe6d3c9;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum By {
    #[default]
    Mouse,
    Key,
}

#[derive(Default)]
pub(super) struct Mic {
    /// Pressed and not yet released.
    held: bool,
    by: By,
    since: Option<Instant>,
    /// The running hold; None while the key is being read, and after Done.
    hold: Option<Hold>,
    dictation: Option<Dictation>,
    levels: [f32; BARS],
    error: Option<(String, Fix, Instant)>,
    tick: Option<Task<()>>,
}

impl Mic {
    /// Listening: the mic is held.
    pub fn listening(&self) -> bool {
        self.held
    }
}

/// Escape discards a live hold; otherwise it goes on to whatever else
/// answers it (closing a menu, leaving a screen).
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", DiscardVoice, Some(super::CONTEXT))]);
}

impl Composer {
    /// Starts a hold, from the mic button or the hold key.
    fn voice_press(&mut self, by: By, window: &mut Window, cx: &mut Context<Self>) {
        if self.bare.is_some() || self.voice.held {
            return;
        }
        if !voice::has_key() {
            if by == By::Key {
                self.voice_fail("Add a voice key in Settings to talk into the box.".into(), Fix::Settings, cx);
            }
            return;
        }
        // A hold still finishing the last one's words is ended first, keeping
        // what it heard.
        self.voice_settle();
        self.focus(window, cx);
        let f = &mut self.field;
        // Undo takes back a whole dictation.
        f.record(super::field::EditKind::Other);
        let at = f.selected.end;
        f.move_to(at);
        self.voice = Mic {
            held: true,
            by,
            since: Some(Instant::now()),
            dictation: Some(Dictation::new(&self.field.content, at)),
            ..Default::default()
        };
        let load = voice::key::load(cx);
        self.voice.tick = Some(cx.spawn(async move |this, cx| {
            let key = load.await;
            let started = this.update(cx, |this, cx| {
                if !this.voice.held {
                    // Let go before the key was read: nothing to do.
                    this.voice_settle();
                    cx.notify();
                    return false;
                }
                match key {
                    Some(k) => {
                        this.voice.hold = Some(voice::start(k));
                        true
                    }
                    None => {
                        this.voice_settle();
                        this.voice_fail("The voice key could not be read from this computer. Add it again in Settings.".into(), Fix::Settings, cx);
                        false
                    }
                }
            });
            if !matches!(started, Ok(true)) {
                return;
            }
            loop {
                cx.background_executor().timer(FRAME).await;
                match this.update(cx, |this, cx| this.voice_frame(cx)) {
                    Ok(true) => {}
                    _ => break,
                }
            }
        }));
        cx.notify();
    }

    /// Lets go: stop listening, keep the words, wait briefly for the last.
    fn voice_release(&mut self, by: By, cx: &mut Context<Self>) {
        if !self.voice.held || self.voice.by != by {
            return;
        }
        self.voice.held = false;
        match &self.voice.hold {
            Some(h) => h.release(),
            None => self.voice_settle(),
        }
        cx.notify();
    }

    /// Escape: this hold's text goes, the microphone closes at once.
    fn voice_discard(&mut self, _: &DiscardVoice, _: &mut Window, cx: &mut Context<Self>) {
        let live = self.voice.held || self.voice.hold.is_some();
        if !live {
            return cx.propagate();
        }
        if let Some(h) = self.voice.hold.take() {
            h.discard();
        }
        if let Some(mut d) = self.voice.dictation.take()
            && let Some(c) = d.discard(&mut self.field.content)
        {
            self.field.move_to(c);
        }
        self.field.interim = None;
        self.voice = Mic { error: self.voice.error.take(), ..Default::default() };
        cx.notify();
    }

    /// One frame of a live hold: words, levels, the end. False once over.
    fn voice_frame(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(hold) = &self.voice.hold else { return false };
        let mut done = false;
        for ev in hold.drain() {
            match ev {
                Event::Listening => {}
                Event::Level(l) => {
                    self.voice.levels.rotate_left(1);
                    self.voice.levels[BARS - 1] = l;
                }
                Event::Interim(t) => self.voice_write(|d, s| d.set_interim(s, &t)),
                Event::Final(t) => self.voice_write(|d, s| d.push_final(s, &t)),
                Event::Error(e) => {
                    let (text, fix) = e.explain();
                    if !matches!(e, VoiceError::Other(_)) {
                        eprintln!("kunai: voice: {e:?}");
                    }
                    self.voice_fail(text, fix, cx);
                }
                Event::Done => done = true,
            }
        }
        if done {
            self.voice_settle();
        }
        cx.notify();
        !done
    }

    /// Applies a change to this hold's words and puts the cursor after them.
    fn voice_write(&mut self, f: impl FnOnce(&mut Dictation, &mut String) -> Option<usize>) {
        let Some(d) = self.voice.dictation.as_mut() else { return };
        if let Some(c) = f(d, &mut self.field.content) {
            self.field.move_to(c);
            self.field.marked = None;
        }
        self.field.interim = d.interim_range();
    }

    /// Ends the hold where it stands: the interim is kept as heard.
    fn voice_settle(&mut self) {
        self.voice_write(|d, s| d.finish(s));
        self.field.interim = None;
        let error = self.voice.error.take();
        self.voice = Mic { error, ..Default::default() };
    }

    fn voice_fail(&mut self, text: String, fix: Fix, cx: &mut Context<Self>) {
        let at = Instant::now();
        self.voice.error = Some((text, fix, at));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ERROR_FOR).await;
            let _ = this.update(cx, |this, cx| {
                if this.voice.error.as_ref().is_some_and(|e| e.2 == at) {
                    this.voice.error = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Hold to talk as a modifier alone (Right Option), which the key watcher
    /// reports rather than the text field (hotkey::Slot::Voice). Only the box
    /// that has the keyboard starts listening, as with any other hold key.
    pub fn voice_hold_key(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !down {
            return self.voice_release(By::Key, cx);
        }
        if window.is_window_active() && self.has_keyboard(window, cx) {
            self.voice_release(By::Key, cx);
            self.voice_press(By::Key, window, cx);
        }
    }

    /// Whether this box has the keyboard.
    pub fn has_keyboard(&self, window: &Window, cx: &App) -> bool {
        gpui::Focusable::focus_handle(self, cx).contains_focused(window, cx)
    }

    /// The hold key's press and release, and Escape, on the text field.
    pub(super) fn voice_keys(&self, d: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        d.on_action(cx.listener(Self::voice_discard))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if this.bare.is_none() && voice::is_hold_key(&ev.keystroke, false) {
                    cx.stop_propagation();
                    if !ev.is_held {
                        // A fresh press while the last is still "held": its
                        // release went to another window and was never seen.
                        // End that hold and start this one, rather than
                        // ignoring the press.
                        this.voice_release(By::Key, cx);
                        this.voice_press(By::Key, window, cx);
                    }
                }
            }))
            .on_key_up(cx.listener(|this, ev: &KeyUpEvent, _, cx| {
                if this.voice.held && this.voice.by == By::Key && voice::is_hold_key(&ev.keystroke, true) {
                    this.voice_release(By::Key, cx);
                }
            }))
    }

    /// The waveform, the timer and the mic, for the box's right side.
    pub(super) fn render_mic(&self, cx: &mut Context<Self>) -> AnyElement {
        let listening = self.voice.held;
        let has_key = voice::has_key();
        // The New session sheet's mic is the design's: 36 round on the
        // control fill, 0 5 0 9 around it, its own glyph at 17.
        let a = theme::astra();
        let (side, glyph, rest, hov) = if self.embedded {
            (36., "a-mic", a.control, a.selected)
        } else {
            (34., "microphone", theme::pick(MIC_REST_BG, 0x161616), theme::calm().line)
        };
        let mic = div()
            .id("voice-mic")
            .flex_none()
            .size(px(side))
            .when(self.embedded, |d| d.ml(px(9.)).mr(px(5.)))
            .when(!self.embedded, |d| d.mr(px(4.)))
            .rounded(px(side / 2.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .bg(if listening { rgb(CLAY) } else { rest })
            .when(!listening, |d| d.hover(move |s| s.bg(hov)))
            .child(svg().path(icon(glyph)).size(px(if self.embedded { 17. } else { 16. })).text_color(if listening {
                theme::calm().on_accent
            } else if self.embedded {
                a.soft
            } else {
                theme::calm().text2
            }));
        let mic = if has_key {
            mic.on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.voice_press(By::Mouse, window, cx);
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.voice_release(By::Mouse, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| this.voice_release(By::Mouse, cx)))
            // No tooltip while held: it would sit beside the words being said.
            .when(!listening, |d| d.tooltip(|_, cx| {
                let key = voice::hold_key();
                let note = (!key.is_empty()).then(|| SharedString::from(format!("or hold {}", crate::hotkey::display(&key))));
                crate::ui::tip::tip("Hold to talk", note, cx)
            }))
        } else {
            mic.tooltip(|_, cx| crate::ui::tip::tip("Add a voice key in Settings", None, cx))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenVoiceSettings), cx))
        };
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .when(listening, |d| d.child(self.render_wave()))
            .child(mic)
            .into_any_element()
    }

    /// The clay waveform from the real levels, and the timer.
    fn render_wave(&self) -> impl IntoElement {
        let secs = self.voice.since.map(|s| s.elapsed().as_secs()).unwrap_or(0);
        let mut bars = div().flex().items_center().gap(px(3.)).h(px(22.));
        for l in self.voice.levels {
            // Loud speech fills the 20px; a pause still shows as a dot.
            let h = 3. + 17. * l.clamp(0., 1.).powf(1.4);
            bars = bars.child(div().w(px(3.)).h(px(h.round())).rounded(px(2.)).bg(rgb(CLAY)));
        }
        div().flex().items_center().gap(px(8.)).child(bars).child(
            div()
                .font_family(theme::MONO)
                .text_size(px(12.5))
                .text_color(rgb(CLAY))
                .child(SharedString::from(format!("{}:{:02}", secs / 60, secs % 60))),
        )
    }

    /// Whether the box wears the listening ring, and the ring itself.
    pub(super) fn voice_ring(&self) -> Option<(gpui::Rgba, BoxShadow)> {
        self.voice.held.then(|| {
            (
                theme::pick(RING_LINE, 0x6a321c),
                BoxShadow { color: rgba(0xc9644214).into(), offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(4.), inset: false },
            )
        })
    }

    /// While the mic is held: how to stop, on the left of the voice bar
    /// (bar.rs), so it never sits over the conversation above. It lines up
    /// with the text above it, and on a narrow window it is clipped rather
    /// than pushing the waveform and the mic out of the box.
    pub(super) fn render_voice_hint(&self) -> Option<AnyElement> {
        if !self.voice.held {
            return None;
        }
        let t = theme::calm();
        let kbd = div()
            .flex()
            .items_center()
            .h(px(20.))
            .px(px(6.))
            .rounded(px(5.))
            .bg(theme::pick(KBD_BG, 0x161616))
            .font_family(theme::MONO)
            .text_size(px(11.))
            .text_color(t.text2)
            .child("esc");
        let what = if self.voice.by == By::Key { "Release the keys to stop" } else { "Release to stop" };
        Some(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .pl(px(10.))
                .flex()
                .items_center()
                .gap(px(4.))
                .text_size(px(12.))
                .text_color(t.text3)
                .whitespace_nowrap()
                .child(format!("{what} \u{b7}"))
                .child(kbd)
                .child("to discard")
                .into_any_element(),
        )
    }

    /// A failure to listen: one line above the box, in the flow of the
    /// column (not floated), so it pushes nothing out of sight and covers
    /// nothing.
    pub(super) fn render_voice_note(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = theme::calm();
        let line = div().w_full().max_w(px(760.)).pb(px(8.)).flex().justify_center();
        let (text, fix, _) = self.voice.error.clone()?;
        let link = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .cursor_pointer()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(CLAY))
                .hover(|s| s.underline())
                .child(label)
        };
        let action = match fix {
            Fix::Settings => Some(link("voice-fix", "Open Settings").on_click(|_, window, cx| window.dispatch_action(Box::new(OpenVoiceSettings), cx))),
            Fix::Privacy => Some(link("voice-fix", "Open Privacy & Security").on_click(|_, _, cx| {
                if cfg!(windows) {
                    cx.open_url("ms-settings:privacy-microphone")
                } else {
                    crate::privacy::open(crate::privacy::Pane::Microphone)
                }
            })),
            Fix::None => None,
        };
        let dismiss = div()
            .id("voice-error-close")
            .cursor_pointer()
            .child(svg().path(icon("x")).size(px(12.)).text_color(t.text3))
            .on_click(cx.listener(|this, _, _, cx| {
                this.voice.error = None;
                cx.notify();
            }));
        Some(
            line.child(
                div()
                    .max_w(px(640.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .child(svg().path(icon("warning-circle")).size(px(14.)).text_color(t.del))
                    .child(div().text_color(t.del).child(text))
                    .children(action)
                    .child(dismiss),
            )
            .into_any_element(),
        )
    }
}
