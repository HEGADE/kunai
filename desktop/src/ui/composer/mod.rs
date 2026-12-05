// The message box (Calm, "C1 Quiet"): only what you type; + and settings on
// the left; the model as plain text and one Stop/Send button on the right.
//
// Enter sends, Shift+Enter starts a new line. The one button is Stop while a
// turn runs and the field is empty, and Send whenever there is text (a prompt
// sent mid-turn is queued by the server).

mod extras;
mod field;

use crate::api::wire::Attachment;
use crate::assets::icon;
use crate::model::{Conversation, LoopRun};
use crate::theme;
use crate::ui::brand::{self, Brand};
use extras::Staged;
use field::{Field, FieldElement};
use gpui::{
    App, BoxShadow, ClipboardItem, Context, CursorStyle, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    FontWeight, IntoElement, KeyBinding, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    Render, ExternalPaths, ScrollEvent, SharedString, UTF16Selection, Window, actions, anchored, deferred, div, font, hsla, point,
    prelude::*, px, rgb, rgba, svg, Anchor,
};
use std::cell::OnceCell;
use std::ops::Range;
use std::sync::Once;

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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Menu {
    Model,
    Mode,
    Context,
}

actions!(
    kunai_composer,
    [
        Backspace,
        Delete,
        DeleteWordLeft,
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
const PLACEHOLDER: u32 = 0x8f8b82;
const BOX_LINE: u32 = 0xdcd8ce;

/// Binds the composer's keys. Called on first render, so the window needs
/// nothing; safe to call again.
pub fn bind_keys(cx: &mut App) {
    static ONCE: Once = Once::new();
    let mut first = false;
    ONCE.call_once(|| first = true);
    if !first {
        return;
    }
    let c = Some(CONTEXT);
    let mac = cfg!(target_os = "macos");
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
            KeyBinding::new("cmd-left", Home, c),
            KeyBinding::new("cmd-right", End, c),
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
        ]);
    }
    cx.bind_keys(keys);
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
    /// Context window in use and its size, for the meter.
    context: (i64, i64),
    loop_run: Option<LoopRun>,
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
            context: (0, 0),
            loop_run: None,
        }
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

    /// A menu that opens upward from its button, as the box sits at the bottom.
    fn render_menu(&self, which: Menu, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme::calm();
        let heading = |label: &'static str| {
            div().px(px(10.)).pt(px(8.)).pb(px(4.)).text_size(px(11.5)).font_weight(FontWeight::MEDIUM).text_color(t.text3).child(label)
        };
        let row = |id: String, label: String, hint: &str, on: bool, ev: ComposerEvent, warn: bool| {
            div()
                .id(SharedString::from(id))
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(8.))
                .cursor_pointer()
                .hover(|s| s.bg(theme::calm().sunk))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if warn { t.ask } else { t.text })
                                .child(label),
                        )
                        .when(!hint.is_empty(), |d| d.child(div().text_size(px(12.)).text_color(t.text3).child(hint.to_string()))),
                )
                .child(div().w(px(16.)).when(on, |d| d.child(svg().path(icon("check")).size(px(15.)).text_color(t.text))))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.menu = None;
                    cx.emit(ev.clone());
                    cx.notify();
                }))
        };
        // Scrolls rather than running off the window once a machine has
        // several providers' models in it.
        let mut list = div()
            .id("composer-menu")
            .max_h(px(560.))
            .overflow_y_scroll()
            .w(px(296.))
            .p(px(4.))
            .rounded(px(12.))
            .bg(t.box_bg)
            .border_1()
            .border_color(t.line)
            .shadow_lg()
            .flex()
            .flex_col()
            .on_mouse_down_out(cx.listener(move |this, _, _, cx| {
                this.menu = None;
                this.closed = Some((which, std::time::Instant::now()));
                cx.notify();
            }));
        match which {
            Menu::Model => {
                // One provider: the menu reads as it always has. Several: a
                // group each, headed by its mark, the session's own first.
                let single = self.choices.groups.len() <= 1;
                for (gi, g) in self.choices.groups.iter().enumerate() {
                    if gi > 0 {
                        list = list.child(div().my(px(4.)).mx(px(6.)).h(px(1.)).bg(t.line));
                    }
                    if single {
                        list = list.child(heading(if self.choices.provider { "Model served by this provider" } else { "Model" }));
                    } else {
                        list = list.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(7.))
                                .px(px(10.))
                                .pt(px(8.))
                                .pb(px(4.))
                                .child(brand::mark(g.brand, 14.))
                                .child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(t.text2).child(g.title.clone()))
                                .when(!g.current && !self.choices.new_session, |d| {
                                    d.child(div().text_size(px(11.5)).text_color(t.text3).child("switches the session"))
                                }),
                        );
                    }
                    for (id, label) in &g.models {
                        let on = g.current && self.choices.model == *id;
                        let ev = if g.current {
                            ComposerEvent::SetModel(id.clone())
                        } else {
                            ComposerEvent::SwitchModel { account: g.account.clone(), model: id.clone() }
                        };
                        list = list.child(row(format!("m-{gi}-{id}"), label.clone(), "", on, ev, false));
                    }
                    if g.models.is_empty() {
                        list = list.child(div().px(px(10.)).py(px(6.)).text_size(px(13.)).text_color(t.text3).child("Loading models\u{2026}"));
                    }
                }
                // Effort is a Claude setting; a provider's model never sees it.
                if !self.choices.provider {
                    // One segmented row rather than five: effort is a dial, and
                    // a list of five made the menu taller than a window could
                    // show, cutting off its last choice.
                    let mut seg = div().mx(px(6.)).mb(px(4.)).p(px(3.)).rounded(px(9.)).bg(t.sunk).flex().gap(px(2.));
                    for (id, label, _) in EFFORTS {
                        let on = self.choices.effort == id;
                        let ev = ComposerEvent::SetEffort(id.into());
                        seg = seg.child(
                            div()
                                .id(SharedString::from(format!("e-{id}")))
                                .flex_1()
                                .h(px(26.))
                                .rounded(px(7.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .when(on, |d| d.bg(theme::calm().box_bg).text_color(theme::calm().text).shadow_sm())
                                .when(!on, |d| d.text_color(theme::calm().text2).hover(|s| s.text_color(theme::calm().text)))
                                .child(label)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.menu = None;
                                    cx.emit(ev.clone());
                                    cx.notify();
                                })),
                        );
                    }
                    list = list.child(div().my(px(4.)).mx(px(6.)).h(px(1.)).bg(t.line)).child(heading("Effort")).child(seg);
                }
            }
            Menu::Mode => {
                list = list.child(heading("Permissions"));
                for (id, label, hint) in MODES {
                    let on = self.choices.mode == id;
                    list = list.child(row(format!("p-{id}"), label.into(), hint, on, ComposerEvent::SetMode(id.into()), id == YOLO));
                }
            }
            Menu::Context => return self.render_context_menu(cx).into_any_element(),
        }
        let anchor = if which == Menu::Model { Anchor::BottomRight } else { Anchor::BottomLeft };
        let corner = div().absolute().top_0();
        let corner = if which == Menu::Model { corner.right_0() } else { corner.left_0() };
        corner.child(
            deferred(anchored().anchor(anchor).snap_to_window_with_margin(px(8.)).child(div().mb(px(6.)).child(list)))
                .priority(2),
        )
        .into_any_element()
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

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus_handle(cx));
        cx.notify();
    }

    fn selection_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_selection_changed(&self.focus_handle(cx));
        cx.notify();
    }

    fn move_to(&mut self, offset: usize, keep_goal: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.field.move_to(offset);
        if !keep_goal {
            self.field.goal_x = None;
        }
        self.selection_changed(window, cx);
    }

    fn select_to(&mut self, offset: usize, keep_goal: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.field.select_to(offset);
        if !keep_goal {
            self.field.goal_x = None;
        }
        self.selection_changed(window, cx);
    }

    fn insert(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let range = self.field.marked.clone().unwrap_or(self.field.selected.clone());
        self.field.replace(range, text);
        self.changed(window, cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.field.selected.is_empty() {
            let c = self.field.cursor();
            self.field.select_to(self.field.prev_boundary(c));
        }
        self.insert("", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.field.selected.is_empty() {
            let c = self.field.cursor();
            self.field.select_to(self.field.next_boundary(c));
        }
        self.insert("", window, cx);
    }

    fn delete_word_left(&mut self, _: &DeleteWordLeft, window: &mut Window, cx: &mut Context<Self>) {
        if self.field.selected.is_empty() {
            let c = self.field.cursor();
            self.field.select_to(self.field.prev_word(c));
        }
        self.insert("", window, cx);
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.field.selected.is_empty() { self.field.prev_boundary(self.field.cursor()) } else { self.field.selected.start };
        self.move_to(to, false, window, cx);
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.field.selected.is_empty() { self.field.next_boundary(self.field.cursor()) } else { self.field.selected.end };
        self.move_to(to, false, window, cx);
    }

    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.vertical(-1);
        self.move_to(to, true, window, cx);
    }

    fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.vertical(1);
        self.move_to(to, true, window, cx);
    }

    fn word_left(&mut self, _: &WordLeft, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.prev_word(self.field.cursor());
        self.move_to(to, false, window, cx);
    }

    fn word_right(&mut self, _: &WordRight, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.next_word(self.field.cursor());
        self.move_to(to, false, window, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.prev_boundary(self.field.cursor());
        self.select_to(to, false, window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.next_boundary(self.field.cursor());
        self.select_to(to, false, window, cx);
    }

    fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.vertical(-1);
        self.select_to(to, true, window, cx);
    }

    fn select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.vertical(1);
        self.select_to(to, true, window, cx);
    }

    fn select_word_left(&mut self, _: &SelectWordLeft, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.prev_word(self.field.cursor());
        self.select_to(to, false, window, cx);
    }

    fn select_word_right(&mut self, _: &SelectWordRight, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.next_word(self.field.cursor());
        self.select_to(to, false, window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.field.move_to(0);
        self.select_to(self.field.content.len(), false, window, cx);
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.line_start(self.field.cursor());
        self.move_to(to, false, window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.line_end(self.field.cursor());
        self.move_to(to, false, window, cx);
    }

    fn select_home(&mut self, _: &SelectHome, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.line_start(self.field.cursor());
        self.select_to(to, false, window, cx);
    }

    fn select_end(&mut self, _: &SelectEnd, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.field.line_end(self.field.cursor());
        self.select_to(to, false, window, cx);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else { return };
        // A screenshot on the clipboard is attached, as the web does; text
        // pastes as text.
        if self.server.is_some() && self.bare.is_none() {
            let images: Vec<gpui::Image> = item
                .entries()
                .iter()
                .filter_map(|e| if let gpui::ClipboardEntry::Image(img) = e { Some(img.clone()) } else { None })
                .collect();
            let paths: Vec<std::path::PathBuf> = item
                .entries()
                .iter()
                .filter_map(|e| if let gpui::ClipboardEntry::ExternalPaths(p) = e { Some(p.paths().to_vec()) } else { None })
                .flatten()
                .collect();
            if !images.is_empty() || !paths.is_empty() {
                for img in images {
                    self.attach_image(img, cx);
                }
                self.attach_paths(paths, cx);
                return;
            }
        }
        if let Some(text) = item.text() {
            self.insert(&text.replace("\r\n", "\n"), window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.field.selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.field.content[self.field.selected.clone()].to_string()));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.field.selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.field.content[self.field.selected.clone()].to_string()));
            self.insert("", window, cx);
        }
    }

    fn newline(&mut self, _: &Newline, window: &mut Window, cx: &mut Context<Self>) {
        self.insert("\n", window, cx);
    }

    fn submit(&mut self, _: &Submit, window: &mut Window, cx: &mut Context<Self>) {
        // Enter while composing confirms the composition, not the message.
        if self.field.marked.is_some() {
            return;
        }
        self.send(window, cx);
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.field.content.trim().to_string();
        // A bare line is a field in somebody else's form: Enter submits that
        // form, and what was typed stays until the form takes it.
        if self.bare.is_some() {
            cx.emit(ComposerEvent::Send(text));
            return;
        }
        // A file still uploading would be left behind; Send waits for it.
        if self.staged.iter().any(|s| s.attachment.is_none()) {
            return;
        }
        let attachments: Vec<Attachment> = self.staged.iter().filter_map(|s| s.attachment.clone()).collect();
        if text.is_empty() && attachments.is_empty() {
            return;
        }
        self.field = Field::default();
        self.staged.clear();
        self.changed(window, cx);
        if attachments.is_empty() {
            cx.emit(ComposerEvent::Send(text));
        } else {
            cx.emit(ComposerEvent::SendWith { text, attachments });
        }
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.field.selecting = true;
        window.focus(&self.focus_handle(cx), cx);
        let ix = self.field.index_for_screen(ev.position);
        if ev.modifiers.shift {
            self.select_to(ix, false, window, cx);
        } else if ev.click_count == 2 {
            let start = self.field.prev_word(self.field.next_boundary(ix).min(self.field.content.len()));
            let end = self.field.next_word(start);
            self.field.move_to(start);
            self.select_to(end, false, window, cx);
        } else if ev.click_count >= 3 {
            let start = self.field.line_start(ix);
            let end = self.field.line_end(ix);
            self.field.move_to(start);
            self.select_to(end, false, window, cx);
        } else {
            self.move_to(ix, false, window, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.field.selecting = false;
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.field.selecting {
            let ix = self.field.index_for_screen(ev.position);
            self.select_to(ix, false, window, cx);
        }
    }

    fn on_scroll(&mut self, ev: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let dy = ev.delta.pixel_delta(px(FIELD_LINE)).y;
        self.field.scroll_y = (self.field.scroll_y - dy).max(px(0.));
        cx.notify();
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

impl EntityInputHandler for Composer {
    fn text_for_range(&mut self, range_utf16: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let range = self.field.range_from_utf16(&range_utf16);
        actual.replace(self.field.range_to_utf16(&range));
        Some(self.field.content[range].to_string())
    }

    fn selected_text_range(&mut self, _ignore_disabled: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.field.range_to_utf16(&self.field.selected), reversed: self.field.reversed })
    }

    fn set_selected_text_range(&mut self, range_utf16: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.field.selected = self.field.range_from_utf16(&range_utf16);
        self.field.reversed = false;
        self.selection_changed(window, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.field.content.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.field.marked.as_ref().map(|r| self.field.range_to_utf16(r))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.marked = None;
        self.changed(window, cx);
    }

    fn replace_text_in_range(&mut self, range_utf16: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.field.range_from_utf16(r))
            .or(self.field.marked.clone())
            .unwrap_or(self.field.selected.clone());
        // The platform delivers Enter as text when no binding claims it; a
        // field whose Enter sends must never take it as a newline that way.
        if text == "\n" || text == "\r" {
            return;
        }
        self.field.replace(range, text);
        self.changed(window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        new_selected_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.field.range_from_utf16(r))
            .or(self.field.marked.clone())
            .unwrap_or(self.field.selected.clone());
        self.field.content.replace_range(range.clone(), text);
        self.field.marked = if text.is_empty() { None } else { Some(range.start..range.start + text.len()) };
        let start16 = self.field.offset_to_utf16(range.start);
        let len16 = text.encode_utf16().count();
        self.field.selected = new_selected_utf16
            .map(|s| self.field.range_from_utf16(&(start16 + s.start.min(len16)..start16 + s.end.min(len16))))
            .unwrap_or_else(|| range.start + text.len()..range.start + text.len());
        self.field.reversed = false;
        self.changed(window, cx);
    }

    fn bounds_for_range(&mut self, range_utf16: Range<usize>, _bounds: gpui::Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<gpui::Bounds<Pixels>> {
        let range = self.field.range_from_utf16(&range_utf16);
        self.field.screen_bounds(range)
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let ix = self.field.index_for_screen(p);
        Some(self.field.offset_to_utf16(ix))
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
        div()
            .key_context(CONTEXT)
            .track_focus(&focus)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word_left))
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
        let mut text_font = font(theme::SANS);
        text_font.weight = FontWeight::NORMAL;
        FieldElement {
            composer: cx.entity(),
            font: text_font,
            font_size: px(size),
            line_height: px(line),
            color: t.text.into(),
            placeholder: SharedString::new_static(placeholder),
            placeholder_color: rgb(PLACEHOLDER).into(),
            cursor_color: t.text.into(),
            selection_color: hsla(217. / 360., 0.7, 0.55, 0.22),
        }
    }
}

