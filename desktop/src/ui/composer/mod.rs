// The message box (Calm, "C1 Quiet"): only what you type; + and the
// permission mode on the left; the account, the model and one Stop/Send button
// on the right.
//
// Enter sends, Shift+Enter starts a new line. The one button is Stop while a
// turn runs and the field is empty, and Send whenever there is text (a prompt
// sent mid-turn is queued by the server).

mod bar;
mod edit;
mod extras;
mod field;
mod menu;
mod paste;
mod send;
mod sheet;
pub(crate) mod voice;
pub use sheet::chevron;

use crate::api::wire::Attachment;
use crate::assets::icon;
use crate::model::{Conversation, LoopRun};
use crate::theme;
use crate::ui::brand::Brand;
use extras::Staged;
use field::{Field, FieldElement};
use gpui::{
    App, BoxShadow, ClipboardItem, Context, CursorStyle, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    FontWeight, IntoElement, KeyBinding, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    Render, ExternalPaths, ScrollEvent, SharedString, UTF16Selection, Window, actions, div, font, hsla, point,
    prelude::*, px, rgb, svg,
};
use std::cell::OnceCell;
use std::ops::Range;
use std::sync::Once;
pub use voice::OpenVoiceSettings;

#[derive(Clone, Debug)]
pub enum ComposerEvent {
    Send(String),
    /// A prompt with the files staged beside it (already uploaded).
    SendWith { text: String, attachments: Vec<Attachment> },
    Stop,
    /// A model family from the model menu ("opus").
    SetModel(String),
    /// A model from ANOTHER provider's group in the model menu: move the
    /// session onto that account or provider, then run this model there.
    SwitchModel { account: String, model: String },
    /// A reasoning effort from the model menu ("high").
    SetEffort(String),
    /// A permission mode from the settings menu ("acceptEdits").
    SetMode(String),
    /// An account or provider from the account menu: move the session there
    /// (or, on the new-session box, start it there).
    SetAccount(String),
    /// The account menu opened: a moment to read each account's quota.
    AccountsOpened,
    /// The model menu opened: a moment to re-read what a provider serves.
    ModelsOpened,
    /// The loop bar's Stop.
    StopLoop,
    /// Something to tell the person: a file that could not be attached, and
    /// the server's sentence saying why.
    Error(String, Option<String>),
}

/// What the two menus offer and which entries are current. The app fills it
/// in, because the model labels carry versions only the server knows.
#[derive(Clone, Debug, Default)]
pub struct Choices {
    /// The model menu, one group per provider the machine has, headed by its
    /// mark. The group the session is on lists (family or model id, label);
    /// picking in another group moves the session there.
    pub groups: Vec<ModelGroup>,
    /// Whose mark sits on the model button.
    pub brand: Brand,
    pub model: String,
    pub effort: String,
    /// Empty hides the settings menu's current mode (nothing known yet).
    pub mode: String,
    /// The placeholder: "Reply to kunai..." in a conversation, an invitation on a new one.
    pub placeholder: &'static str,
    /// The session runs on a provider (Codex, Grok): `models` are the real
    /// model ids it serves, and effort is not offered, since the provider's
    /// model never sees a Claude reasoning level.
    pub provider: bool,
    /// The new-session box: no session yet, so a pick in another group only
    /// chooses where it will start, and nothing is said to switch.
    pub new_session: bool,
    /// Every account and provider on the machine, in the server's order. The
    /// account button shows only when there is a choice.
    pub accounts: Vec<AccountChoice>,
    /// The one the session runs on (or the new session will start on); while
    /// a move is under way, the one it is moving to.
    pub account: String,
    /// A move to `account` is under way.
    pub moving: bool,
}

/// One row of the account menu.
#[derive(Clone, Debug, Default)]
pub struct AccountChoice {
    pub name: String,
    pub brand: Brand,
    /// How much of its shortest quota window is used, when that is known.
    pub used: Option<f64>,
    /// The state of an account with no quota to show ("Signed out"), in the
    /// server's own two words.
    pub status: Option<String>,
}

/// One provider's models in the model menu.
#[derive(Clone, Debug, Default)]
pub struct ModelGroup {
    pub brand: Brand,
    /// The heading: "Claude", or the provider's name ("GLM", "Codex").
    pub title: String,
    /// The account or provider a pick in this group moves the session to.
    pub account: String,
    /// (id, label): ("opus", "Opus 5.5") for Claude, ("glm-5.4", "glm-5.4") for a provider.
    pub models: Vec<(String, String)>,
    /// The session's own group: a pick here only changes the model.
    pub current: bool,
}

