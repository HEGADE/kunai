// Settings > Voice, its Talk and Speech to text groups: the keys held to
// talk, and the Deepgram key the mic in the box uses (voicetab.rs lays the
// tab out).
//
// The key is pasted once and checked against Deepgram before it is kept (a
// key Deepgram refuses is refused here, while it is still on screen). It is
// kept on this computer only (src/voice/key.rs) and never shown again: the
// row names it by its last four characters, with its actions in a menu: Test
// asks Deepgram again; Remove forgets it everywhere it could be.

use super::rows;
use super::SettingsView;
use crate::ui::shell::input::{InputEvent, TextInput};
use crate::voice::{self, VoiceError, key};
use super::keyrec::{self, Pressed};
use gpui::{AnyElement, Context, Entity, FocusHandle, KeyDownEvent, ModifiersChangedEvent, Window, div, prelude::*};

#[derive(Default)]
pub struct State {
    /// The paste field, while adding a key.
    input: Option<Entity<TextInput>>,
    /// Checking with Deepgram, saving, or removing.
    busy: Option<&'static str>,
    /// The last check's answer: (good, sentence).
    said: Option<(bool, String)>,
    /// Where the key went, once saved this run.
    stored: Option<key::Stored>,
    /// Waiting for the hold keys to be pressed.
    recording: bool,
    /// Why the last hold keys could not be taken (said under Talk).
    hold_error: Option<String>,
    focus: Option<FocusHandle>,
    /// A modifier pressed alone while recording.
    rec: crate::hotkey::spec::Recorder,
}

/// The saved key's menu (Test, Remove), keyed like a row menu.
const KEY_MENU: &str = "voice-key-menu";