impl Render for Composer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        bind_keys(cx);
        let t = theme::calm();
        if let Some(placeholder) = self.bare {
            let field = self.field_element(placeholder, 14., 21., cx);
            return self.field_area(cx).w_full().text_size(px(14.)).line_height(px(21.)).py(px(3.)).child(field).into_any_element();
        }
        let uploading = self.staged.iter().any(|s| s.attachment.is_none());
        let has_text = !self.field.content.trim().is_empty() || !self.staged.is_empty();
        let stop = self.running && !has_text;
        let send_enabled = stop || (has_text && !uploading);
        let has_model = !self.model_label.is_empty();

        let field = self.field_element(
            if self.choices.placeholder.is_empty() { "Reply to kunai\u{2026}" } else { self.choices.placeholder },
            FIELD_SIZE,
            FIELD_LINE,
            cx,
        );

        let model = div()
            .id("model")
            .relative()
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(36.))
            .px(px(10.))
            .rounded(px(11.))
            .cursor_pointer()
            .hover(|s| s.bg(theme::calm().sunk))
            .text_size(px(14.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.text)
            .child(brand::mark(self.choices.brand, 15.))
            .child(SharedString::from(self.model_label.clone()))
            .when_some(self.effort_label.clone(), |d, e| {
                d.child(div().font_weight(FontWeight::NORMAL).text_color(t.text3).child(SharedString::from(e)))
            })
            .child(svg().path(icon("caret-down")).size(px(14.)).text_color(t.text3))
            .on_click(cx.listener(|this, _, _, cx| this.toggle(Menu::Model, cx)))
            .when(self.menu == Some(Menu::Model), |d| d.child(self.render_menu(Menu::Model, cx)));

        // The settings button names the mode when it is not the usual one, and
        // Yolo is said in the warning colour: nothing stops it to ask.
        let mode = self.choices.mode.as_str();
        let yolo = mode == YOLO;
        let mode_label = MODES.iter().find(|m| m.0 == mode && mode != "auto").map(|m| m.1);
        let settings = div()
            .id("settings")
            .relative()
            .h(px(34.))
            .min_w(px(34.))
            .px(px(8.))
            .rounded(px(10.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .cursor_pointer()
            .hover(|s| s.bg(theme::calm().sunk))
            .child(svg().path(icon("sliders-horizontal")).size(px(18.)).text_color(if yolo { t.ask } else { t.text2 }))
            .when_some(mode_label, |d, l| {
                d.child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(if yolo { t.ask } else { t.text2 }).child(l))
            })
            .on_click(cx.listener(|this, _, _, cx| this.toggle(Menu::Mode, cx)))
            .when(self.menu == Some(Menu::Mode), |d| d.child(self.render_menu(Menu::Mode, cx)));

        let action = div()
            .id("send")
            .size(px(36.))
            .rounded(px(11.))
            .bg(if send_enabled { t.accent } else { t.sunk })
            .flex()
            .items_center()
            .justify_center()
            .when(send_enabled, |d| {
                d.cursor_pointer().shadow(vec![BoxShadow {
                    color: rgba(0xc9644259).into(),
                    offset: point(px(0.), px(2.)),
                    blur_radius: px(6.),
                    spread_radius: px(0.),
                    inset: false,
                }])
            })
            .child(if stop {
                svg().path(icon("stop-fill")).size(px(13.)).text_color(rgb(0xffffff))
            } else {
                svg().path(icon("arrow-up")).size(px(17.)).text_color(if send_enabled { rgb(0xffffff) } else { t.text3 })
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if stop {
                    cx.emit(ComposerEvent::Stop);
                } else {
                    this.send(window, cx);
                }
            }));

        let shadow = vec![
            BoxShadow {
                color: hsla(40. / 360., 0.33, 0.18, 0.04),
                offset: point(px(0.), px(1.)),
                blur_radius: px(2.),
                spread_radius: px(0.),
                inset: false,
            },
            BoxShadow {
                color: hsla(40. / 360., 0.33, 0.18, 0.07),
                offset: point(px(0.), px(4.)),
                blur_radius: px(14.),
                spread_radius: px(0.),
                inset: false,
            },
        ];

        let attach = self.server.is_some();
        let chips = (!self.staged.is_empty()).then(|| self.render_chips(cx));
        let context = (self.session.is_some() && self.context.1 > 0).then(|| self.render_context(cx));
        let loop_bar = self.loop_run.clone().map(|l| self.render_loop_bar(&l, cx));

        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .px(px(28.))
            .pt(px(6.))
            .pb(px(18.))
            .children(loop_bar)
            .child(
                div()
                    .id("composer-box")
                    .w_full()
                    .max_w(px(760.))
                    .bg(t.box_bg)
                    .border_1()
                    .border_color(if yolo { t.ask } else { rgb(BOX_LINE) })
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
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .pt(px(6.))
                            .px(px(10.))
                            .pb(px(10.))
                            .when(attach, |d| {
                                d.child(icon_button("attach", "plus", 18.).on_click(cx.listener(|this, _, _, cx| this.pick_files(cx))))
                            })
                            .child(settings)
                            .child(
                                div()
                                    .ml_auto()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .children(context)
                                    .when(has_model, |d| d.child(model))
                                    .child(action),
                            ),
                    ),
            )
            .into_any_element()
    }
}