/// "xhigh" -> "X-High"; None for "" (the server's default, shown as nothing).
pub fn effort_label(id: &str) -> Option<String> {
    EFFORTS.iter().find(|e| e.0 == id).map(|e| e.1.to_string())
}

/// The web's EFFORTS (web/src/lib/models.ts).
const EFFORTS: [(&str, &str, &str); 5] = [
    ("low", "Low", ""),
    ("medium", "Medium", ""),
    ("high", "High", ""),
    ("xhigh", "X-High", ""),
    ("max", "Max", "Deepest reasoning"),
];

/// The web's PERMISSION_MODES (web/src/lib/permissions.ts), same words.
const MODES: [(&str, &str, &str); 5] = [
    ("default", "Ask", "Stops for every tool call"),
    ("auto", "Auto", "Runs safe actions, asks about the rest"),
    ("acceptEdits", "Accept edits", "Writes files without asking"),
    ("plan", "Plan", "Reads and plans, changes nothing"),
    ("bypassPermissions", "Yolo mode", "Never asks, not even about risky commands"),
];

const YOLO: &str = "bypassPermissions";

/// What Yolo is written in: the border, the caret and the words being typed,
/// so nobody composes a message without seeing it. A deeper step of the warning
/// hue than the dot colour, because here it carries prose: 5.7:1 on the box.

