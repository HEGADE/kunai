// One hold of the mic for the card: the same live session the composer's mic
// uses (crate::voice), with the words kept in a string of their own rather
// than typed into a box. It outlives the overlay on purpose: the overlay goes
// the moment the key comes up, and the last words arrive a moment after.

use super::card::{BARS, CardView};
use crate::voice::{self, session::{Event, Hold}, transcript::Dictation};
use std::time::Instant;

pub struct Listen {
    hold: Option<Hold>,
    dictation: Dictation,
    text: String,
    levels: [f32; BARS],
    since: Instant,
    error: Option<String>,
    /// Nothing more will come: released and finished, failed, or never started.
    done: bool,
    released: bool,
}

impl Default for Listen {
    fn default() -> Self {
        Listen {
            hold: None,
            dictation: Dictation::new("", 0),
            text: String::new(),
            levels: [0.; BARS],
            since: Instant::now(),
            error: None,
            done: false,
            released: false,
        }
    }
}

impl Listen {
    /// Starts listening with the voice key (None: no key could be read, so
    /// the picture goes alone).
    pub fn start(&mut self, key: Option<String>) {
        if self.released {
            // Let go before the key was read: there was nothing to hear.
            self.done = true;
            return;
        }
        match key {
            Some(k) => self.hold = Some(voice::start(k)),
            None => self.done = true,
        }
    }

    /// Takes what the mic and the server sent since the last call.
    pub fn pump(&mut self) {
        let Some(hold) = &self.hold else { return };
        for ev in hold.drain() {
            match ev {
                Event::Listening => {}
                Event::Level(l) => {
                    self.levels.rotate_left(1);
                    self.levels[BARS - 1] = l;
                }
                Event::Interim(t) => {
                    self.dictation.set_interim(&mut self.text, &t);
                }
                Event::Final(t) => {
                    self.dictation.push_final(&mut self.text, &t);
                }
                Event::Error(e) => {
                    eprintln!("kunai: capture voice: {e:?}");
                    self.error = Some(e.explain().0);
                }
                Event::Done => self.done = true,
            }
        }
    }

    /// The key came up: stop listening, keep the words, wait for the last.
    pub fn release(&mut self) {
        self.released = true;
        match &self.hold {
            Some(h) => h.release(),
            None => self.done = true,
        }
    }

    /// Escape: the mic closes at once and nothing is kept.
    pub fn discard(&mut self) {
        if let Some(h) = self.hold.take() {
            h.discard();
        }
        self.done = true;
    }

    pub fn done(&self) -> bool {
        self.done
    }

    /// Everything said, the unsettled tail kept as heard.
    pub fn words(&mut self) -> String {
        self.dictation.finish(&mut self.text);
        self.text.trim().to_string()
    }

    /// The card's live part, over `base` (who it is going to, the key).
    pub fn view(&self, base: &CardView) -> CardView {
        let (finals, interim) = match self.dictation.interim_range() {
            Some(r) => (self.text[..r.start].to_string(), self.text[r].to_string()),
            None => (self.text.clone(), String::new()),
        };
        CardView {
            finals,
            interim,
            levels: self.levels,
            secs: self.since.elapsed().as_secs(),
            error: self.error.clone(),
            ..base.clone()
        }
    }
}
