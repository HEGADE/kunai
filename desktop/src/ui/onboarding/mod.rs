// The welcome deck: what a first run of the app shows before the shell.
//
// A stack of cards on the warm canvas, one in front and two peeking out
// behind it. Finishing a card stamps it with a green check, and a beat later
// flicks it off to the left while the stack springs forward one place. The
// cards are the few things worth knowing on day one: what kunai is, that it
// runs on this computer, that Claude is signed in, voice, pointing at
// things, and the one key that reaches everything. Two of them ask for a
// permission, and show it as already on when it is.
//
//   mod.rs    the deck: which card is where, the timeline, the layout
//   cards.rs  each card's words, art and buttons
//   perms.rs  card 5's permission rows on a Mac (Screen Recording,
//             Accessibility)
//   art.rs    the drawing
//   facts.rs  what is true of this computer, and the permission requests
//
// Shown on a first run (config.rs `needs_onboarding`), from Settings > This
// app, and with --onboarding. Finishing or skipping emits `Finished`.

pub mod art;
mod cards;
pub mod facts;
mod perms;
mod root;

pub use root::Main;

use crate::theme;
use crate::ui::motion::{self, deck};
use facts::Facts;
use gpui::{AnyElement, App, Context, EventEmitter, MouseButton, MouseDownEvent, Task, Window, div, prelude::*, px, rgb};
use std::time::{Duration, Instant};

/// The front card's size, and the point below it the stack scales about
/// (the design's transform-origin, 120% down), so the cards behind peek out
/// along the bottom edge.
pub const CARD_W: f32 = 500.;
pub const CARD_H: f32 = 500.;
const ORIGIN_Y: f32 = CARD_H * 1.2;
/// Room under the front card for the two behind it.
const PEEK: f32 = 44.;
/// How often the facts are read again while one of them is missing.
const FACTS_AGAIN: Duration = Duration::from_secs(10);

/// Where a card is drawn: its offset, its scale (drawn at that size, since a
/// box cannot be scaled), its opacity, and how far its words have faded in.
#[derive(Clone, Copy)]
struct Place {
    dx: f32,
    dy: f32,
    s: f32,
    alpha: f32,
    content: f32,
}

/// The cards, in order. Screen Recording only where that permission exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Welcome,
    Machine,
    Claude,
    Mic,
    Screen,
    Keys,
}

impl Kind {
    pub fn all(with_screen: bool) -> Vec<Kind> {
        let mut v = vec![Kind::Welcome, Kind::Machine, Kind::Claude, Kind::Mic];
        if with_screen {
            v.push(Kind::Screen);
        }
        v.push(Kind::Keys);
        v
    }
}

/// "Mac" on a Mac, "computer" elsewhere.
pub fn computer() -> &'static str {
    if cfg!(target_os = "macos") { "Mac" } else { "computer" }
}

/// Emitted when the deck is finished or skipped: the shell takes over.
pub struct Finished;

pub struct Options {
    /// The kunai server whose facts the cards show.
    pub server: String,
    /// Start at this card (0-based), the ones before it already done.
    pub start_at: usize,
    /// A picture's facts instead of reading the computer (examples/onboarding.rs).
    pub facts: Option<Facts>,
    /// Whether the Screen Recording card is in the deck.
    pub with_screen: bool,
}

impl Options {
    pub fn new(server: &str) -> Options {
        Options { server: server.to_string(), start_at: 0, facts: None, with_screen: facts::screen_status().is_some() }
    }
}

pub struct Onboarding {
    kinds: Vec<Kind>,
    /// The card in front once the current step has finished.
    front: usize,
    /// When each card was stamped done (None: not done, or passed with Later).
    stamped: Vec<Option<Instant>>,
    /// When each card left the deck.
    flicked: Vec<Option<Instant>>,
    /// When the stack started its last step forward.
    step_at: Option<Instant>,
    /// Between a stamp and its card leaving: another press waits.
    busy: bool,
    facts: Facts,
    mic_morph: Option<Instant>,
    screen_morph: Option<Instant>,
    access_morph: Option<Instant>,
    /// A permission was asked for and the deck is watching System Settings
    /// for the switch.
    screen_waiting: bool,
    access_waiting: bool,
    /// Why the microphone did not open, said under the card's words.
    mic_note: Option<String>,
    /// The deck is reading the microphone's permission until it moves.
    mic_watching: bool,
    /// Screen Recording was granted while this run was open, so it takes a
    /// restart to take effect.
    screen_restart: bool,
    opened: Instant,
    finished: bool,
    _tasks: Vec<Task<()>>,
}