impl SettingsView {
    /// The mic's "Add a voice key in Settings": this tab, with the paste
    /// field open and the keyboard in it.
    pub fn open_voice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go(super::Tab::Voice, cx);
        if key::end().is_none() {
            self.start_voice_key(window, cx);
        }
    }

    fn start_voice_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_flows(cx);
        let input = self.voice.input.get_or_insert_with(|| {
            let i = cx.new(|cx| TextInput::new("Paste your Deepgram API key", cx).secret());
            cx.subscribe(&i, |this, _, ev: &InputEvent, cx| match ev {
                InputEvent::Submit => this.save_voice_key(cx),
                InputEvent::Cancel => this.cancel_voice_key(cx),
                InputEvent::Changed => cx.notify(),
                _ => {}
            })
            .detach();
            i
        });
        input.update(cx, |i, cx| {
            i.set_text("", cx);
            i.focus(window, cx);
        });
        self.voice.said = None;
        cx.notify();
    }

    fn cancel_voice_key(&mut self, cx: &mut Context<Self>) {
        if let Some(i) = self.voice.input.take() {
            i.update(cx, |i, cx| i.set_text("", cx));
        }
        cx.notify();
    }

    /// Checks the pasted key with Deepgram, then keeps it.
    fn save_voice_key(&mut self, cx: &mut Context<Self>) {
        let Some(input) = self.voice.input.clone() else { return };
        let k = input.read(cx).text().trim().to_string();
        if k.is_empty() || self.voice.busy.is_some() {
            return;
        }
        self.voice.busy = Some("Checking\u{2026}");
        self.voice.said = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let check = {
                let k = k.clone();
                cx.background_spawn(async move { voice::deepgram::check_key(&k) }).await
            };
            // A refused key is not kept. An unreachable Deepgram is not the
            // key's fault: it is kept, and the row says it was not checked.
            let note = match check {
                Err(VoiceError::BadKey) => {
                    let _ = this.update(cx, |this, cx| {
                        this.voice.busy = None;
                        this.voice.said = Some((false, "Deepgram refused this key. Check it was copied whole.".into()));
                        cx.notify();
                    });
                    return;
                }
                Ok(()) => None,
                Err(e) => Some(format!("Saved, but not checked: {}", e.explain().0)),
            };
            let save = cx.update(|cx| key::save(k, cx));
            let saved = save.await;
            let _ = this.update(cx, |this, cx| {
                this.voice.busy = None;
                match saved {
                    Ok(where_) => {
                        let checked = note.is_none();
                        let mut said = note.unwrap_or_else(|| "Deepgram accepted the key.".into());
                        // Where it went, when that is not where it was meant
                        // to go: said plainly, with the store's reason.
                        if let key::Stored::File { refused } = &where_ {
                            said = format!("{said} {}.", key::kept_in_file(refused));
                        }
                        this.voice.stored = Some(where_);
                        this.voice.input = None;
                        this.voice.said = Some((checked, said));
                        crate::ui::shell::toast::success(cx, "Voice key saved", None);
                    }
                    Err(e) => this.voice.said = Some((false, format!("Could not keep the key on this computer: {e}"))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn test_voice_key(&mut self, cx: &mut Context<Self>) {
        if self.voice.busy.is_some() {
            return;
        }
        self.voice.busy = Some("Testing\u{2026}");
        self.voice.said = None;
        cx.notify();
        let load = key::load(cx);
        cx.spawn(async move |this, cx| {
            let res = match load.await {
                None => Err("The key could not be read from this computer. Add it again.".to_string()),
                Some(k) => match cx.background_spawn(async move { voice::deepgram::check_key(&k) }).await {
                    Ok(()) => Ok(()),
                    Err(VoiceError::BadKey) => Err("Deepgram refused this key. Add a new one.".into()),
                    Err(e) => Err(e.explain().0),
                },
            };
            let _ = this.update(cx, |this, cx| {
                this.voice.busy = None;
                this.voice.said = Some(match res {
                    Ok(()) => (true, "Deepgram accepted the key.".into()),
                    Err(e) => (false, e),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn remove_voice_key(&mut self, cx: &mut Context<Self>) {
        self.voice.busy = Some("Removing\u{2026}");
        cx.notify();
        let task = key::remove(cx);
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |this, cx| {
                this.voice.busy = None;
                this.voice.stored = None;
                this.voice.said = res.err().map(|e| (false, format!("Removed here, but the password store said: {e}")));
                cx.notify();
            });
        })
        .detach();
    }

    fn take_hold_key(&mut self, keys: String, cx: &mut Context<Self>) {
        // A modifier alone is watched for; anything else is answered in the box.
        if let Err(e) = crate::hotkey::set_voice(&keys) {
            self.voice.hold_error = Some(format!("{} is not available: {e}", crate::hotkey::display(&keys)));
            return self.voice_recording(false, cx);
        }
        let mut config = crate::config::load();
        config.voice_hold_key = keys;
        if let Err(e) = crate::config::save(&config) {
            self.voice.hold_error = Some(format!("Could not save the keys: {e}"));
        }
        voice::hold_key_changed();
        self.voice_recording(false, cx);
    }

    fn voice_recording(&mut self, on: bool, cx: &mut Context<Self>) {
        if on {
            self.close_flows(cx);
            self.voice.hold_error = None;
        }
        self.voice.recording = on;
        self.voice.rec.reset();
        keyrec::listening(on);
        cx.notify();
    }

    /// Talk: the keys held to talk, and how it works (or why it does not).
    pub(super) fn render_talk(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let group = rows::group().child(self.render_hold_key(window, cx));
        let note = if let Some(e) = &self.voice.hold_error {
            rows::bad_note(e.clone())
        } else if self.voice.recording {
            rows::note(keyrec::hint(true), None)
        } else {
            keyrec::watch_problem(&voice::hold_key())
                .unwrap_or_else(|| rows::note("Hold it, say it, let go. The words type into the reply box.", None))
        };
        rows::section("Talk", None, div().flex().flex_col().child(group).child(note)).into_any_element()
    }

    /// Speech to text: the Deepgram key, and where the audio goes.
    pub(super) fn render_speech(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let end = key::end();
        let busy = self.voice.busy;
        let adding = self.voice.input.is_some();

        // The key: which one, by its last four, and ONE thing beside it. A
        // saved key's Test and Remove share a menu, since a value
        // with two links after it was what made the row unreadable.
        let value: AnyElement = match (&end, busy) {
            (_, Some(b)) => rows::busy("voice-busy", b).into_any_element(),
            (Some(e), None) => rows::mono(key::masked(e)).into_any_element(),
            (None, None) => rows::quiet("Not set").into_any_element(),
        };
        let menu_open = self.menu.as_deref() == Some(KEY_MENU);
        let action: Option<AnyElement> = if busy.is_some() || adding {
            None
        } else if end.is_some() {
            Some(rows::more("voice-key-more", menu_open, cx.listener(|this, _, _, cx| this.toggle_menu(KEY_MENU, cx))).into_any_element())
        } else {
            Some(rows::link("voice-add", "Paste key", cx.listener(|this, _, window, cx| this.start_voice_key(window, cx))).into_any_element())
        };
        let entries = vec![
            rows::Item::new("test", "Test the key"),
            rows::Item::new("remove", "Remove the key").danger().sep(),
        ];
        let menu = self.row_menu(KEY_MENU, entries, cx, |this, v, cx| match v.as_str() {
            "test" => this.test_voice_key(cx),
            "remove" => this.remove_voice_key(cx),
            _ => {}
        });
        let key_row = rows::row(true)
            .relative()
            .child(rows::label("Deepgram key"))
            .child(super::voicetab::value_col().child(value).children(action))
            .children(menu);
        let mut group = rows::group().child(key_row);
        if let Some(input) = self.voice.input.clone() {
            let can = busy.is_none() && !input.read(cx).text().trim().is_empty();
            group = group.child(
                rows::flow_row()
                    .child(self.field(&input, window, cx).flex_1().min_w_0())
                    .child(rows::button("voice-save", "Save", can, cx.listener(|this, _, _, cx| this.save_voice_key(cx))))
                    .child(rows::cancel("voice-cancel", cx.listener(|this, _, _, cx| this.cancel_voice_key(cx)))),
            );
        }

        let note = match &self.voice.said {
            Some((false, s)) => rows::bad_note(s.clone()),
            Some((true, s)) => rows::note(s.clone(), None),
            None => {
                let place = match &self.voice.stored {
                    Some(key::Stored::File { .. }) => "in a private file only you can read".to_string(),
                    Some(key::Stored::System) => format!("in {}", key::store_name()),
                    None if end.is_some() && key::in_file() => "in a private file only you can read".to_string(),
                    None => format!("in {}", key::store_name()),
                };
                rows::note(
                    format!(
                        "Audio goes to Deepgram only while you hold the key, and nothing is recorded. The key stays on this computer, {place}."
                    ),
                    None,
                )
            }
        };
        rows::section("Speech to text", None, div().flex().flex_col().child(group).child(note)).into_any_element()
    }

    /// The keys held to talk, recorded by pressing them, like the quick
    /// panel's shortcut.
    fn render_hold_key(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let current = voice::hold_key();
        let focus = self.voice.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        if self.voice.recording {
            focus.focus(window, cx);
        }
        let recording = self.voice.recording;
        let shown = if recording {
            "Press keys\u{2026}".to_string()
        } else if current.is_empty() {
            "Off".to_string()
        } else {
            crate::hotkey::display(&current)
        };
        let keycap = rows::keycap(shown, recording);
        let action = if recording {
            rows::link("voice-key-cancel", "Cancel", cx.listener(|this, _, _, cx| this.voice_recording(false, cx)))
        } else {
            rows::link("voice-key-change", "Change", cx.listener(|this, _, _, cx| this.voice_recording(true, cx)))
        };
        rows::row(true)
            .id("voice-key-row")
            .track_focus(&focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                if !this.voice.recording {
                    return;
                }
                cx.stop_propagation();
                if ev.keystroke.key == "escape" && !ev.keystroke.modifiers.modified() {
                    return this.voice_recording(false, cx);
                }
                match keyrec::from_key(ev) {
                    Pressed::Wait => {}
                    Pressed::Take(s) => this.take_hold_key(s, cx),
                    Pressed::Refuse(why) => {
                        this.voice.rec.key();
                        this.voice.hold_error = Some(why);
                        cx.notify();
                    }
                }
            }))
            .on_modifiers_changed(cx.listener(|this, ev: &ModifiersChangedEvent, _, cx| {
                if !this.voice.recording {
                    return;
                }
                if let Some(s) = keyrec::from_modifiers(&mut this.voice.rec, ev) {
                    this.take_hold_key(s, cx);
                }
            }))
            .child(rows::label("Hold to talk"))
            .child(super::voicetab::value_col().child(keycap).child(action))
    }
}