/// The pill's word for a mode: the web's `modePill`, a word rather than a
/// label, since "Accept edits" does not fit beside the model.
fn mode_word(id: &str) -> Option<&'static str> {
    match id {
        "acceptEdits" => Some("Edits"),
        YOLO => Some("Yolo"),
        _ => MODES.iter().find(|m| m.0 == id).map(|m| m.1),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Menu {
    Model,
    Mode,
    Account,
    Context,
    /// The effort bars' own menu, on the New session sheet only (sheet.rs).
    Effort,
}

actions!(
    kunai_composer,
    [
        Backspace,
        Delete,
        DeleteWordLeft,
        DeleteWordRight,
        DeleteToLineStart,
        DeleteToLineEnd,
        Undo,
        Redo,
        TextStart,
        TextEnd,
        SelectTextStart,
        SelectTextEnd,
        Left,
        Right,
        Up,
        Down,
        WordLeft,
        WordRight,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectWordLeft,
        SelectWordRight,
        SelectAll,
        Home,
        End,
        SelectHome,
        SelectEnd,
        Paste,
        Cut,
        Copy,
        Newline,
        Submit,
    ]
);

const CONTEXT: &str = "KunaiComposer";
const FIELD_SIZE: f32 = 16.5;
const FIELD_LINE: f32 = 16.5 * 1.6;

/// Binds the composer's keys. Called on first render, so the window needs
/// nothing; safe to call again.
pub fn bind_keys(cx: &mut App) {
    static ONCE: Once = Once::new();
    let mut first = false;
    ONCE.call_once(|| first = true);
    if !first {
        return;
    }
    cx.bind_keys(keymap(cfg!(target_os = "macos")));
    voice::bind_keys(cx);
}

/// The field's keys, a Mac text field's on a Mac and the usual Ctrl ones
/// elsewhere. Every editing key a person reaches for has to be here: GPUI does
/// nothing with a key no binding claims (a Mac's own text system would have
/// turned Cmd+Backspace into "delete to the start of the line"; here it was
/// simply dropped), so a missing line is a key that silently does nothing.
fn keymap(mac: bool) -> Vec<KeyBinding> {
    let c = Some(CONTEXT);
    let mut keys = vec![
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("shift-backspace", Backspace, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new("left", Left, c),
        KeyBinding::new("right", Right, c),
        KeyBinding::new("up", Up, c),
        KeyBinding::new("down", Down, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        KeyBinding::new("shift-up", SelectUp, c),
        KeyBinding::new("shift-down", SelectDown, c),
        KeyBinding::new("home", Home, c),
        KeyBinding::new("end", End, c),
        KeyBinding::new("shift-home", SelectHome, c),
        KeyBinding::new("shift-end", SelectEnd, c),
        KeyBinding::new("enter", Submit, c),
        KeyBinding::new("shift-enter", Newline, c),
    ];
    if mac {
        keys.extend([
            KeyBinding::new("cmd-a", SelectAll, c),
            KeyBinding::new("cmd-c", Copy, c),
            KeyBinding::new("cmd-x", Cut, c),
            KeyBinding::new("cmd-v", Paste, c),
            KeyBinding::new("alt-left", WordLeft, c),
            KeyBinding::new("alt-right", WordRight, c),
            KeyBinding::new("alt-shift-left", SelectWordLeft, c),
            KeyBinding::new("alt-shift-right", SelectWordRight, c),
            KeyBinding::new("alt-backspace", DeleteWordLeft, c),
            // Option+Fn+Delete: the word after the cursor.
            KeyBinding::new("alt-delete", DeleteWordRight, c),
            KeyBinding::new("cmd-backspace", DeleteToLineStart, c),
            // Cmd+Fn+Delete.
            KeyBinding::new("cmd-delete", DeleteToLineEnd, c),
            KeyBinding::new("cmd-left", Home, c),
            KeyBinding::new("cmd-right", End, c),
            KeyBinding::new("cmd-shift-left", SelectHome, c),
            KeyBinding::new("cmd-shift-right", SelectEnd, c),
            KeyBinding::new("cmd-up", TextStart, c),
            KeyBinding::new("cmd-down", TextEnd, c),
            KeyBinding::new("cmd-shift-up", SelectTextStart, c),
            KeyBinding::new("cmd-shift-down", SelectTextEnd, c),
            KeyBinding::new("cmd-z", Undo, c),
            KeyBinding::new("cmd-shift-z", Redo, c),
            // The Emacs keys every Mac text field answers.
            KeyBinding::new("ctrl-a", Home, c),
            KeyBinding::new("ctrl-e", End, c),
            KeyBinding::new("ctrl-k", DeleteToLineEnd, c),
            KeyBinding::new("ctrl-b", Left, c),
            KeyBinding::new("ctrl-f", Right, c),
            KeyBinding::new("ctrl-p", Up, c),
            KeyBinding::new("ctrl-n", Down, c),
            KeyBinding::new("ctrl-d", Delete, c),
            KeyBinding::new("ctrl-h", Backspace, c),
        ]);
    } else {
        keys.extend([
            KeyBinding::new("ctrl-a", SelectAll, c),
            KeyBinding::new("ctrl-c", Copy, c),
            KeyBinding::new("ctrl-x", Cut, c),
            KeyBinding::new("ctrl-v", Paste, c),
            KeyBinding::new("ctrl-left", WordLeft, c),
            KeyBinding::new("ctrl-right", WordRight, c),
            KeyBinding::new("ctrl-shift-left", SelectWordLeft, c),
            KeyBinding::new("ctrl-shift-right", SelectWordRight, c),
            KeyBinding::new("ctrl-backspace", DeleteWordLeft, c),
            KeyBinding::new("ctrl-delete", DeleteWordRight, c),
            KeyBinding::new("ctrl-shift-backspace", DeleteToLineStart, c),
            KeyBinding::new("ctrl-shift-delete", DeleteToLineEnd, c),
            KeyBinding::new("ctrl-home", TextStart, c),
            KeyBinding::new("ctrl-end", TextEnd, c),
            KeyBinding::new("ctrl-shift-home", SelectTextStart, c),
            KeyBinding::new("ctrl-shift-end", SelectTextEnd, c),
            KeyBinding::new("ctrl-z", Undo, c),
            KeyBinding::new("ctrl-shift-z", Redo, c),
            KeyBinding::new("ctrl-y", Redo, c),
        ]);
    }
    keys
}

pub struct Composer {
    choices: Choices,
    menu: Option<Menu>,
    /// The menu a click outside just closed, and when: a click on its own
    /// button closes it first, and must not then open it again.
    closed: Option<(Menu, std::time::Instant)>,
    running: bool,
    model_label: String,
    effort_label: Option<String>,
    field: Field,
    focus: OnceCell<FocusHandle>,
    /// A single line of text and nothing else (an answer typed into a
    /// question); Enter emits Send.
    bare: Option<&'static str>,
    /// The server uploads go to. None hides attaching (a new session starts
    /// without files, as on the web).
    server: Option<String>,
    /// The session the box belongs to; staged files are dropped on a switch.
    session: Option<crate::model::Id>,
    staged: Vec<Staged>,
    /// The paste chip opened to read (paste.rs), by id.
    open_paste: Option<u64>,
    /// Context window in use and its size, for the meter.
    context: (i64, i64),
    loop_run: Option<LoopRun>,
    /// Auto-failover's line: (under way, what to say). See extras.
    failover: Option<(bool, String)>,
    /// The failover note last dismissed, so it stays gone until a new one.
    failover_dismissed: Option<String>,
    /// The mic: a hold in progress, its words, a failure to show (voice.rs).
    voice: voice::Mic,
    /// The New session sheet (sheet.rs): drawn inside the shell's composer,
    /// which owns the outer edge and the destination line under it.
    embedded: bool,
}

impl EventEmitter<ComposerEvent> for Composer {}

impl Composer {
    pub fn new() -> Self {
        Self {
            choices: Choices::default(),
            menu: None,
            closed: None,
            running: false,
            model_label: String::new(),
            effort_label: None,
            field: Field::default(),
            focus: OnceCell::new(),
            bare: None,
            server: None,
            session: None,
            staged: Vec::new(),
            open_paste: None,
            context: (0, 0),
            loop_run: None,
            failover: None,
            failover_dismissed: None,
            voice: voice::Mic::default(),
            embedded: false,
        }
    }

    /// The New session box: the sheet of the approved design, its menus
    /// dropping below their buttons, the account left to the shell's
    /// destination line.
    pub fn embedded() -> Self {
        Self { embedded: true, ..Self::new() }
    }

    /// A one-line answer box: just the text, Enter to submit.
    pub fn bare(placeholder: &'static str) -> Self {
        Self { bare: Some(placeholder), ..Self::new() }
    }

    /// Where files are uploaded; set once the app knows its server.
    pub fn set_server(&mut self, server: Option<String>, cx: &mut Context<Self>) {
        self.server = server;
        cx.notify();
    }

    /// What the box shows from the open session: the context meter and the
    /// loop bar. Files staged for another session are dropped.
    pub fn set_conversation_state(&mut self, c: &Conversation, cx: &mut Context<Self>) {
        if self.session != c.id {
            self.session = c.id.clone();
            self.staged.clear();
        }
        self.context = (c.context_tokens, c.context_window);
        self.loop_run = c.loop_run.clone();
        self.failover = c.failover.clone();
        cx.notify();
    }

    pub fn set_choices(&mut self, choices: Choices, cx: &mut Context<Self>) {
        self.choices = choices;
        cx.notify();
    }

    fn toggle(&mut self, which: Menu, cx: &mut Context<Self>) {
        let just_closed = matches!(self.closed, Some((m, at)) if m == which && at.elapsed().as_millis() < 300);
        self.menu = if self.menu == Some(which) || just_closed { None } else { Some(which) };
        self.closed = None;
        cx.notify();
    }

    pub fn set_state(&mut self, running: bool, model_label: String, effort_label: Option<String>, cx: &mut Context<Self>) {
        self.running = running;
        self.model_label = model_label;
        self.effort_label = effort_label;
        cx.notify();
    }

    /// What is typed so far.
    pub fn text(&self) -> &str {
        &self.field.content
    }

    /// Replaces the text, with the cursor at the end (editing a queued prompt).
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.field.record(field::EditKind::Other);
        self.field.content = text.replace("\r\n", "\n");
        let end = self.field.content.len();
        self.field.selected = end..end;
        self.field.reversed = false;
        self.field.marked = None;
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus_handle(cx), cx);
    }
}

impl Default for Composer {
    fn default() -> Self {
        Self::new()
    }
}

impl Focusable for Composer {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.focus.get_or_init(|| cx.focus_handle()).clone()
    }
}