impl EventEmitter<Finished> for Onboarding {}

impl Onboarding {
    pub fn new(opts: Options, cx: &mut Context<Self>) -> Self {
        let kinds = Kind::all(opts.with_screen);
        let n = kinds.len();
        let start = opts.start_at.min(n - 1);
        let now = Instant::now();
        let long_ago = now.checked_sub(Duration::from_secs(10)).unwrap_or(now);
        let mut stamped = vec![None; n];
        let mut flicked = vec![None; n];
        for i in 0..start {
            stamped[i] = Some(long_ago);
            flicked[i] = Some(long_ago);
        }
        let mut this = Onboarding {
            kinds,
            front: start,
            stamped,
            flicked,
            step_at: None,
            busy: false,
            facts: opts.facts.clone().unwrap_or_default(),
            mic_morph: None,
            screen_morph: None,
            access_morph: None,
            screen_waiting: false,
            access_waiting: false,
            mic_note: None,
            mic_watching: false,
            screen_restart: false,
            opened: now,
            finished: false,
            _tasks: Vec::new(),
        };
        if opts.facts.is_none() {
            let server = opts.server.clone();
            this._tasks.push(cx.spawn(async move |this, cx| {
                // The permissions first, on their own: they are local and
                // instant, and the microphone card must not wait on a server
                // that is slow to answer (or say "checking" while it does).
                let perms = cx.background_spawn(async { (facts::mic_status(), facts::screen_status(), facts::access_status()) }).await;
                let _ = this.update(cx, |this, cx| {
                    this.took_perms(perms);
                    cx.notify();
                });
                // Read again while something is missing, so installing
                // Claude Code or signing in with the card open turns its
                // lines green without a restart. Ends with the deck.
                loop {
                    let server = server.clone();
                    let read = cx.background_spawn(async move { facts::read(&server) }).await;
                    // The login line is advice nothing here can fix, so it is not waited on.
                    let all_ok = read.server.iter().take(1).chain(&read.claude).all(|c| c.ok);
                    let alive = this.update(cx, |this, cx| {
                        // Only what the server said: a permission may already
                        // have moved on since (asked for, or answered).
                        this.facts.server = read.server;
                        this.facts.claude = read.claude;
                        this.facts.read = true;
                        cx.notify();
                    });
                    if alive.is_err() || all_ok {
                        break;
                    }
                    cx.background_executor().timer(FACTS_AGAIN).await;
                }
            }));
        }
        this
    }

    /// The system's answer on the permissions, unless the deck is already
    /// asking for one (its own answer is newer).
    fn took_perms(&mut self, (mic, screen, access): (facts::Grant, Option<facts::Grant>, Option<facts::Grant>)) {
        if self.facts.mic == facts::Grant::NotYet && !self.mic_watching {
            self.facts.mic = mic;
            self.mic_note = facts::mic_refusal(mic);
        }
        if !self.screen_waiting && self.facts.screen != Some(facts::Grant::Granted) {
            self.facts.screen = screen;
        }
        if !self.access_waiting && self.facts.access != Some(facts::Grant::Granted) {
            self.facts.access = access;
        }
    }

