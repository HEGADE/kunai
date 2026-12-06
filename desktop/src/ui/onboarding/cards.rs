// Each card of the welcome deck: its art, its words and its buttons, and the
// two permission requests behind the Allow buttons. The copy here is final;
// nothing on these cards says how long setup takes.

use super::facts::{self, Check, Grant};
use super::{Kind, Onboarding, art, computer};
use crate::theme;
use crate::ui::motion::{self, deck};
use gpui::{AnyElement, Context, Div, FontWeight, SharedString, div, prelude::*, px};
use std::time::{Duration, Instant};

const PRIVACY_MIC: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone";
const PRIVACY_SCREEN: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture";
/// How long a permission is waited on before the deck stops asking.
const GIVE_UP: Duration = Duration::from_secs(600);

impl Onboarding {
    /// Card `j`'s face, laid out at the front card's full size.
    pub(super) fn card_content(&self, j: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let kind = self.kinds[j];
        let active = j == self.front && !self.busy;
        let (art, title, body, actions) = match kind {
            Kind::Welcome => (
                art::panel(false).child(art::sun()),
                "Welcome to kunai".to_string(),
                plain("Your coding agents on every machine you own, and one window onto all of them."),
                vec![self.next("Begin", j, cx)],
            ),
            Kind::Machine => {
                let ok = self.facts.server.iter().all(|c| c.ok);
                let title = if !self.facts.read || ok {
                    format!("It runs on this {}", computer())
                } else {
                    "kunai is not running yet".to_string()
                };
                (
                    art::panel(false).child(art::checks(self.read(&self.facts.server))),
                    title,
                    plain("Your agents keep working with the window closed. kunai already checked this one."),
                    vec![self.next("Next", j, cx)],
                )
            }
            Kind::Claude => {
                let ok = self.facts.claude.iter().all(|c| c.ok);
                let title = if !self.facts.read || ok { "Claude is signed in" } else { "Claude is not ready yet" };
                (
                    art::panel(false).child(art::checks(self.read(&self.facts.claude))),
                    title.to_string(),
                    plain("kunai drives the Claude Code you already use, on your own accounts."),
                    vec![self.next("Next", j, cx)],
                )
            }
            Kind::Mic => {
                // The waveform moves only while this card is in front.
                let secs = if j == self.front && !motion::reduced(cx) { self.opened.elapsed().as_secs_f32() } else { 0.35 };
                let mut body = plain("Hold the mic, say it, let go. kunai listens only while you hold.");
                if let Some(note) = &self.mic_note {
                    body = body.child(note_line(note));
                }
                (art::panel(false).child(art::wave(secs)), "Talk instead of typing".to_string(), body, self.mic_actions(j, cx))
            }
            Kind::Screen => {
                let keys = art::keys_of(&crate::config::load().capture_shortcut);
                let mut body = if keys.is_empty() {
                    plain("Point at it is off. Turn it on in Settings > This app, then point, speak, and kunai gets the picture and your words.")
                } else {
                    art::sentence("Hold {keys}, point, speak. kunai gets the picture and your words.", &keys, t.text2)
                };
                if self.facts.screen == Some(Grant::Asking) {
                    body = body.child(note_line("Turn on kunai in System Settings > Privacy & Security > Screen Recording."));
                } else if self.screen_restart {
                    body = body.child(note_line("It takes effect once kunai restarts."));
                }
                (art::panel(true).child(art::screen()), "Point at anything".to_string(), body, self.screen_actions(j, cx))
            }
            Kind::Keys => {
                let shortcut = crate::config::load().quick_shortcut;
                let (pic, body) = if shortcut.is_empty() {
                    (
                        art::panel(false).child(art::keys_art(crate::config::default_shortcut())),
                        plain("Turn on the quick panel's key in Settings > This app to see every session, answer one, or start another."),
                    )
                } else {
                    let shown = crate::hotkey::display(&shortcut);
                    (
                        art::panel(false).child(art::keys_art(&shortcut)),
                        plain(format!("Press {shown} anywhere to see every session, answer one, or start another.")),
                    )
                };
                (pic, "One key for everything".to_string(), body, vec![self.next("Start working", j, cx)])
            }
        };
        let counter = div()
            .ml_auto()
            .font_family(theme::MONO)
            .text_size(px(12.))
            .text_color(t.text3)
            .child(SharedString::from(format!("{} / {}", j + 1, self.kinds.len())));
        let mut row = div().absolute().left(px(34.)).right(px(34.)).bottom(px(28.)).flex().items_center().gap(px(10.));
        // Behind the front card, or while it is being stamped, its buttons
        // are pictures, not buttons.
        if !active {
            row = row.occlude();
        }
        div()
            .size_full()
            .relative()
            .px(px(34.))
            .pt(px(32.))
            .child(art)
            .child(
                div()
                    .mt(px(22.))
                    .font_family(theme::SERIF)
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(28.))
                    .line_height(px(32.))
                    .text_color(t.text)
                    .child(SharedString::from(title)),
            )
            .child(body.mt(px(10.)))
            .child(row.children(actions).child(counter))
            .into_any_element()
    }

    fn read<'a>(&self, lines: &'a [Check]) -> Option<&'a [Check]> {
        self.facts.read.then_some(lines)
    }

    /// A card's main button: stamps it and moves on. Only the front card's
    /// answers, so a press on one already leaving cannot finish the next.
    fn next(&self, label: &'static str, j: usize, cx: &mut Context<Self>) -> AnyElement {
        art::primary(label)
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.front == j {
                    this.advance(true, cx)
                }
            }))
            .into_any_element()
    }

    fn later(&self, j: usize, cx: &mut Context<Self>) -> AnyElement {
        art::ghost("Later")
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.front == j {
                    this.advance(false, cx)
                }
            }))
            .into_any_element()
    }

    fn mic_actions(&self, j: usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        match self.facts.mic {
            Grant::Granted => vec![art::pill("Microphone on", morph(self.mic_morph, cx)), self.next("Next", j, cx)],
            Grant::NotYet => vec![
                art::primary("Allow microphone").on_click(cx.listener(|this, _, _, cx| this.ask_mic(cx))).into_any_element(),
                self.later(j, cx),
            ],
            Grant::Asking => vec![waiting("Waiting for your answer\u{2026}"), self.later(j, cx)],
            Grant::Denied => vec![
                art::primary("Open System Settings")
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.open_url(PRIVACY_MIC);
                        this.watch_mic(cx);
                    }))
                    .into_any_element(),
                self.later(j, cx),
            ],
        }
    }

    fn screen_actions(&self, j: usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        match self.facts.screen.unwrap_or_default() {
            Grant::Granted if self.screen_restart => vec![
                art::pill("Screen Recording on", morph(self.screen_morph, cx)),
                art::primary("Restart kunai").on_click(cx.listener(|this, _, _, cx| this.restart(cx))).into_any_element(),
            ],
            Grant::Granted => vec![art::pill("Screen Recording on", morph(self.screen_morph, cx)), self.next("Next", j, cx)],
            Grant::NotYet | Grant::Denied => vec![
                art::primary("Allow Screen Recording").on_click(cx.listener(|this, _, _, cx| this.ask_screen(cx))).into_any_element(),
                self.later(j, cx),
            ],
            Grant::Asking => vec![waiting("Waiting for System Settings\u{2026}"), self.later(j, cx)],
        }
    }

    /// Opens the microphone for a moment, which is what makes the system ask.
    fn ask_mic(&mut self, cx: &mut Context<Self>) {
        self.mic_note = None;
        self.facts.mic = Grant::Asking;
        cx.notify();
        self._tasks.push(cx.spawn(async move |this, cx| {
            let got = cx.background_spawn(async { facts::request_mic() }).await;
            let _ = this.update(cx, |this, cx| {
                match got {
                    Ok(Grant::Granted) => this.granted_mic(),
                    Ok(Grant::Denied) => {
                        this.facts.mic = Grant::Denied;
                        this.mic_note = Some(if cfg!(target_os = "macos") {
                            "macOS refused the microphone. Allow kunai in Privacy & Security.".into()
                        } else {
                            "The system refused the microphone.".into()
                        });
                    }
                    // The system's prompt is up: its answer is read as it comes.
                    Ok(_) => this.watch_mic(cx),
                    Err(why) => {
                        this.facts.mic = Grant::NotYet;
                        this.mic_note = Some(why);
                    }
                }
                cx.notify();
            });
        }));
    }

    fn granted_mic(&mut self) {
        self.facts.mic = Grant::Granted;
        self.mic_morph = Some(Instant::now());
        self.mic_note = None;
    }

    /// Reads the microphone's permission until the person answers.
    fn watch_mic(&mut self, cx: &mut Context<Self>) {
        self.poll(cx, facts::mic_status, |this, g| match g {
            Grant::Granted => {
                this.granted_mic();
                true
            }
            _ => false,
        });
    }

    /// Asks for Screen Recording, then watches System Settings for the switch.
    fn ask_screen(&mut self, cx: &mut Context<Self>) {
        self.facts.screen = Some(Grant::Asking);
        cx.notify();
        self._tasks.push(cx.spawn(async move |this, cx| {
            let got = cx.background_spawn(async { facts::request_screen() }).await;
            let _ = this.update(cx, |this, cx| {
                if got == Grant::Granted {
                    this.granted_screen(false);
                } else {
                    cx.open_url(PRIVACY_SCREEN);
                    this.poll(cx, || facts::screen_status().unwrap_or_default(), |this, g| {
                        let yes = g == Grant::Granted;
                        if yes {
                            this.granted_screen(true);
                        }
                        yes
                    });
                }
                cx.notify();
            });
        }));
    }

    fn granted_screen(&mut self, restart: bool) {
        self.facts.screen = Some(Grant::Granted);
        self.screen_morph = Some(Instant::now());
        self.screen_restart = restart;
    }

    fn restart(&mut self, cx: &mut Context<Self>) {
        // Come back to the card after this one.
        let mut c = crate::config::load();
        c.onboarded = false;
        c.onboarding_card = self.front + 1;
        let _ = crate::config::save(&c);
        facts::restart(cx);
    }

    /// Asks `read` (off the UI thread) every `deck::POLL` until `done` says
    /// so, the deck is gone, or ten minutes pass.
    fn poll(&mut self, cx: &mut Context<Self>, read: fn() -> Grant, done: impl Fn(&mut Self, Grant) -> bool + 'static) {
        let started = Instant::now();
        self._tasks.push(cx.spawn(async move |this, cx| {
            while started.elapsed() < GIVE_UP {
                cx.background_executor().timer(deck::POLL).await;
                let g = cx.background_spawn(async move { read() }).await;
                let Ok(stop) = this.update(cx, |this, cx| {
                    let stop = done(this, g);
                    if stop {
                        cx.notify();
                    }
                    stop
                }) else {
                    return;
                };
                if stop {
                    return;
                }
            }
        }));
    }
}

/// How far a pill's pop has got: 1 when it was there from the start.
fn morph(at: Option<Instant>, cx: &gpui::App) -> f32 {
    at.and_then(|a| motion::progress(a, deck::MORPH, motion::ease_out_back, cx)).unwrap_or(1.)
}

fn plain(text: impl Into<SharedString>) -> Div {
    let t = theme::calm();
    div().text_size(px(14.5)).line_height(px(23.)).text_color(t.text2).child(text.into())
}

/// A quiet sentence under a card's words: what to do about a permission.
fn note_line(text: impl Into<SharedString>) -> Div {
    let t = theme::calm();
    div().w_full().mt(px(6.)).text_size(px(12.5)).line_height(px(18.)).text_color(t.ask).child(text.into())
}

/// A button's place while the system has the question.
fn waiting(label: &'static str) -> AnyElement {
    let t = theme::calm();
    div().h(px(40.)).px(px(4.)).flex().items_center().text_size(px(14.)).text_color(t.text3).child(label).into_any_element()
}
