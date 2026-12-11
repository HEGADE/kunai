// Each card of the welcome deck: its art, its words and its buttons, and the
// microphone request behind its Allow button (card 5's permission rows are
// perms.rs). The copy here is final; nothing on these cards says how long
// setup takes.

use super::facts::{self, Check, Grant};
use super::{Kind, Onboarding, art, computer};
use crate::theme;
use crate::ui::motion::{self, deck};
use gpui::{AnyElement, Context, Div, FontWeight, SharedString, div, prelude::*, px};
use std::time::{Duration, Instant};

/// How long a permission is waited on before the deck stops asking.
const GIVE_UP: Duration = Duration::from_secs(600);
/// Card 5's art, shorter than the others' to leave room for its rows.
const SHORT_ART: f32 = 150.;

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
                // Only the first line says whether the server answers; the
                // second (does it start at login) is advice, and titling the
                // card "not running" over a green "server running" tick
                // contradicted itself on every machine without a service.
                let running = self.facts.server.first().is_none_or(|c| c.ok);
                let title = if !self.facts.read || running {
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
                let switches = if self.perm_count() > 1 { "Two switches in macOS make it work." } else { "One switch in macOS makes it work." };
                let words = if keys.is_empty() {
                    plain("Point at it is off. Turn it on in Settings > Voice.")
                } else {
                    art::sentence(&format!("Hold {{keys}}, point, speak. {switches}"), &keys, t.text2)
                };
                let actions = if self.perms_done() { vec![self.next("Next", j, cx)] } else { vec![self.later_flush(j, cx)] };
                (
                    art::panel(true).h(px(SHORT_ART)).child(art::screen()),
                    "Point at anything".to_string(),
                    div().child(words).child(self.perm_rows(cx)),
                    actions,
                )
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
        // The card with the permission rows sits its buttons a little lower,
        // to give the rows their room.
        let bottom = if kind == Kind::Screen { 24. } else { 28. };
        let mut row = div().absolute().left(px(34.)).right(px(34.)).bottom(px(bottom)).flex().items_center().gap(px(10.));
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
        self.later_click(art::ghost("Later"), j, cx)
    }

    /// "Later" with its words at the card's left edge, in line with the
    /// permission rows' icons above it.
    fn later_flush(&self, j: usize, cx: &mut Context<Self>) -> AnyElement {
        self.later_click(art::ghost_flush("Later"), j, cx)
    }

    fn later_click(&self, button: gpui::Stateful<Div>, j: usize, cx: &mut Context<Self>) -> AnyElement {
        button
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
            Grant::Denied if cfg!(target_os = "macos") => vec![
                art::primary("Open System Settings")
                    .on_click(cx.listener(|this, _, _, cx| {
                        crate::privacy::open(crate::privacy::Pane::Microphone);
                        this.watch_mic(cx);
                    }))
                    .into_any_element(),
                self.later(j, cx),
            ],
            // Nothing here can change it: a restriction, or a system with no
            // settings page to send anyone to.
            Grant::Denied | Grant::Restricted => vec![self.next("Next", j, cx)],
        }
    }

    /// The microphone as the system now has it, with the sentence a refusal
    /// needs.
    fn set_mic(&mut self, g: Grant) {
        match g {
            Grant::Granted => self.granted_mic(),
            g => {
                self.facts.mic = g;
                self.mic_note = facts::mic_refusal(g);
            }
        }
    }

    /// Asks the system for the microphone: its prompt the first time, its
    /// standing answer after.
    fn ask_mic(&mut self, cx: &mut Context<Self>) {
        self.mic_note = None;
        self.facts.mic = Grant::Asking;
        cx.notify();
        self._tasks.push(cx.spawn(async move |this, cx| {
            let got = cx.background_spawn(async { facts::request_mic() }).await;
            let _ = this.update(cx, |this, cx| {
                match got {
                    Ok(g @ (Grant::Granted | Grant::Denied | Grant::Restricted)) => this.set_mic(g),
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

    /// Reads the microphone's permission until the person answers, either
    /// way: a refusal ends the wait as surely as a yes (waiting only on a yes
    /// is what left the card on "Waiting for your answer" for good once the
    /// prompt was refused).
    fn watch_mic(&mut self, cx: &mut Context<Self>) {
        // Only one watch at a time: Open System Settings can be pressed again.
        if self.mic_watching {
            return;
        }
        self.mic_watching = true;
        // While System Settings is open after a refusal, the card keeps its
        // button; the prompt's own wait shows as waiting.
        let was = self.facts.mic;
        self.poll(
            cx,
            facts::mic_status,
            move |this, g| {
                let settled = match g {
                    Grant::Granted => true,
                    // Still the refusal the watch started from: System
                    // Settings is open and the switch not yet turned.
                    Grant::Denied | Grant::Restricted => g != was,
                    _ => false,
                };
                if settled {
                    this.mic_watching = false;
                    this.set_mic(g);
                }
                settled
            },
            |this| {
                this.mic_watching = false;
                this.set_mic(facts::mic_status());
            },
        );
    }

    /// Asks `read` (off the UI thread) every `deck::POLL` until `done` says
    /// so, the deck is gone, or ten minutes pass, when `gave_up` is told.
    pub(super) fn poll(
        &mut self,
        cx: &mut Context<Self>,
        read: fn() -> Grant,
        done: impl Fn(&mut Self, Grant) -> bool + 'static,
        gave_up: fn(&mut Self),
    ) {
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
            let _ = this.update(cx, |this, cx| {
                gave_up(this);
                cx.notify();
            });
        }));
    }
}

/// How far a pill's pop has got: 1 when it was there from the start.
pub(super) fn morph(at: Option<Instant>, cx: &gpui::App) -> f32 {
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