    fn after(&mut self, wait: Duration, cx: &mut Context<Self>, then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static) {
        self._tasks.push(cx.spawn(async move |this, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            let _ = this.update(cx, |this, cx| then(this, cx));
        }));
    }

    /// Moves past the front card: `done` stamps it first (its dot turns
    /// green), otherwise (Later) it simply leaves.
    pub fn advance(&mut self, done: bool, cx: &mut Context<Self>) {
        if self.busy || self.front >= self.kinds.len() {
            return;
        }
        let i = self.front;
        if !done {
            return self.step(i, cx);
        }
        self.stamped[i] = Some(Instant::now());
        self.busy = true;
        cx.notify();
        let beat = if motion::reduced(cx) { Duration::ZERO } else { deck::BEAT };
        self.after(beat, cx, move |this, cx| this.step(i, cx));
    }

    fn step(&mut self, i: usize, cx: &mut Context<Self>) {
        let now = Instant::now();
        self.flicked[i] = Some(now);
        self.step_at = Some(now);
        self.front = i + 1;
        self.busy = false;
        crate::sound::swoosh();
        if self.front >= self.kinds.len() {
            // The last card is on its way out: the shell comes in behind it.
            let wait = if motion::reduced(cx) { Duration::ZERO } else { deck::FLICK.mul_f32(0.6) };
            self.after(wait, cx, |this, cx| this.finish(cx));
        }
        cx.notify();
    }

    /// Skip, or the last card done.
    pub fn finish(&mut self, cx: &mut Context<Self>) {
        if self.finished {
            return;
        }
        self.finished = true;
        crate::config::set_onboarded(true);
        cx.emit(Finished);
    }

    fn front_kind(&self) -> Option<Kind> {
        self.kinds.get(self.front).copied()
    }

    /// Whether anything is still moving, so a frame is asked for only then.
    fn moving(&self, cx: &App) -> bool {
        if motion::reduced(cx) {
            return false;
        }
        let within = |at: Option<Instant>, d: Duration| at.is_some_and(|a| a.elapsed() < d);
        self.front_kind() == Some(Kind::Mic)
            || self.stamped.iter().any(|s| within(*s, deck::STAMP))
            || self.flicked.iter().any(|s| within(*s, deck::FLICK))
            || within(self.step_at, deck::STEP)
            || within(self.mic_morph, deck::MORPH)
            || within(self.screen_morph, deck::MORPH)
            || within(self.access_morph, deck::MORPH)
    }

    /// Where the stack stands: the front card's index, fractional while it
    /// springs forward (and briefly past it, which is the spring).
    fn stack(&self, cx: &App) -> f32 {
        match self.step_at.and_then(|at| motion::progress(at, deck::STEP, motion::spring_step, cx)) {
            Some(e) => (self.front as f32 - 1.) + e,
            None => self.front as f32,
        }
    }

    /// A card `p` places behind the front (0 in front, 1 behind it, ...):
    /// its offset down, its scale and its opacity, between the design's
    /// three resting places, and on past the front while the spring overshoots.
    fn slot(p: f32) -> (f32, f32, f32) {
        const SLOTS: [(f32, f32, f32); 4] = [(0., 1., 1.), (16., 0.955, 1.), (30., 0.91, 0.85), (40., 0.87, 0.)];
        let p = p.clamp(-0.3, 3.);
        let i = (p.floor().max(0.) as usize).min(2);
        let f = p - i as f32;
        let (a, b) = (SLOTS[i], SLOTS[i + 1]);
        (motion::lerp(a.0, b.0, f), motion::lerp(a.1, b.1, f), motion::lerp(a.2, b.2, f).clamp(0., 1.))
    }

    fn render_card(&self, j: usize, at: Place, cx: &mut Context<Self>) -> AnyElement {
        let Place { dx, dy, s, alpha, content } = at;
        let t = theme::calm();
        let w = CARD_W * s;
        let h = CARD_H * s;
        let stamp = self.stamped[j]
            .map(|at| motion::progress(at, deck::STAMP, motion::ease_out_back, cx).unwrap_or(1.))
            .and_then(art::stamp);
        let body = (content > 0.01).then(|| {
            div()
                .absolute()
                .left(px((w - CARD_W) / 2.))
                .top_0()
                .w(px(CARD_W))
                .h(px(CARD_H))
                .opacity(content)
                .child(self.card_content(j, cx))
        });
        div()
            .absolute()
            .left(px((CARD_W - w) / 2. + dx))
            .top(px(ORIGIN_Y * (1. - s) + dy))
            .w(px(w))
            .h(px(h))
            .rounded(px(22. * s))
            .bg(t.box_bg)
            .border_1()
            .border_color(t.line)
            .shadow(art::card_shadow(0.55 + 0.45 * content))
            .opacity(alpha)
            .overflow_hidden()
            .children(body)
            .children(stamp)
            .into_any_element()
    }

    fn render_deck(&self, cx: &mut Context<Self>) -> AnyElement {
        let stack = self.stack(cx);
        let n = self.kinds.len();
        let mut resting: Vec<(f32, AnyElement)> = Vec::new();
        let mut leaving: Vec<AnyElement> = Vec::new();
        for j in self.front.saturating_sub(3)..(self.front + 3).min(n) {
            if j < self.front {
                let Some(at) = self.flicked[j] else { continue };
                let Some(e) = motion::progress(at, deck::FLICK, motion::ease_out, cx) else { continue };
                let fade = motion::progress(at, deck::FLICK_FADE, motion::ease_out, cx).unwrap_or(1.);
                let at = Place { dx: deck::FLICK_X * CARD_W * e, dy: deck::FLICK_Y * e, s: 1., alpha: 1. - fade, content: 1. };
                leaving.push(self.render_card(j, at, cx));
                continue;
            }
            let p = j as f32 - stack;
            if p > 3. {
                continue;
            }
            let (dy, s, alpha) = Self::slot(p);
            if alpha <= 0.01 {
                continue;
            }
            // Only the card coming to the front shows its words: behind, they
            // would be hidden anyway, and a button nobody can see must not
            // be pressable along the strip that peeks out.
            let content = (1. - p / 0.6).clamp(0., 1.);
            resting.push((p, self.render_card(j, Place { dx: 0., dy, s, alpha, content }, cx)));
        }
        // Back to front, so the front card is drawn last; the leaving card
        // goes over everything.
        resting.sort_by(|a, b| b.0.total_cmp(&a.0));
        div()
            .relative()
            .w(px(CARD_W))
            .h(px(CARD_H + PEEK))
            .children(resting.into_iter().map(|(_, e)| e))
            .children(leaving)
            .into_any_element()
    }

    fn render_dots(&self, cx: &App) -> AnyElement {
        let dots = (0..self.kinds.len()).map(|i| {
            let pop = self.stamped[i].map(|at| motion::progress(at, deck::STAMP, motion::ease_out_back, cx).unwrap_or(1.));
            art::dot(pop.is_some(), pop.unwrap_or(0.))
        });
        div().h(px(12.)).flex().items_center().gap(px(8.)).children(dots).into_any_element()
    }
}