fn icon_button(id: &'static str, name: &'static str, size: f32) -> gpui::Stateful<gpui::Div> {
    let t = theme::calm();
    div()
        .id(id)
        .size(px(36.))
        .rounded(px(11.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(theme::calm().sunk))
        .child(svg().path(icon(name)).size(px(size)).text_color(t.text2))
}

impl Composer {
    /// The keys and pointer handlers of the text field, shared by the full box
    /// and the bare one.
    fn field_area(&self, cx: &mut Context<Self>) -> gpui::Div {
        let focus = self.focus_handle(cx);
        self.voice_keys(div(), cx)
            .key_context(CONTEXT)
            .track_focus(&focus)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::delete_word_right))
            .on_action(cx.listener(Self::delete_to_line_start))
            .on_action(cx.listener(Self::delete_to_line_end))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::text_start))
            .on_action(cx.listener(Self::text_end))
            .on_action(cx.listener(Self::select_text_start))
            .on_action(cx.listener(Self::select_text_end))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            // The menu bar's Edit items, which are the app's and not the box's.
            .on_action(cx.listener(|this, _: &crate::menus::Undo, w, cx| this.undo(&Undo, w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::Redo, w, cx| this.redo(&Redo, w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::Cut, w, cx| this.cut(&Cut, w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::Copy, w, cx| this.copy(&Copy, w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::Paste, w, cx| this.paste(&Paste, w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::SelectAll, w, cx| this.select_all(&SelectAll, w, cx)))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::submit))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_scroll(cx.listener(Self::on_scroll))
            .font_family(theme::SANS)
    }

    fn field_element(&self, placeholder: &'static str, size: f32, line: f32, cx: &mut Context<Self>) -> FieldElement {
        let t = theme::calm();
        let ink: gpui::Hsla = if self.bare.is_none() && self.choices.mode == YOLO {
            theme::calm().yolo.into()
        } else if self.embedded {
            theme::astra().ink.into()
        } else {
            t.text.into()
        };
        let mut text_font = font(theme::SANS);
        text_font.weight = FontWeight::NORMAL;
        FieldElement {
            composer: cx.entity(),
            font: text_font,
            font_size: px(size),
            line_height: px(line),
            color: ink,
            placeholder: SharedString::new_static(placeholder),
            placeholder_color: if self.embedded { theme::astra().placeholder.into() } else { theme::calm().placeholder.into() },
            // The New session draft's caret is clay, as the design draws it.
            cursor_color: if self.voice.listening() || (self.embedded && self.choices.mode != YOLO) { rgb(voice::CLAY).into() } else { ink },
            selection_color: hsla(217. / 360., 0.7, 0.55, 0.22),
            interim_color: rgb(voice::INTERIM).into(),
        }
    }
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        bind_keys(cx);
        let t = theme::calm();
        if let Some(placeholder) = self.bare {
            let field = self.field_element(placeholder, 14., 21., cx);
            return self.field_area(cx).w_full().text_size(px(14.)).line_height(px(21.)).py(px(3.)).child(field).into_any_element();
        }
        let uploading = self.staged.iter().any(|s| s.attachment.is_none());
        let has_text = !self.field.content.trim().is_empty() || !self.staged.is_empty() || !self.field.pastes.is_empty();
        let stop = self.running && !has_text;
        // Send dims while the mic is held: what is said is never sent by itself.
        let listening = self.voice.listening();
        let send_enabled = (stop || (has_text && !uploading)) && !listening;

        let field = self.field_element(
            if self.choices.placeholder.is_empty() { "Reply to kunai\u{2026}" } else { self.choices.placeholder },
            if self.embedded { sheet::DRAFT_SIZE } else { FIELD_SIZE },
            if self.embedded { sheet::DRAFT_LINE } else { FIELD_LINE },
            cx,
        );

        let yolo = self.choices.mode == YOLO;

        let action = send::button(stop, send_enabled, listening, self.embedded, window, cx)
            .on_click(cx.listener(move |this, _, window, cx| {
                if listening {
                    return;
                }
                if stop {
                    cx.emit(ComposerEvent::Stop);
                } else {
                    this.send(window, cx);
                }
            }));

        let mut shadow = vec![
            BoxShadow {
                color: hsla(40. / 360., 0.33, 0.18, 0.04 * t.shadow),
                offset: point(px(0.), px(1.)),
                blur_radius: px(2.),
                spread_radius: px(0.),
                inset: false,
            },
            BoxShadow {
                color: hsla(40. / 360., 0.33, 0.18, 0.07 * t.shadow),
                offset: point(px(0.), px(4.)),
                blur_radius: px(14.),
                spread_radius: px(0.),
                inset: false,
            },
        ];

        let ring = self.voice_ring();
        if let Some((_, r)) = &ring {
            shadow.push(r.clone());
        }
        let attach = self.server.is_some();
        let chips = (!self.staged.is_empty() || !self.field.pastes.is_empty()).then(|| self.render_chips(cx));
        if self.embedded {
            return self.render_sheet(field, action, chips, cx);
        }
        let loop_bar = self.loop_run.clone().map(|l| self.render_loop_bar(&l, cx));
        let failover = self.failover.clone().and_then(|(deciding, text)| self.render_failover(deciding, text, cx));

        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .px(px(28.))
            .pt(px(6.))
            .pb(px(18.))
            .children(loop_bar)
            .children(failover)
            .children(self.render_voice_note(cx))
            .child(
                div()
                    .id("composer-box")
                    .relative()
                    .w_full()
                    .max_w(px(760.))
                    .bg(t.box_bg)
                    .border_1()
                    .border_color(if let Some((line, _)) = ring { line } else if yolo { theme::calm().yolo } else { theme::calm().comp_line })
                    .rounded(px(22.))
                    .shadow(shadow)
                    // Files dropped on the box are attached.
                    .when(attach, |d| {
                        d.drag_over::<ExternalPaths>(|s, _, _, _| s.border_color(theme::calm().accent)).on_drop(
                            cx.listener(|this, paths: &ExternalPaths, _, cx| this.attach_paths(paths.paths().to_vec(), cx)),
                        )
                    })
                    .children(chips)
                    .child(self.field_area(cx).pt(px(18.)).px(px(20.)).pb(px(6.)).min_h(px(66.)).text_size(px(FIELD_SIZE)).line_height(px(FIELD_LINE)).child(field))
                    .child(self.render_bar(action, cx)),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Action, KeyContext, Keymap, Keystroke};

    /// What `keys` does in the composer, resolved the way the window does:
    /// against the whole keymap, the app's global bindings included, with
    /// the composer focused inside the shell.
    fn resolve(map: &Keymap, keys: &'static str) -> Option<String> {
        let stack = [KeyContext::parse("Shell").unwrap(), KeyContext::parse(CONTEXT).unwrap()];
        let (found, _) = map.bindings_for_input(&[Keystroke::parse(keys).unwrap()], &stack);
        found.first().map(|b| b.action().name().to_string())
    }

    fn check(mac: bool, want: &[(&'static str, &dyn Action)]) {
        let mut map = Keymap::new(keymap(mac));
        // The app's own Cmd/Ctrl shortcuts (app.rs), which a field's keys
        // must win against.
        map.add_bindings([KeyBinding::new(if mac { "cmd-k" } else { "ctrl-k" }, Copy, None)]);
        for (keys, action) in want {
            assert_eq!(resolve(&map, keys).as_deref(), Some(action.name()), "{keys} on {}", if mac { "a Mac" } else { "Linux" });
        }
    }

    #[test]
    fn mac_text_keys_reach_the_field() {
        check(
            true,
            &[
                ("cmd-backspace", &DeleteToLineStart),
                ("alt-backspace", &DeleteWordLeft),
                ("alt-delete", &DeleteWordRight),
                ("delete", &Delete),
                ("cmd-delete", &DeleteToLineEnd),
                ("cmd-left", &Home),
                ("cmd-right", &End),
                ("cmd-shift-left", &SelectHome),
                ("cmd-shift-right", &SelectEnd),
                ("alt-left", &WordLeft),
                ("alt-shift-right", &SelectWordRight),
                ("cmd-up", &TextStart),
                ("cmd-down", &TextEnd),
                ("cmd-shift-up", &SelectTextStart),
                ("cmd-shift-down", &SelectTextEnd),
                ("cmd-a", &SelectAll),
                ("cmd-z", &Undo),
                ("cmd-shift-z", &Redo),
                ("ctrl-a", &Home),
                ("ctrl-e", &End),
                ("ctrl-k", &DeleteToLineEnd),
            ],
        );
    }

    #[test]
    fn linux_text_keys_reach_the_field() {
        check(
            false,
            &[
                ("ctrl-backspace", &DeleteWordLeft),
                ("ctrl-delete", &DeleteWordRight),
                ("ctrl-shift-backspace", &DeleteToLineStart),
                ("ctrl-shift-delete", &DeleteToLineEnd),
                ("home", &Home),
                ("shift-end", &SelectEnd),
                ("ctrl-home", &TextStart),
                ("ctrl-shift-end", &SelectTextEnd),
                ("ctrl-a", &SelectAll),
                ("ctrl-z", &Undo),
                ("ctrl-shift-z", &Redo),
                ("ctrl-y", &Redo),
            ],
        );
    }
}
