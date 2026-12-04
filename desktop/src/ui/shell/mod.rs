// The window's frame: the Calm sidebar (open and closed), the top bar, and the
// layout that hosts the conversation view and the composer.
//
// Shell owns the app's state: the session lists from the poller, the one open
// session (its socket and its reduced ChatState), and which screen shows. The
// conversation view and the composer are the conversation side's entities; the
// shell feeds them view models and turns their events into commands.

mod home;
mod sidebar;
mod topbar;

use crate::api::Client;
use crate::api::chat::ChatState;
use crate::api::poller::{self, ListUpdate};
use crate::api::socket::{ConnStatus, SessionSocket, SocketUpdate};
use crate::api::wire::{Command, CreateSession, HistoryEntry, Meta, Stats, Usage};
use crate::app::{NewSession, Search, ToggleSidebar};
use crate::model::{self, Conversation, SessionState, SessionSummary};
use crate::theme;
use crate::ui::composer::{Choices, Composer, ComposerEvent};
use crate::ui::conversation::{ConversationEvent, ConversationView};
use futures::StreamExt;
use gpui::{
    App, Context, Div, Entity, FocusHandle, Focusable, IntoElement, MouseButton, MouseDownEvent, Render, Stateful,
    Subscription, Task, Window, div, prelude::*, px,
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How the app was started (see app::Args).
pub struct Options {
    pub server: String,
    /// Show the reference screen from fixtures instead of a server.
    pub fixture: bool,
    pub collapsed: bool,
    /// Open this session at start, else the home screen.
    pub session: Option<String>,
    /// The folder a new session starts in, instead of the first known project.
    pub cwd: Option<String>,
    /// Scripted input for checking the app end to end without a keyboard:
    /// each is sent as if typed into the message box, the first two seconds
    /// after start (to `session` if given, else as a new session from the home
    /// screen) and the rest a second apart; then Stop after `stop_after`.
    pub send: Vec<String>,
    pub stop_after: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Home,
    Session,
}

struct OpenSession {
    id: String,
    socket: SessionSocket,
    chat: ChatState,
    status: ConnStatus,
    _task: Task<()>,
}

/// The new-session screen's choices.
struct HomeState {
    /// Full path of the chosen project folder.
    project: Option<String>,
    model: String,
    /// "" takes the server's default effort and mode.
    effort: String,
    mode: String,
    menu: Option<home::Menu>,
}

/// "subrahmanyas-MacBook-Pro.local" -> "subrahmanyas-MacBook-Pro": the first
/// label of a host name, which is what the web's machine id is made from.
fn short_host(host: &str) -> String {
    let first = host.split('.').next().unwrap_or("").trim();
    if first.is_empty() { "This machine".into() } else { first.to_string() }
}

/// Room the Mac's window buttons take at the top left of the sidebar header.
/// None in full screen, where macOS hides them, and none on other systems.
pub(super) fn lights_inset(window: &Window) -> f32 {
    if cfg!(target_os = "macos") && !window.is_fullscreen() { 76. } else { 0. }
}

/// A control inside a drag area: pressing it must not start dragging the
/// window, or a click with the slightest movement would be lost to a drag.
pub(super) fn no_drag(el: Stateful<Div>) -> Stateful<Div> {
    el.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

pub struct Shell {
    client: Option<Client>,
    kick: Option<std::sync::mpsc::Sender<()>>,
    focus: FocusHandle,
    collapsed: bool,
    /// The pointer went down on a drag area: the next move drags the window.
    moving: bool,
    screen: Screen,
    conversation: Entity<ConversationView>,
    composer: Entity<Composer>,
    home_composer: Entity<Composer>,
    live: Vec<Meta>,
    history: Vec<HistoryEntry>,
    stats: Stats,
    usage: Option<Usage>,
    /// Why the server cannot be reached, while it cannot.
    offline: Option<String>,
    /// Fixture mode's sidebar rows; None when talking to a server.
    fixture_rows: Option<Vec<SessionSummary>>,
    open: Option<OpenSession>,
    /// The row shown as selected.
    selected: Option<String>,
    /// One line about something that just happened (a failed resume).
    notice: Option<String>,
    home: HomeState,
    _subscriptions: Vec<Subscription>,
    _tasks: Vec<Task<()>>,
}

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

impl Shell {
    pub fn new(opts: Options, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let conversation = cx.new(|_| ConversationView::new(Conversation::default()));
        let composer = cx.new(|_| Composer::new());
        let home_composer = cx.new(|_| Composer::new());
        let subscriptions = vec![
            cx.subscribe(&composer, |this, _, ev: &ComposerEvent, cx| this.on_composer(ev, cx)),
            cx.subscribe(&home_composer, |this, _, ev: &ComposerEvent, cx| this.on_home_composer(ev, cx)),
            cx.subscribe(&conversation, |this, _, ev: &ConversationEvent, cx| this.on_conversation(ev, cx)),
        ];
        let focus = cx.focus_handle();
        window.focus(&focus, cx);

        let mut shell = Shell {
            client: None,
            kick: None,
            focus,
            collapsed: opts.collapsed,
            moving: false,
            screen: Screen::Home,
            conversation,
            composer,
            home_composer,
            live: Vec::new(),
            history: Vec::new(),
            stats: Stats::default(),
            usage: None,
            offline: None,
            fixture_rows: None,
            open: None,
            selected: None,
            notice: None,
            home: HomeState { project: None, model: "opus".into(), effort: String::new(), mode: String::new(), menu: None },
            _subscriptions: subscriptions,
            _tasks: Vec::new(),
        };

        if opts.fixture {
            shell.show_fixture(cx);
        } else {
            let client = Client::new(&opts.server);
            let (mut rx, kick) = poller::start(client.clone());
            shell.client = Some(client);
            shell.kick = Some(kick);
            shell._tasks.push(cx.spawn(async move |this, cx| {
                while let Some(first) = rx.next().await {
                    let mut batch = vec![first];
                    while let Ok(u) = rx.try_recv() {
                        batch.push(u);
                    }
                    if this.update(cx, |this, cx| this.on_lists(batch, cx)).is_err() {
                        break;
                    }
                }
            }));
            shell.home.project = opts.cwd.clone();
            if let Some(id) = &opts.session {
                shell.open_session(id, cx);
            }
            if !opts.send.is_empty() {
                let (texts, stop_after) = (opts.send.clone(), opts.stop_after);
                shell._tasks.push(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_secs(2)).await;
                    for (i, text) in texts.into_iter().enumerate() {
                        if i > 0 {
                            cx.background_executor().timer(Duration::from_secs(1)).await;
                        }
                        let ev = ComposerEvent::Send(text);
                        // Only the first may start a session; the rest go to
                        // the open one or nowhere, never to a second session.
                        let _ = this.update(cx, |this, cx| match (i, this.screen) {
                            (_, Screen::Session) => this.on_composer(&ev, cx),
                            (0, Screen::Home) => this.on_home_composer(&ev, cx),
                            _ => {}
                        });
                    }
                    if let Some(secs) = stop_after {
                        cx.background_executor().timer(Duration::from_secs(secs)).await;
                        let _ = this.update(cx, |this, cx| this.on_composer(&ComposerEvent::Stop, cx));
                    }
                }));
            }
        }
        shell.refresh_home_composer(cx);

        // Clocks: the turn timers in the sidebar and the top bar, and the
        // elapsed times inside the conversation.
        shell._tasks.push(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update(cx, |this, cx| this.tick(cx)).is_err() {
                    break;
                }
            }
        }));
        shell
    }

    fn show_fixture(&mut self, cx: &mut Context<Self>) {
        let conv = model::fixture();
        self.fixture_rows = Some(model::fixture_sessions());
        self.selected = Some("s1".into());
        self.screen = Screen::Session;
        self.stats.hostname = "linux".into();
        self.usage = Some(Usage {
            session: Some(crate::api::wire::UsageWindow { percent: 41.0, resets_at: 0 }),
            cli: "work".into(),
            ..Default::default()
        });
        let (running, model_label, effort) = (conv.running, conv.model_label.clone(), conv.effort_label.clone());
        self.conversation.update(cx, |v, cx| v.set_conversation(conv, cx));
        self.composer.update(cx, |c, cx| c.set_state(running, model_label, effort, cx));
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        // Only a session with something ticking needs a new view model.
        let ticking = self.open.as_ref().is_some_and(|o| o.chat.ready && o.chat.ticking());
        if ticking && self.screen == Screen::Session {
            self.push_conversation(cx);
        }
        cx.notify();
    }

    fn on_lists(&mut self, batch: Vec<ListUpdate>, cx: &mut Context<Self>) {
        for u in batch {
            match u {
                ListUpdate::Sessions(s) => {
                    self.live = s;
                    self.offline = None;
                }
                ListUpdate::History(h) => self.history = h,
                ListUpdate::Stats(s) => {
                    // The server knows which version an alias resolves to.
                    self.stats = s;
                    self.refresh_home_composer(cx);
                }
                ListUpdate::Usage(u) => self.usage = Some(u),
                ListUpdate::Offline(why) => self.offline = Some(why),
            }
        }
        if self.home.project.is_none() {
            self.home.project = self.project_choices().into_iter().next();
        }
        cx.notify();
    }

    // --- the open session ---

    fn open_session(&mut self, id: &str, cx: &mut Context<Self>) {
        self.selected = Some(id.to_string());
        self.screen = Screen::Session;
        self.notice = None;
        if self.open.as_ref().is_some_and(|o| o.id == id) {
            self.push_conversation(cx);
            cx.notify();
            return;
        }
        let Some(client) = self.client.clone() else { return };
        let (socket, mut rx) = SessionSocket::open(&client, id);
        let mut chat = ChatState::new(id);
        if let Some(m) = self.live.iter().find(|m| m.id == id) {
            chat.title = m.title.clone();
            chat.cwd = m.cwd.clone();
            chat.model = m.model.clone();
            chat.effort = m.effort.clone();
            chat.turn_started_ms = (m.turn_started_at > 0).then_some(m.turn_started_at);
        }
        let sid = id.to_string();
        let task = cx.spawn(async move |this, cx| {
            while let Some(first) = rx.next().await {
                let mut batch = vec![first];
                // Drain what is already waiting so a replayed backlog is
                // applied in one update rather than one repaint per event.
                while let Ok(u) = rx.try_recv() {
                    batch.push(u);
                }
                if this.update(cx, |this, cx| this.on_socket(&sid, batch, cx)).is_err() {
                    break;
                }
            }
        });
        // Until the backlog lands, show the session's name and nothing of the
        // previous one.
        let placeholder = Conversation {
            id: Some(id.into()),
            title: crate::api::chat::display_title(&chat.title),
            project: crate::api::chat::project_name(&chat.cwd),
            model_label: crate::api::chat::model_label(&chat.model, &self.stats.model_versions),
            ..Default::default()
        };
        self.conversation.update(cx, |v, cx| v.set_conversation(placeholder, cx));
        self.open = Some(OpenSession { id: id.to_string(), socket, chat, status: ConnStatus::Connecting, _task: task });
        cx.notify();
    }

    fn on_socket(&mut self, id: &str, batch: Vec<SocketUpdate>, cx: &mut Context<Self>) {
        let Some(open) = self.open.as_mut().filter(|o| o.id == id) else { return };
        let now = now_ms();
        for u in batch {
            match u {
                SocketUpdate::Status(s) => open.status = s,
                SocketUpdate::Event(ev) => open.chat.apply(*ev, now),
            }
        }
        if open.chat.ready && self.screen == Screen::Session {
            self.push_conversation(cx);
        }
        cx.notify();
    }

    fn push_conversation(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.open.as_ref() else { return };
        if !open.chat.ready {
            return;
        }
        let mut conv = open.chat.conversation(now_ms(), &self.stats.model_versions);
        // Pictures, checkpoints and uploads go to the session's own server.
        let server = self.client.as_ref().map(|c| c.base().to_string());
        conv.server = server.clone();
        if std::env::var_os("KUNAI_DESKTOP_DEBUG").is_some() {
            debug_dump(&conv, open.status);
        }
        let (running, model_label, effort) = (conv.running, conv.model_label.clone(), conv.effort_label.clone());
        let choices = Choices {
            models: self.model_choices(),
            model: crate::api::chat::model_family(&open.chat.model),
            effort: open.chat.effort.clone(),
            mode: open.chat.mode.clone(),
            placeholder: "",
        };
        self.composer.update(cx, |c, cx| {
            c.set_state(running, model_label, effort, cx);
            c.set_choices(choices, cx);
            c.set_server(server, cx);
            c.set_conversation_state(&conv, cx);
        });
        self.conversation.update(cx, |v, cx| v.set_conversation(conv, cx));
    }

    /// The model menu's entries, labelled with the versions the server reports.
    fn model_choices(&self) -> Vec<(String, String)> {
        crate::api::chat::FAMILIES
            .iter()
            .map(|f| (f.to_string(), crate::api::chat::model_label(f, &self.stats.model_versions)))
            .collect()
    }

    /// The new-session box shows what the session will start with.
    fn refresh_home_composer(&mut self, cx: &mut Context<Self>) {
        let label = crate::api::chat::model_label(&self.home.model, &self.stats.model_versions);
        let effort = crate::ui::composer::effort_label(&self.home.effort);
        let choices = Choices {
            models: self.model_choices(),
            model: self.home.model.clone(),
            effort: self.home.effort.clone(),
            mode: self.home.mode.clone(),
            placeholder: "Describe a task\u{2026}",
        };
        self.home_composer.update(cx, |c, cx| {
            c.set_state(false, label, effort, cx);
            c.set_choices(choices, cx);
        });
    }

    /// Effort is a restart on the server (same id); the socket follows it.
    fn set_effort(&mut self, effort: String, cx: &mut Context<Self>) {
        let (Some(client), Some(open)) = (self.client.clone(), self.open.as_mut()) else { return };
        let id = open.id.clone();
        open.chat.effort = effort.clone();
        self.push_conversation(cx);
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { client.set_effort(&id, &effort) }).await;
            if let Err(e) = res {
                let _ = this.update(cx, |this, cx| {
                    this.notice = Some(format!("Could not change the effort: {e:#}"));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn send(&mut self, cmd: Command) {
        if let Some(open) = self.open.as_ref() {
            open.socket.send(cmd);
        }
    }

    fn on_composer(&mut self, ev: &ComposerEvent, cx: &mut Context<Self>) {
        match ev {
            ComposerEvent::Send(text) => {
                let text = text.trim();
                if !text.is_empty() {
                    self.send(Command::prompt(text));
                }
            }
            ComposerEvent::Stop => self.send(Command::interrupt()),
            ComposerEvent::SetModel(m) => {
                self.send(Command::set_model(m.clone()));
                if let Some(open) = self.open.as_mut() {
                    open.chat.model = m.clone();
                }
                self.push_conversation(cx);
            }
            ComposerEvent::SetMode(m) => self.send(Command::set_mode(m.clone())),
            ComposerEvent::SetEffort(e) => self.set_effort(e.clone(), cx),
            ComposerEvent::SendWith { text, attachments } => {
                self.send(Command::prompt_with(text.trim(), attachments.clone()))
            }
            ComposerEvent::StartLoop(cfg) => self.send(Command::start_loop(cfg.clone())),
            ComposerEvent::StopLoop => self.send(Command::stop_loop()),
            ComposerEvent::Error(msg) => self.notice = Some(msg.clone()),
        }
        cx.notify();
    }

    /// Pages in the turns just older than what is loaded, as the web's
    /// loadOlder does on reaching the top.
    fn load_older(&mut self, cx: &mut Context<Self>) {
        let (Some(client), Some(open)) = (self.client.clone(), self.open.as_mut()) else { return };
        if open.chat.loading_older || open.chat.hist_before <= 0 {
            return;
        }
        open.chat.loading_older = true;
        let (id, before) = (open.id.clone(), open.chat.hist_before);
        self.push_conversation(cx);
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn({
                let id = id.clone();
                async move { client.older_turns(&id, before) }
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                let Some(open) = this.open.as_mut().filter(|o| o.id == id) else { return };
                match res {
                    Ok(page) => {
                        open.chat.prepend_older(page.events, page.older);
                    }
                    Err(e) => {
                        open.chat.loading_older = false;
                        this.notice = Some(format!("Could not load earlier messages: {e:#}"));
                    }
                }
                this.push_conversation(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn on_conversation(&mut self, ev: &ConversationEvent, cx: &mut Context<Self>) {
        match ev {
            ConversationEvent::RemoveQueued(qid) => self.unqueue(qid, cx),
            // Editing takes the prompt back out of the queue and into the box,
            // so what is sent next is the edited text, never both.
            ConversationEvent::EditQueued(qid) => {
                let text = self.open.as_ref().and_then(|o| o.chat.queued_text(qid));
                self.unqueue(qid, cx);
                if let Some(text) = text {
                    self.composer.update(cx, |c, cx| c.set_text(&text, cx));
                }
            }
            ConversationEvent::Answers { id, answers } => {
                self.send(Command::answer(id.as_ref(), answers.clone()));
                if let Some(open) = self.open.as_mut() {
                    open.chat.resolve_pending(id);
                }
                self.push_conversation(cx);
            }
            ConversationEvent::LoadOlder => self.load_older(cx),
            ConversationEvent::Error(msg) | ConversationEvent::Notice(msg) => {
                self.notice = Some(msg.clone());
                cx.notify();
            }
            // The card goes at once; the server's permission_resolved confirms it,
            // and a hello on reconnect would bring it back if the answer was lost.
            ConversationEvent::Answer { id, allow, always } => {
                self.send(Command::permission(id.as_ref(), *allow, *always));
                if let Some(open) = self.open.as_mut() {
                    open.chat.resolve_pending(id);
                }
                self.push_conversation(cx);
            }
        }
    }

    /// What the web's cancelQueued does: drop it at once, tell the server.
    fn unqueue(&mut self, qid: &str, cx: &mut Context<Self>) {
        self.send(Command::cancel_queued(qid));
        if let Some(open) = self.open.as_mut() {
            open.chat.remove_queued(qid);
        }
        self.push_conversation(cx);
    }

    // --- starting and resuming ---

    fn create(&mut self, body: CreateSession, prompt: Option<String>, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        let kick = self.kick.clone();
        let resuming = !body.resume.is_empty();
        self.notice = Some(if resuming { "Resuming\u{2026}".into() } else { "Starting\u{2026}".into() });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { client.create_session(&body) }).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(meta) => {
                        let id = meta.id.clone();
                        if !this.live.iter().any(|m| m.id == id) {
                            this.live.push(meta);
                        }
                        this.open_session(&id, cx);
                        if let Some(p) = prompt {
                            this.send(Command::prompt(p));
                        }
                        if let Some(k) = kick {
                            let _ = k.send(());
                        }
                    }
                    Err(e) => {
                        let what = if resuming { "resume" } else { "start" };
                        this.notice = Some(format!("Could not {what} the session: {e:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A Recent row: continue that transcript, the way the web's resumeById
    /// does (create with `resume`, on the account it belongs to).
    fn resume(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.live.iter().any(|m| m.id == id) {
            return self.open_session(id, cx);
        }
        let Some(h) = self.history.iter().find(|h| h.id == id).cloned() else { return };
        self.selected = Some(id.to_string());
        self.create(CreateSession { cwd: h.cwd, title: h.title, resume: h.id, cli: h.cli, ..Default::default() }, None, cx);
    }

    fn on_home_composer(&mut self, ev: &ComposerEvent, cx: &mut Context<Self>) {
        let text = match ev {
            ComposerEvent::Send(text) => text,
            ComposerEvent::SetModel(m) => return self.home_pick(|h| h.model = m.clone(), cx),
            ComposerEvent::SetEffort(e) => return self.home_pick(|h| h.effort = e.clone(), cx),
            ComposerEvent::SetMode(m) => return self.home_pick(|h| h.mode = m.clone(), cx),
            ComposerEvent::Error(msg) => {
                self.notice = Some(msg.clone());
                return cx.notify();
            }
            // The new-session box has no files (no server set) and no loop.
            ComposerEvent::SendWith { .. } | ComposerEvent::StartLoop(_) | ComposerEvent::StopLoop | ComposerEvent::Stop => {
                return;
            }
        };
        let text = text.trim().to_string();
        if text.is_empty() {
            return;
        }
        let Some(cwd) = self.home.project.clone() else {
            self.notice = Some("Pick a project folder first.".into());
            cx.notify();
            return;
        };
        let body = CreateSession {
            cwd,
            model: self.home.model.clone(),
            effort: self.home.effort.clone(),
            mode: self.home.mode.clone(),
            ..Default::default()
        };
        self.create(body, Some(text), cx);
    }

    fn home_pick(&mut self, set: impl FnOnce(&mut HomeState), cx: &mut Context<Self>) {
        set(&mut self.home);
        self.refresh_home_composer(cx);
        cx.notify();
    }

    fn go_home(&mut self, cx: &mut Context<Self>) {
        self.screen = Screen::Home;
        self.selected = None;
        self.notice = None;
        self.home.menu = None;
        cx.notify();
    }

    fn select_row(&mut self, row: &SessionSummary, cx: &mut Context<Self>) {
        if self.fixture_rows.is_some() {
            self.selected = Some(row.id.to_string());
            self.screen = Screen::Session;
            cx.notify();
            return;
        }
        if row.state == SessionState::Ended {
            self.resume(&row.id, cx);
        } else {
            self.open_session(&row.id, cx);
        }
    }

    // --- derived ---

    /// The sidebar's rows: (working, recent).
    fn rows(&self) -> (Vec<SessionSummary>, Vec<SessionSummary>) {
        if let Some(rows) = &self.fixture_rows {
            let (w, r) = rows.iter().cloned().partition(|r| r.state != SessionState::Ended);
            return (w, r);
        }
        let machine = self.machine_name();
        let working = self
            .live
            .iter()
            .map(|m| {
                let mut row = crate::api::sidebar::live_row(m, &machine);
                // The open session's socket knows more than the poll: its state
                // is a cycle fresher, and only it knows about a running loop.
                if let Some(o) = self.open.as_ref().filter(|o| o.id == m.id && o.chat.heard) {
                    if m.title.trim().is_empty() {
                        row.title = o.chat.display_title();
                    }
                    row.state = crate::api::sidebar::state_of(&o.chat.state);
                    if row.state == SessionState::Running {
                        row.turn_started_ms = o.chat.turn_started_ms.or(row.turn_started_ms);
                    }
                    if row.note.is_none() {
                        row.note = o.chat.note();
                    }
                }
                row
            })
            .collect();
        let recent = crate::api::sidebar::recent_rows(&self.history, &self.live, &machine, 12);
        (working, recent)
    }

    /// The machine as a person names it: the host name without its domain.
    fn machine_name(&self) -> String {
        short_host(&self.stats.hostname)
    }

    fn needs_you(&self) -> Vec<SessionSummary> {
        self.rows().0.into_iter().filter(|r| r.state == SessionState::AwaitingPermission).collect()
    }

    /// Project folders a new session can start in: every codebase a live or
    /// recent session belongs to, live ones first.
    fn project_choices(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let paths = self
            .live
            .iter()
            .map(|m| [m.repo.as_str(), m.project.as_str(), m.cwd.as_str()])
            .chain(self.history.iter().map(|h| [h.repo.as_str(), h.project.as_str(), h.cwd.as_str()]));
        for p in paths {
            if let Some(p) = p.into_iter().find(|p| !p.is_empty())
                && !out.iter().any(|o| o == p)
            {
                out.push(p.to_string());
            }
        }
        out
    }
}

/// KUNAI_DESKTOP_DEBUG=1 prints each view model pushed to the conversation, so
/// the data side can be checked without the conversation side's rendering.
fn debug_dump(conv: &Conversation, status: ConnStatus) {
    use crate::model::Block;
    let mut out = format!(
        "[conv] {:?} running={} model={:?} effort={:?} ctx={:?} turns={} queued={:?} agents={} live={:?}\n",
        status,
        conv.running,
        conv.model_label,
        conv.effort_label,
        conv.context,
        conv.turns.len(),
        conv.queued.iter().map(|q| q.text.as_str()).collect::<Vec<_>>(),
        conv.agents.len(),
        conv.live.as_ref().map(|l| (l.label.as_str(), l.elapsed_ms)),
    );
    for turn in conv.turns.iter().rev().take(2).rev() {
        out.push_str(&format!("  user: {:?} ({:?}ms)\n", turn.user.as_ref().map(|u| u.text.as_str()), turn.duration_ms));
        for b in &turn.blocks {
            match b {
                Block::Text(t) => out.push_str(&format!("    text: {:?}\n", t.chars().take(120).collect::<String>())),
                Block::Steps { summary, steps } => {
                    out.push_str(&format!("    steps: {summary} ({})\n", steps.len()));
                    for s in steps {
                        out.push_str(&format!("      {} {} {:?} {:?}\n", s.verb, s.target, s.note, s.ok));
                    }
                }
                Block::Diff(d) => out.push_str(&format!("    diff: {} +{} -{}\n", d.path, d.added, d.removed)),
                Block::Thinking(t) => out.push_str(&format!("    thinking: {:?}\n", t.chars().take(80).collect::<String>())),
            }
        }
    }
    eprint!("{out}");
}

impl Focusable for Shell {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Shell {
    /// Makes an empty stretch of chrome behave as a title bar: dragging it
    /// moves the window, and a double click zooms it as macOS does.
    pub(super) fn drag_area(&self, el: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        el.on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, ev: &MouseDownEvent, window, _| {
                if ev.click_count == 2 {
                    window.titlebar_double_click();
                } else {
                    this.moving = true;
                }
            }),
        )
        .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.moving = false))
        .on_mouse_move(cx.listener(|this, _, window, _| {
            if this.moving {
                this.moving = false;
                window.start_window_move();
            }
        }))
    }

}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(t.canvas)
            .child(self.render_topbar(window, cx))
            .child(match self.screen {
                Screen::Home => self.render_home(window, cx).into_any_element(),
                Screen::Session => div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(div().flex_1().min_h_0().flex().flex_col().child(self.conversation.clone()))
                    .child(
                        div()
                            .flex_none()
                            .px(px(28.))
                            .pt(px(6.))
                            .pb(px(18.))
                            .child(div().w_full().max_w(px(760.)).mx_auto().child(self.composer.clone())),
                    )
                    .into_any_element(),
            });

        div()
            .id("shell")
            .key_context("Shell")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                this.collapsed = !this.collapsed;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NewSession, _, cx| this.go_home(cx)))
            .on_action(cx.listener(|_, _: &Search, _, _| {}))
            .size_full()
            .flex()
            .bg(t.canvas)
            .text_color(t.text)
            .font_family(theme::SANS)
            .child(self.render_sidebar(window, cx))
            .child(main)
    }
}