impl Render for Onboarding {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        if self.moving(cx) {
            window.request_animation_frame();
        }
        let skip = div()
            .id("onb-skip")
            .px(px(10.))
            .py(px(4.))
            .rounded(px(6.))
            .text_size(px(13.))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(t.text3)
            .cursor_pointer()
            .hover(|s| s.text_color(t.text2))
            .on_click(cx.listener(|this, _, _, cx| this.finish(cx)))
            .child("Skip");
        // The empty top of the window moves it, as a title bar would.
        let drag = div()
            .id("onb-drag")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(52.))
            .on_mouse_down(MouseButton::Left, |ev: &MouseDownEvent, window, _| {
                if ev.click_count == 2 {
                    window.titlebar_double_click();
                } else {
                    window.start_window_move();
                }
            });
        div()
            .size_full()
            .relative()
            .bg(gpui::linear_gradient(
                180.,
                gpui::linear_color_stop(rgb(0xfbf8f2), 0.),
                gpui::linear_color_stop(rgb(0xece3d4), 1.),
            ))
            .child(drag)
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .child(art::brand())
                    .child(div().h(px(34.)))
                    .child(self.render_deck(cx))
                    .child(div().h(px(14.)))
                    .child(self.render_dots(cx))
                    .child(div().h(px(14.)))
                    .child(skip),
            )
            .children(crate::ui::wincontrols::render(window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stack_rests_where_the_design_puts_it() {
        assert_eq!(Onboarding::slot(0.), (0., 1., 1.));
        let (dy, s, _) = Onboarding::slot(1.);
        assert!((dy - 16.).abs() < 1e-4 && (s - 0.955).abs() < 1e-4);
        let (_, _, a) = Onboarding::slot(3.);
        assert!(a < 1e-4, "the fourth card waits unseen");
        // Halfway forward, a card is between its two places.
        let (dy, _, _) = Onboarding::slot(0.5);
        assert!((dy - 8.).abs() < 1e-4);
    }

    #[test]
    fn screen_recording_is_a_card_only_where_it_exists() {
        assert_eq!(Kind::all(true).len(), 6);
        assert_eq!(Kind::all(false).len(), 5);
        assert_eq!(*Kind::all(false).last().unwrap(), Kind::Keys);
    }
}
