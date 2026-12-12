// The window's frame: the Calm sidebar (open and closed), the top bar, and the
// layout that hosts the conversation view, the composer and the other screens
// (Usage, Reviews, Settings), plus everything that floats over them: menus,
// the search palette, the share dialog and toasts.
//
// Shell owns the app's state: the session lists from the poller, the one open
// session (its socket and its reduced ChatState), and which screen shows. The
// conversation view and the composer are the conversation side's entities; the
// shell feeds them view models and turns their events into commands.

mod actions;
mod dock;
mod browse;
mod forms;
mod account;
mod agenttrace;
mod agenttrace_parts;
mod fleet;
mod notify;
mod power;
mod home;
mod astrapop;
pub mod input;
mod net;
mod overlay;
mod share;
mod sidebar;
mod sidebarfoot;
mod updatepill;
pub mod toast;
mod topbar;
mod worktree;
mod wtstart;
mod sessionmenu;
mod previews;
mod elsewhere;
mod quick;
mod capture;
mod sessions;
pub(crate) mod tint;
mod rail;
mod reveal;
mod rowmotion;

use crate::api::Client;
use crate::api::chat::ChatState;

use crate::api::sidebar::LiveRow;
use crate::api::socket::{ConnStatus, SessionSocket, SocketUpdate};
use crate::api::wire::{Command, CreateSession, HistoryEntry, Meta, Stats, Usage};
use crate::app::{Dismiss, NewSession, OpenAccounts, Search, ToggleSettings, ToggleSidebar};
use crate::model::{self, Conversation, SessionState, SessionSummary};
use crate::theme;
use crate::ui::brand::{self, Brand};
use crate::ui::composer::{Choices, Composer, ComposerEvent, ModelGroup};
use crate::ui::conversation::{ConversationEvent, ConversationView};
use crate::ui::reviews::{ReviewsEvent, ReviewsView};
use crate::ui::settings::SettingsView;
use crate::ui::usage::UsageView;
use futures::StreamExt;
use gpui::{
    App, Context, Div, Entity, FocusHandle, Focusable, IntoElement, MouseButton, MouseDownEvent, Pixels, Point, Render,
    Stateful, Subscription, Task, Window, div, point, prelude::*, px,
};
use std::collections::HashMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub use overlay::Overlay;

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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Screen {
    Home,
    Session,
    Usage,
    Reviews,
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
    /// The account or provider the session starts on; "" is the machine's default.
    cli: String,
    /// The upstream model when `cli` is a provider; "" runs the one it runs now.
    provider_model: String,
    /// Start in a worktree of its own rather than this checkout.
    worktree: bool,
    /// The branch a worktree is cut from; "" is the repository's default.
    wt_base: String,
    /// Which folders are git repositories (only those can hold a worktree).
    is_repo: HashMap<String, bool>,
    /// The branches of the chosen repository, once asked.
    branches: Option<(String, crate::api::worktrees::Branches)>,
}

/// "subrahmanyas-MacBook-Pro.local" -> "subrahmanyas-MacBook-Pro": the first
/// label of a host name, which is what the web's machine id is made from.
fn short_host(host: &str) -> String {
    let first = host.split('.').next().unwrap_or("").trim();
    if first.is_empty() { "This machine".into() } else { first.to_string() }
}

/// Room the Mac's window buttons take at the top left of the sidebar header.
/// None in full screen, where macOS hides them, and none on other systems.
pub(crate) fn lights_inset(window: &Window) -> f32 {
    if cfg!(target_os = "macos") && !window.is_fullscreen() { 76. } else { 0. }
}

/// A control inside a drag area: pressing it must not start dragging the
/// window, or a click with the slightest movement would be lost to a drag.
pub(super) fn no_drag(el: Stateful<Div>) -> Stateful<Div> {
    el.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

pub struct Shell {
    client: Option<Client>,
    /// The server the app was started against: "this machine".
    home_server: String,
    /// What the Usage, Reviews and Settings screens talk to (always set, so the
    /// screens can be built in fixture mode too).
    view_client: Client,
    kick: Option<std::sync::mpsc::Sender<()>>,
    focus: FocusHandle,
    collapsed: bool,
    /// The pointer went down on a drag area: the next move drags the window.
    moving: bool,
    screen: Screen,
    conversation: Entity<ConversationView>,
    composer: Entity<Composer>,
    home_composer: Entity<Composer>,
    usage_view: Option<Entity<UsageView>>,
    reviews_view: Option<Entity<ReviewsView>>,
    settings_view: Option<Entity<SettingsView>>,
    /// Settings, docked on the right (dock.rs).
    dock: dock::Dock,
    /// What just happened to each sidebar row, to show once (rowmotion.rs).
    /// A cell because rows are drawn from `&self`.
    row_motion: std::cell::RefCell<rowmotion::RowMotion>,
    live: Vec<Meta>,
    history: Vec<HistoryEntry>,
    stats: Stats,
    usage: Option<Usage>,
    /// Every machine of the fleet, from the hub's registry.
    machines: Vec<net::Machine>,
    /// The peers being polled, and what each machine (the hub too) last
    /// reported; `live` and `history` are their merge (fleet.rs).
    fleet: Vec<fleet::Peer>,
    lists: fleet::Lists,
    /// The machine new sessions start on and the other screens read ("" the hub).
    target: String,
    /// The sidebar shows only this machine's sessions; None is all of them.
    machine_filter: Option<String>,
    /// Sidebar machines and folders the person opened or closed by hand
    /// (sessions.rs); everything else follows the defaults (api::sidebartree).
    folded: crate::api::sidebartree::Overrides,
    /// Folders showing all their past sessions rather than the newest few.
    expanded: std::collections::HashSet<String>,
    /// "View all sessions": every group open, no previews (sessions.rs).
    view_all: bool,
    /// What a fold that ended "View all" left open; never saved.
    kept_open: std::collections::HashSet<String>,
    /// The machines and folders open in the last drawn tree.
    open_keys: std::cell::RefCell<std::collections::HashSet<String>>,
    /// Sessions whose turn finished while nobody was looking, and when
    /// (unix ms): unread until opened.
    unread: HashMap<String, i64>,
    /// Quota per (machine, account), read when an account menu opens. Keyed
    /// by machine because two machines give one name ("Claude") to two
    /// different logins: keyed by name alone, the Mac's signed-out Claude was
    /// shown against Linux's signed-in one, whichever answered last.
    quotas: HashMap<(String, String), Usage>,
    /// The account move under way, if any (account.rs).
    account_move: Option<account::Moving>,
    move_seq: u64,
    /// Why the server cannot be reached, while it cannot.
    offline: Option<String>,
    /// Fixture mode's sidebar rows; None when talking to a server.
    fixture_rows: Option<Vec<SessionSummary>>,
    /// The images a subagent read, for its panel's thumbnails, by path.
    trace_pics: std::cell::RefCell<HashMap<String, crate::ui::conversation::media::Pic>>,
    open: Option<OpenSession>,
    /// The tabs, in the order they were opened (session ids). The open
    /// session is one of them; the others are parked with their sockets still
    /// live, so each tab's dot reports its session's real state and switching
    /// back paints at once.
    tabs: Vec<String>,
    parked: Vec<OpenSession>,
    /// The quick panel, while it is open.
    quick: Option<quick::QuickHost>,
    /// "Point at it", from the key going down until the picture is sent.
    capture: Option<capture::CaptureHost>,
    /// The row shown as selected.
    selected: Option<String>,
    /// The past session being resumed, so its row can say so.
    resuming: Option<String>,
    /// A resume refused because the conversation is open in another process,
    /// waiting for the person to choose (elsewhere.rs).
    resume_ask: Option<elsewhere::ResumeAsk>,
    /// The session being continued as a copy, while the server makes it.
    forking: Option<String>,
    /// Whether the open session is shared by link: (session id, shared).
    shared: Option<(String, bool)>,
    /// The top bar's action icons: spread or not, Close armed or not.
    acts: actions::Acts,
    /// The open session's worktree, when it works in one.
    wt: worktree::WtCard,
    /// The new-session screen's worktree name and setup (wtstart.rs).
    wts: wtstart::WtStart,
    /// The sidebar's snoozed shelf is open.
    snooze_open: bool,
    /// The window is the one in front (notifications are only for when not).
    window_active: bool,
    /// What each session was doing when last polled, to notice a change.
    seen: notify::Seen,
    /// The hub's power alerts and the fleet's last readings (power.rs).
    power: power::PowerWatch,
    /// The models each provider can serve, once asked.
    provider_served: HashMap<String, Vec<String>>,
    /// What the open session is serving.
    previews: previews::PreviewCard,
    home: HomeState,
    overlay: Option<Overlay>,
    poll_task: Option<Task<()>>,
    /// Counts reads of the hub's registry, so an answer that lands after a
    /// newer one is dropped rather than undoing it (fleet.rs).
    registry_reads: u64,
    /// Seconds the clock task has counted (see `tick`).
    ticks: u64,
    _subscriptions: Vec<Subscription>,
    _tasks: Vec<Task<()>>,
}

/// With no clock on screen the frame is repainted this often (seconds), for
/// what changes by the minute.
const SLOW_BEAT: u64 = 30;

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

impl Shell {
    /// Cmd+\ and View > Toggle Sidebar.
    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.collapsed = !self.collapsed;
        cx.notify();
    }

    /// Cmd+N and File > New Session: home, with the box ready to type in.
    pub fn new_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go_home(cx);
        self.home_composer.update(cx, |c, cx| c.focus(window, cx));
    }

    /// Cmd+K and Edit > Search Sessions: the palette, or away again.
    pub fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.overlay, Some(Overlay::Palette(_))) {
            self.close_overlay(window, cx);
        } else {
            self.open_palette(false, window, cx);
        }
    }

    pub fn new(opts: Options, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let conversation = cx.new(|_| ConversationView::new(Conversation::default()));
        let composer = cx.new(|_| Composer::new());
        let home_composer = cx.new(|_| Composer::embedded());
        let subscriptions = vec![
            cx.subscribe(&composer, |this, _, ev: &ComposerEvent, cx| this.on_composer(ev, cx)),
            cx.subscribe(&home_composer, |this, _, ev: &ComposerEvent, cx| this.on_home_composer(ev, cx)),
            cx.subscribe(&conversation, |this, _, ev: &ConversationEvent, cx| this.on_conversation(ev, cx)),
            // Toasts are raised from anywhere; the frame draws them.
            cx.observe_global::<toast::Toasts>(|_, cx| cx.notify()),
            // "Add a machine" floats over every screen; whenever it opens,
            // adds a machine or closes, the fleet is read again.
            cx.observe_global::<crate::ui::addmachine::Sheet>(|this, cx| {
                this.refresh_machines(cx);
                cx.notify();
            }),
            // The server setup sheet (taking over an earlier install) floats
            // over every screen the same way.
            cx.observe_global::<crate::ui::serversetup::Sheet>(|_, cx| cx.notify()),
            // The app's own update: the sidebar offers the restart.
            cx.observe_global::<crate::update::Updater>(|_, cx| cx.notify()),
            // Coming back to the window is when a release is most worth
            // knowing about; the updater keeps it to once a minute.
            cx.observe_window_activation(window, |this: &mut Shell, window, cx| {
                if window.is_window_active() {
                    crate::update::on_activate(cx);
                    // Coming back to the window is when a machine that
                    // returned while nobody looked is most worth showing.
                    if this.fixture_rows.is_none() && this.client.is_some() {
                        this.refresh_machines(cx);
                    }
                    // Back from System Settings: a permission switched on
                    // there turns its row On now, not on the next beat.
                    if this.settings_open()
                        && let Some(v) = this.settings_view.clone()
                    {
                        v.update(cx, |v, cx| v.window_activated(cx));
                    }
                }
            }),
        ];
        input::bind_keys(cx);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);

        let mut shell = Shell {
            client: None,
            home_server: opts.server.clone(),
            view_client: Client::new(&opts.server),
            kick: None,
            focus,
            collapsed: opts.collapsed,
            moving: false,
            screen: Screen::Home,
            conversation,
            composer,
            home_composer,
            usage_view: None,
            reviews_view: None,
            settings_view: None,
            dock: Default::default(),
            row_motion: Default::default(),
            live: Vec::new(),
            history: Vec::new(),
            stats: Stats::default(),
            usage: None,
            machines: Vec::new(),
            fleet: Vec::new(),
            lists: fleet::Lists::new(),
            target: String::new(),
            machine_filter: None,
            folded: {
                let c = crate::config::load();
                crate::api::sidebartree::Overrides { open: c.expanded.into_iter().collect(), closed: c.collapsed.into_iter().collect() }
            },
            expanded: Default::default(),
            view_all: false,
            kept_open: Default::default(),
            open_keys: Default::default(),
            unread: HashMap::new(),
            quotas: HashMap::new(),
            account_move: None,
            move_seq: 0,
            offline: None,
            fixture_rows: None,
            trace_pics: Default::default(),
            open: None,
            tabs: Vec::new(),
            parked: Vec::new(),
            quick: None,
            capture: None,
            selected: None,
            resuming: None,
            resume_ask: None,
            forking: None,
            shared: None,
            acts: actions::Acts::default(),
            wt: worktree::WtCard::default(),
            wts: wtstart::WtStart::default(),
            snooze_open: false,
            window_active: true,
            seen: notify::Seen::new(),
            power: Default::default(),
            provider_served: HashMap::new(),
            previews: previews::PreviewCard::default(),
            home: HomeState {
                project: None,
                model: "opus".into(),
                effort: String::new(),
                mode: String::new(),
                cli: String::new(),
                provider_model: String::new(),
                worktree: false,
                wt_base: String::new(),
                is_repo: HashMap::new(),
                branches: None,
            },
            overlay: None,
            poll_task: None,
            registry_reads: 0,
            ticks: 0,
            _subscriptions: subscriptions,
            _tasks: Vec::new(),
        };

        if opts.fixture {
            shell.show_fixture(cx);
        } else {
            shell.connect(&opts.server, cx);
            shell.home.project = opts.cwd.clone();
            // Asked now: the list poll only probes a folder it picked itself.
            shell.probe_repo(cx);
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
        shell.watch_for_notifications(window, cx);
        shell.watch_power(cx);

        // Clocks: the turn timers in the sidebar and the top bar, the elapsed
        // times inside the conversation, and toasts whose time is up.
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

    /// Points the app at the hub: its poller, then every machine in its
    /// registry (see fleet.rs).
    fn connect(&mut self, server: &str, cx: &mut Context<Self>) {
        let client = Client::new(server);
        self.client = Some(client.clone());
        self.view_client = client.clone();
        self.poll_hub(client, cx);
        self.refresh_machines(cx);
        // The registry is read again on a beat, not once. It used to be read
        // at start and when the account card or Add a machine opened, so a
        // machine the hub did not name at that moment (it was down long
        // enough for discovery to let it go, or the hub had only just booted
        // and not scanned yet) stayed out of the sidebar for the life of the
        // window, while the hub listed it online again a minute later.
        self._tasks.push(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(fleet::REGISTRY_EVERY).await;
                if this.update(cx, |this, cx| this.refresh_machines(cx)).is_err() {
                    break;
                }
            }
        }));
    }

    /// Reads the hub's registry (it lives on the machine the app was started
    /// against) and polls whatever it names. A hub that does not answer
    /// changes nothing: the fleet as last read stays, each machine's own
    /// poll saying whether it answers.
    pub(super) fn refresh_machines(&mut self, cx: &mut Context<Self>) {
        let hub = Client::new(&self.home_server);
        self.registry_reads += 1;
        let read = self.registry_reads;
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { hub.machines() }).await;
            if let Ok(m) = res {
                let _ = this.update(cx, |this, cx| {
                    // Two reads in flight can land out of order; only the
                    // newest may say who is in the fleet.
                    if read == this.registry_reads {
                        this.set_machines(m, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn show_fixture(&mut self, cx: &mut Context<Self>) {
        let conv = model::fixture();
        self.fixture_rows = Some(model::fixture_sessions());
        self.selected = Some("s1".into());
        self.screen = Screen::Session;
        // The approved sidebar's busy sample (api/busyfixture.rs): the window
        // runs on the Mac, with four more machines, one still being asked and
        // one not answering, and work waiting and running on three of them.
        self.stats.hostname = "subrahmanyas-MacBook".into();
        self.machines = crate::api::busyfixture::MACHINES
            .iter()
            .map(|m| net::Machine {
                id: if m.is_self { "mac".into() } else { m.key.into() },
                label: m.label.into(),
                url: m.url.into(),
                is_self: m.is_self,
                reach: match m.reach {
                    crate::api::reach::Reach::Online => "online".into(),
                    crate::api::reach::Reach::Offline => "offline".into(),
                    crate::api::reach::Reach::Unknown => "unknown".into(),
                },
            })
            .collect();
        self.target = String::new();
        // linux runs on battery at 18%, under its 20% alert, so its row
        // carries the battery; KUNAI_FIXTURE_POWER=offline is linux after it
        // went quiet at 12%, last heard from at 16:42.
        let gone = std::env::var("KUNAI_FIXTURE_POWER").is_ok_and(|v| v == "offline");
        for m in crate::api::busyfixture::MACHINES.iter() {
            match m.reach {
                crate::api::reach::Reach::Online if m.key == "linux" => {
                    let power = crate::api::wire::Power { level: if gone { 12 } else { 18 }, source: "battery".into(), minutes_left: 30, limit: 80, ..Default::default() };
                    let stats = Stats { hostname: m.label.into(), power: Some(power), power_alerts: Some(Default::default()), ..Default::default() };
                    let off = crate::ui::settings::clock::local_offset();
                    let day = (crate::ui::settings::clock::now_secs() + off).div_euclid(86400) * 86400;
                    let heard_at = (day + 16 * 3600 + 42 * 60 - off) * 1000;
                    let offline = gone.then(|| "not answering".to_string());
                    self.lists.insert(m.key.into(), fleet::MachineLists { heard: !gone, heard_at, offline, stats: Some(stats), ..Default::default() });
                }
                crate::api::reach::Reach::Online => {
                    let stats = Stats { hostname: m.label.into(), ..Default::default() };
                    self.lists.insert(m.key.into(), fleet::MachineLists { heard: true, stats: Some(stats), ..Default::default() });
                }
                crate::api::reach::Reach::Offline => {
                    self.lists.insert(m.key.into(), fleet::MachineLists { offline: Some("not answering".into()), ..Default::default() });
                }
                crate::api::reach::Reach::Unknown => {}
            }
        }
        let (live, history) = crate::api::busyfixture::sample(now_ms());
        // The picture of the app starts from the design's disclosure, not
        // from whatever this computer's own sidebar has folded.
        self.folded = Default::default();
        if let Some(m) = live.iter().find(|m| m.id == crate::api::busyfixture::UNREAD) {
            self.unread.insert(m.id.clone(), m.turn_ended_at);
        }
        self.live = live;
        self.history = history;
        self.stats.model_versions.insert("opus".into(), "5.5".into());
        self.home.project = self.project_choices().into_iter().next();
        for p in self.project_choices() {
            self.home.is_repo.insert(p, true);
        }
        self.usage = Some(Usage {
            session: Some(crate::api::wire::UsageWindow { percent: 41.0, ..Default::default() }),
            cli: "Claude".into(),
            ..Default::default()
        });
        let (running, model_label, effort) = (conv.running, conv.model_label.clone(), conv.effort_label.clone());
        self.conversation.update(cx, |v, cx| v.set_conversation(conv, cx));
        self.composer.update(cx, |c, cx| c.set_state(running, model_label, effort, cx));
        self.fixture_composer(cx);
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        // Only a session with something ticking needs a new view model.
        let ticking = self.open.as_ref().is_some_and(|o| o.chat.ready && o.chat.ticking());
        if ticking && self.screen == Screen::Session {
            self.push_conversation(cx);
        }
        toast::expire(cx);
        self.poll_previews(false, cx);
        self.push_quick(cx);
        // The frame itself only changes with time while a clock is on it.
        // Repainting it every second regardless redrew the whole window once
        // a second with nothing running, which is most of the day. The slow
        // beat keeps the minute-grained notes ("3m ago", a snooze waking) true.
        self.ticks += 1;
        if self.clock_showing() || self.ticks.is_multiple_of(SLOW_BEAT) {
            cx.notify();
        }
    }

    /// Whether anything the frame draws counts time: a running turn's clock
    /// in the sidebar, or an overlay (an agent's trace, a schedule's "in 3h").
    fn clock_showing(&self) -> bool {
        let busy = |state: &str| matches!(state, "running" | "awaiting_permission");
        self.overlay.is_some()
            || self.live.iter().any(|m| busy(&m.state) || m.running_agents > 0)
            || self.open.iter().chain(self.parked.iter()).any(|o| o.chat.ticking())
    }

    fn kick(&self) {
        self.kick_all();
    }

    /// Runs `work` against the target machine off the UI thread, then `done`
    /// with its result on it. With no server (fixture mode) it says so instead.
    /// Anything about one session goes through `call_for` instead, to the
    /// machine that session is on.
    pub(super) fn call<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce(&Client) -> anyhow::Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, anyhow::Result<T>, &mut Context<Self>) + 'static,
    ) {
        let client = self.client_of(&self.target.clone());
        self.call_on(client, cx, work, done);
    }

    pub(super) fn call_on<T: Send + 'static>(
        &mut self,
        client: Option<Client>,
        cx: &mut Context<Self>,
        work: impl FnOnce(&Client) -> anyhow::Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, anyhow::Result<T>, &mut Context<Self>) + 'static,
    ) {
        let Some(client) = client else {
            toast::info(cx, "Not connected to a server", Some("This is the sample screen; start without --fixture to act on real sessions.".into()));
            return;
        };
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { work(&client) }).await;
            let _ = this.update(cx, |this, cx| {
                done(this, res, cx);
                cx.notify();
            });
        })
        .detach();
    }

    // --- the open session ---

    fn open_session(&mut self, id: &str, cx: &mut Context<Self>) {
        self.selected = Some(id.to_string());
        self.unread.remove(id);
        self.screen = Screen::Session;
        if !self.tabs.iter().any(|t| t == id) {
            self.tabs.push(id.to_string());
        }
        self.clear_snooze(id, cx);
        if self.open.as_ref().is_some_and(|o| o.id == id) {
            self.push_conversation(cx);
            cx.notify();
            return;
        }
        // The tab being left keeps its socket: it is an agent that goes on
        // working while another is looked at.
        if let Some(prev) = self.open.take() {
            if self.tabs.contains(&prev.id) {
                self.parked.push(prev);
            }
        }
        if let Some(i) = self.parked.iter().position(|o| o.id == id) {
            let o = self.parked.remove(i);
            self.open = Some(o);
            self.push_conversation(cx);
            self.refresh_shared(id, cx);
            cx.notify();
            return;
        }
        let Some(o) = self.connect_session(id, cx) else { return };
        self.open = Some(o);
        self.push_conversation(cx);
        self.refresh_shared(id, cx);
        cx.notify();
    }

    /// A live connection to a session, following its events; the caller
    /// decides whether it is the open one, a parked tab, or the quick panel's.
    fn connect_session(&mut self, id: &str, cx: &mut Context<Self>) -> Option<OpenSession> {
        let client = self.session_client(id)?;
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
        Some(OpenSession { id: id.to_string(), socket, chat, status: ConnStatus::Connecting, _task: task })
    }

    /// Whether the open session is shared, so Share can say "Shared" at rest.
    fn refresh_shared(&mut self, id: &str, cx: &mut Context<Self>) {
        let sid = id.to_string();
        let Some(client) = self.session_client(&sid) else { return };
        cx.spawn(async move |this, cx| {
            let q = sid.clone();
            let res = cx.background_spawn(async move { client.get_share(&q) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Ok(s) = res {
                    this.shared = Some((sid, s.is_some()));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Opens a session by id wherever it is: live, else resumed from Recent.
    fn open_any(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.fixture_rows.is_some() {
            self.selected = Some(id.to_string());
            self.screen = Screen::Session;
            return cx.notify();
        }
        if self.live.iter().any(|m| m.id == id) || !self.history.iter().any(|h| h.id == id) {
            self.open_session(id, cx);
        } else {
            self.resume(id, cx);
        }
    }

    /// The open session's id, "" when none is.
    pub(super) fn open_id(&self) -> String {
        self.open.as_ref().map(|o| o.id.clone()).unwrap_or_default()
    }

    /// A tab's session, open or parked.
    fn tab_session(&self, id: &str) -> Option<&OpenSession> {
        self.open.as_ref().filter(|o| o.id == id).or_else(|| self.parked.iter().find(|o| o.id == id))
    }

    /// Closing a tab only detaches the view: the session keeps running on its
    /// machine and stays in the sidebar. Ending it is a separate action. The
    /// neighbour takes focus, as in a terminal; the last one leaves for home.
    fn close_tab(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(i) = self.tabs.iter().position(|t| t == id) else { return };
        self.tabs.remove(i);
        self.parked.retain(|o| o.id != id);
        if self.open.as_ref().is_some_and(|o| o.id == id) {
            self.open = None;
            // Off the session screen nothing on screen should change under the
            // reader: the next tab is chosen when one is clicked.
            if self.screen == Screen::Session {
                match self.tabs.get(i).or_else(|| i.checked_sub(1).and_then(|j| self.tabs.get(j))).cloned() {
                    Some(next) => self.open_session(&next, cx),
                    None => self.go_home(cx),
                }
            }
        }
        cx.notify();
    }

    /// Drops the open session's socket and attaches again: after the server
    /// respawned it (another account), so the new process's numbering is read
    /// from the start.
    fn reattach(&mut self, cx: &mut Context<Self>) {
        if let Some(o) = self.open.take() {
            self.open_session(&o.id, cx);
        }
    }

    fn on_socket(&mut self, id: &str, batch: Vec<SocketUpdate>, cx: &mut Context<Self>) {
        let active = self.open.as_ref().is_some_and(|o| o.id == id);
        let Some(open) = self.open.as_mut().filter(|o| o.id == id).or_else(|| self.parked.iter_mut().find(|o| o.id == id))
        else {
            return;
        };
        let now = now_ms();
        for u in batch {
            match u {
                SocketUpdate::Status(s) => open.status = s,
                SocketUpdate::Event(ev) => open.chat.apply(*ev, now),
            }
        }
        // A parked tab only needs its dot repainted.
        if active && open.chat.ready && self.screen == Screen::Session {
            self.push_conversation(cx);
        }
        self.push_quick(cx);
        cx.notify();
    }

    fn push_conversation(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.open.as_ref() else { return };
        if !open.chat.ready {
            // Until the backlog lands, show the session's name and nothing of
            // the previous one.
            let chat = &open.chat;
            let placeholder = Conversation {
                id: Some(open.id.as_str().into()),
                title: crate::api::chat::display_title(&chat.title),
                project: crate::api::chat::project_name(&chat.cwd),
                model_label: crate::api::chat::model_label(&chat.model, &self.stats.model_versions),
                ..Default::default()
            };
            self.conversation.update(cx, |v, cx| v.set_conversation(placeholder, cx));
            return;
        }
        self.probe_worktree(false, cx);
        self.poll_previews(false, cx);
        let Some(open) = self.open.as_ref() else { return };
        let built = std::time::Instant::now();
        let mut conv = open.chat.conversation(now_ms(), &self.stats.model_versions);
        self.link_delegates(&mut conv);
        crate::perf::since(crate::perf::Counter::BuildMicros, built);
        // Pictures, checkpoints and uploads go to the session's own server.
        let server = self.session_client(&open.id).map(|c| c.base().to_string());
        conv.server = server.clone();
        if std::env::var_os("KUNAI_DESKTOP_DEBUG").is_some() {
            debug_dump(&conv, open.status);
        }
        let (running, mut model_label, mut effort) = (conv.running, conv.model_label.clone(), conv.effort_label.clone());
        let (open_id, family, open_effort, open_mode) = (
            open.id.clone(),
            crate::api::chat::model_family(&open.chat.model),
            open.chat.effort.clone(),
            open.chat.mode.clone(),
        );
        let account = self.session_account(&open_id);
        let moving = self.moving_to(&open_id);
        // Everything in this bar is about the session's own machine.
        let on = self.machine_of(&open_id);
        conv.brand = self.brand_on(&on, &account);
        let mut choices = Choices {
            groups: self.model_groups(&account, &on, cx),
            brand: self.brand_on(&on, &account),
            model: family,
            effort: open_effort,
            mode: open_mode,
            placeholder: "",
            new_session: false,
            provider: false,
            accounts: self.account_choices(&on),
            moving: moving.is_some(),
            account: moving.unwrap_or(account),
        };
        // On a provider the chip reads the real upstream model (gpt-5.5), not
        // the Claude slot it was spawned under, and the menu switches it.
        if let Some((provider, current)) = self.provider_of(&open_id) {
            // Prefer the owning server's model-tagged capacity. Older servers
            // retain the conservative model-family fallback, not the Claude slot.
            let window = crate::api::chat::context_window_reported(
                &current, self.stats_on(&self.machine_of(&open_id)).provider_context_windows.get(&provider),
            );
            conv.context_window = window;
            conv.context = (conv.context_tokens > 0).then(|| (conv.context_tokens as f32 / window as f32).clamp(0.0, 1.0));
            model_label = current.clone();
            effort = None;
            choices.model = current;
            choices.provider = true;
        }
        self.composer.update(cx, |c, cx| {
            c.set_state(running, model_label, effort, cx);
            c.set_choices(choices, cx);
            c.set_server(server, cx);
            c.set_conversation_state(&conv, cx);
        });
        let handed = std::time::Instant::now();
        self.conversation.update(cx, |v, cx| v.set_conversation(conv, cx));
        crate::perf::since(crate::perf::Counter::SetMicros, handed);
    }

    /// (provider, the model it serves) when the session runs on a provider:
    /// told apart by the provider->model map alone, already in /api/stats.
    fn provider_of(&self, id: &str) -> Option<(String, String)> {
        // The session's own hello first: the polled list runs a cycle late, and
        // right after a move onto a provider it still names the old account.
        let cli = self.session_account(id);
        let model = self.stats_on(&self.machine_of(id)).provider_models.get(&cli)?.clone();
        Some((cli, model))
    }

    /// The models a provider can serve: asked the first time its menu is
    /// built, and again each time the model menu opens. Asked only once, a
    /// list read from a server that was about to be updated (the app restarts
    /// its bundled server a moment after it starts) stayed the old server's
    /// answer for the life of the app. What is known stays on screen while
    /// the new answer is on its way.
    fn fetch_provider_models(&mut self, cli: &str, cx: &mut Context<Self>) {
        self.provider_served.entry(cli.to_string()).or_default();
        let name = cli.to_string();
        let open_id = self.open.as_ref().map(|o| o.id.clone()).unwrap_or_default();
        self.call_for(&open_id, cx, { let n = name.clone(); move |c| c.provider_models(&n) }, move |this, res, cx| {
            match res {
                Ok(list) => {
                    this.provider_served.insert(name, list);
                }
                // A failed re-read keeps the list it had rather than emptying it.
                Err(_) => return,
            }
            this.push_conversation(cx);
            this.refresh_home_composer(cx);
        });
    }

    /// Records the model a provider now runs, the server having just saved it.
    /// Into the poller's copy too: every session poll re-adopts that copy as
    /// the frame's stats, and until the next (slower) stats poll it still
    /// named the old model, so the button flipped back to it a second later.
    /// On the machine that saved it, which for a session is the session's.
    fn note_provider_model(&mut self, machine: &str, provider: &str, model: &str) {
        if machine == self.target {
            self.stats.provider_models.insert(provider.to_string(), model.to_string());
            self.stats.provider_context_windows.remove(provider);
        }
        if let Some(s) = self.lists.get_mut(machine).and_then(|l| l.stats.as_mut()) {
            s.provider_models.insert(provider.to_string(), model.to_string());
            s.provider_context_windows.remove(provider);
        }
    }

    /// The brand of an account or provider, by what the server says it is.
    pub(super) fn brand_for(&self, cli: &str) -> Brand {
        self.brand_on(&self.target.clone(), cli)
    }

    /// The brand of an account as `machine` describes it: two machines can
    /// give one name to different things.
    /// Point each delegate card at the session it started, found in the live
    /// list by the tool call id the server tagged the child with.
    fn link_delegates(&self, conv: &mut crate::model::Conversation) {
        for turn in &mut conv.turns {
            for b in &mut turn.blocks {
                let crate::model::Block::Delegate(card) = b else { continue };
                let Some(m) = self.live.iter().find(|m| m.delegate.as_ref().is_some_and(|d| d.tool_use_id == card.tool_id)) else { continue };
                let tag = m.delegate.clone().unwrap_or_default();
                let since = (m.turn_started_at > 0).then_some(m.turn_started_at);
                crate::api::chat::delegate::with_child(std::sync::Arc::make_mut(card), &m.id, &tag, since);
            }
        }
    }

    pub(super) fn brand_on(&self, machine: &str, cli: &str) -> Brand {
        let stats = self.stats_on(machine);
        brand::brand_of(
            cli,
            stats.provider_kinds.get(cli).map(String::as_str),
            stats.provider_models.get(cli).map(String::as_str),
        )
    }

    /// The account a session runs on when it names none: the machine's first.
    fn default_account(&self) -> String {
        self.default_account_on(&self.target.clone())
    }

    fn default_account_on(&self, machine: &str) -> String {
        self.stats_on(machine).clis.first().cloned().unwrap_or_default()
    }

    /// The model menu: the models of the account the session (or the
    /// new-session box) is on, and nobody else's. A Claude account lists the
    /// Claude families; a provider lists the models it serves, asked once.
    /// Moving to another account or provider is the account menu's job, so
    /// the model menu never lists a model that would move the session.
    fn model_groups(&mut self, on: &str, machine: &str, cx: &mut Context<Self>) -> Vec<ModelGroup> {
        let Some(current) = self.stats_on(machine).provider_models.get(on).cloned() else {
            return vec![ModelGroup {
                brand: Brand::Claude,
                title: "Claude".into(),
                account: on.to_string(),
                models: self.model_choices(),
                current: true,
            }];
        };
        let served = self.provider_served.get(on).cloned();
        if served.is_none() {
            self.fetch_provider_models(on, cx);
        }
        let models = net::provider_model_choices(&current, &served.unwrap_or_default()).into_iter().map(|m| (m.clone(), m)).collect();
        vec![ModelGroup { brand: self.brand_on(machine, on), title: on.to_string(), account: on.to_string(), models, current: true }]
    }

    /// A model from another provider's group: move the session there and run
    /// that model, in ONE request. The model menu no longer offers other
    /// accounts' models (moving is the account menu's job), so nothing emits
    /// this today; it stays for a menu that groups several again. As a move followed by a model change, the
    /// second step raced the first respawn: a set_model sent on the old socket
    /// was answered by the new process's hello, which named the default tier,
    /// so the button read Opus over a session running Haiku.
    fn switch_model(&mut self, account: String, model: String, cx: &mut Context<Self>) {
        let live = self.open.as_ref().and_then(|o| self.live.iter().find(|m| m.id == o.id)).map(|m| m.id.clone());
        let Some(id) = live else {
            return toast::error(
                cx,
                format!("Could not move to {account}"),
                Some("This session has ended, so there is nothing to switch. Reopen it from Recent to carry on.".into()),
            );
        };
        if account.is_empty() {
            return toast::error(cx, "No Claude account on this machine", None);
        }
        let machine = self.machine_of(&id);
        let to_provider = self.stats_on(&machine).provider_models.contains_key(&account);
        toast::info(cx, format!("Moving to {account}\u{2026}"), Some("The session restarts there; the conversation carries on.".into()));
        let send = (account.clone(), model.clone());
        self.call_for(&id.clone(), cx, move |c| c.set_account_model(&id, &send.0, &send.1), move |this, res, cx| match res {
            Ok(meta) => {
                if let Some(m) = this.live.iter_mut().find(|m| m.id == meta.id) {
                    m.cli = account.clone();
                }
                // The provider now runs the model picked (the server saved it),
                // so the button reads it before the next stats poll.
                if to_provider {
                    this.note_provider_model(&machine, &account, &model);
                }
                this.reattach(cx);
                let label = if to_provider { model.clone() } else { crate::api::chat::model_label(&model, &this.stats.model_versions) };
                toast::success(cx, format!("Now on {account}"), Some(label));
                this.push_conversation(cx);
                this.kick();
            }
            Err(e) => toast::error(cx, format!("Could not move to {account}"), Some(format!("{e:#}"))),
        });
    }

    /// Switches a provider session's upstream model. The server respawns the
    /// session to bake the model into its environment, so the socket follows.
    fn set_provider_model(&mut self, model: String, cx: &mut Context<Self>) {
        let Some(id) = self.open.as_ref().map(|o| o.id.clone()) else { return };
        if self.provider_of(&id).is_some_and(|(_, cur)| cur == model) {
            return;
        }
        toast::info(cx, format!("Switching to {model}\u{2026}"), Some("The session restarts on the new model; the conversation carries on.".into()));
        let machine = self.machine_of(&id);
        self.call_for(&id.clone(), cx, { let m = model.clone(); move |c| c.set_provider_model(&id, &m) }, move |this, res, cx| match res {
            Ok(meta) => {
                if !meta.cli.is_empty() {
                    this.note_provider_model(&machine, &meta.cli, &model);
                }
                this.reattach(cx);
                toast::success(cx, format!("Now on {model}"), None);
                this.kick();
            }
            Err(e) => toast::error(cx, format!("Could not switch to {model}"), Some(format!("{e:#}"))),
        });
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
        let mut label = crate::api::chat::model_label(&self.home.model, &self.stats.model_versions);
        let mut effort = crate::ui::composer::effort_label(&self.home.effort);
        let account = if self.home.cli.is_empty() { self.default_account() } else { self.home.cli.clone() };
        let mut choices = Choices {
            groups: self.model_groups(&account, &self.target.clone(), cx),
            brand: self.brand_for(&account),
            model: self.home.model.clone(),
            effort: self.home.effort.clone(),
            mode: self.home.mode.clone(),
            placeholder: "Describe a task\u{2026}",
            new_session: true,
            provider: false,
            accounts: self.account_choices(&self.target.clone()),
            account: account.clone(),
            moving: false,
        };
        // Uploads from the new-session box go to the machine it starts on.
        let server = self.client_of(&self.target.clone()).map(|c| c.base().to_string());
        // A new session on a provider starts on the model picked for it, else
        // the one the provider runs now.
        if let Some(runs) = self.stats.provider_models.get(&account) {
            let model = if self.home.provider_model.is_empty() { runs.clone() } else { self.home.provider_model.clone() };
            label = model.clone();
            effort = None;
            choices.model = model;
            choices.provider = true;
        }
        self.home_composer.update(cx, |c, cx| {
            c.set_state(false, label, effort, cx);
            c.set_choices(choices, cx);
            c.set_server(server, cx);
        });
    }

    /// Effort is a restart on the server (same id); the socket follows it.
    fn set_effort(&mut self, effort: String, cx: &mut Context<Self>) {
        let Some(open) = self.open.as_mut() else { return };
        let id = open.id.clone();
        open.chat.effort = effort.clone();
        self.push_conversation(cx);
        self.call_for(&id.clone(), cx, move |c| c.set_effort(&id, &effort), |_, res, cx| {
            if let Err(e) = res {
                toast::error(cx, "Could not change the effort", Some(format!("{e:#}")));
            }
        });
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
            ComposerEvent::SetModel(m) if self.open.as_ref().is_some_and(|o| self.provider_of(&o.id).is_some()) => {
                self.set_provider_model(m.clone(), cx)
            }
            ComposerEvent::SwitchModel { account, model } => self.switch_model(account.clone(), model.clone(), cx),
            ComposerEvent::SetModel(m) => {
                self.send(Command::set_model(m.clone()));
                if let Some(open) = self.open.as_mut() {
                    open.chat.model = m.clone();
                }
                self.push_conversation(cx);
            }
            ComposerEvent::SetMode(m) => {
                self.send(Command::set_mode(m.clone()));
                // Not set locally: the server can refuse a mode (Yolo on a shared
                // session), and the button must never claim a mode the session is
                // not in. The broadcast that follows is what moves it.
            }
            ComposerEvent::SetEffort(e) => self.set_effort(e.clone(), cx),
            ComposerEvent::SetAccount(name) => self.choose_account(name.clone(), cx),
            ComposerEvent::ModelsOpened => {
                if let Some((provider, _)) = self.open.as_ref().and_then(|o| self.provider_of(&o.id)) {
                    self.fetch_provider_models(&provider, cx);
                }
            }
            ComposerEvent::AccountsOpened => {
                let id = self.open.as_ref().map(|o| o.id.clone());
                self.refresh_quotas(id, cx)
            }
            ComposerEvent::SendWith { text, attachments } => {
                self.send(Command::prompt_with(text.trim(), attachments.clone()))
            }
            ComposerEvent::StopLoop => self.send(Command::stop_loop()),
            ComposerEvent::Error(title, detail) => toast::error(cx, title.clone(), detail.clone()),
        }
        cx.notify();
    }

    /// Pages in the turns just older than what is loaded, as the web's
    /// loadOlder does on reaching the top.
    fn load_older(&mut self, cx: &mut Context<Self>) {
        let client = self.open.as_ref().and_then(|o| self.session_client(&o.id));
        let (Some(client), Some(open)) = (client, self.open.as_mut()) else { return };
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
                        toast::error(cx, "Could not load earlier messages", Some(format!("{e:#}")));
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
            // Not optimistic: the server re-announces it as a steer, or refuses.
            ConversationEvent::SendNowQueued(qid) => self.send(Command::send_now(qid.to_string())),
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
            ConversationEvent::OpenSession(id) => self.open_session(&id.to_string(), cx),
            ConversationEvent::OpenAgent(id) => self.set_overlay(Overlay::Agent { tool_use_id: id.to_string(), all: false }, cx),
            ConversationEvent::Error(title, detail) => toast::error(cx, title.clone(), detail.clone()),
            // In kunai's words, with the way to Accounts on the toast itself.
            ConversationEvent::SignedOut(msg) => {
                let (title, detail) = match msg.split_once(". ") {
                    Some((a, b)) => (format!("{a}."), Some(b.to_string())),
                    None => (msg.clone(), None),
                };
                let run: crate::ui::alert::Handler = std::rc::Rc::new(|window, cx| window.dispatch_action(Box::new(OpenAccounts), cx));
                toast::error_with(cx, title, detail, toast::Action { label: "Open Accounts".into(), run });
            }
            ConversationEvent::Notice(title, detail) => toast::success(cx, title.clone(), detail.clone()),
            // A question takes the keyboard only from an empty composer: a
            // half-written message keeps it, and its digits are not picks.
            ConversationEvent::QuestionShown => {
                if self.composer.read(cx).text().trim().is_empty() {
                    self.conversation.update(cx, |v, cx| v.focus_question(cx));
                }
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

    /// Starts (or resumes) a session on machine `on`.
    fn create(&mut self, on: String, body: CreateSession, prompt: Option<Command>, worktree_of: Option<crate::api::worktrees::NewWorktree>, cx: &mut Context<Self>) {
        let resuming = !body.resume.is_empty();
        if resuming {
            self.resuming = Some(body.resume.clone());
        }
        // Whatever was being asked about is superseded by this.
        self.resume_ask = None;
        // Kept to ask again from the card, if the server says the
        // conversation is open elsewhere.
        let retry = body.clone();
        let client = self.client_of(&on);
        // What to put back in the box if the session cannot start.
        let draft = prompt.as_ref().map(|p| p.text.clone()).unwrap_or_default();
        self.call_on(
            client,
            cx,
            move |c| {
                let mut body = body;
                // A worktree is made first and handed to the session as a
                // path; the server makes it the session's folder.
                if let Some(new) = worktree_of {
                    // Unless a name was typed, the worktree is named from what
                    // the first message asks for.
                    let task = prompt.as_ref().map(|p| p.text.as_str()).unwrap_or("");
                    body.worktree = c.create_worktree(&new, task).map_err(|e| e.context(wtstart::WorktreeFailed))?;
                }
                c.create_session(&body).map(|m| (m, prompt))
            },
            move |this, res, cx| {
                this.resuming = None;
                match res {
                    Ok((mut meta, prompt)) => {
                        meta.machine = on.clone();
                        let id = meta.id.clone();
                        if !this.live.iter().any(|m| m.id == id) {
                            this.live.push(meta);
                        }
                        this.open_session(&id, cx);
                        if let Some(p) = prompt {
                            this.send(p);
                        }
                        this.kick();
                    }
                    Err(e) if e.downcast_ref::<crate::api::rest::OpenElsewhere>().is_some() => {
                        if let Some(refused) = e.downcast_ref::<crate::api::rest::OpenElsewhere>() {
                            this.ask_open_elsewhere(on, retry, refused, cx);
                        }
                    }
                    Err(e) if e.downcast_ref::<wtstart::WorktreeFailed>().is_some() => {
                        this.restore_home_draft(&draft, cx);
                        this.wt_create_failed(&e, cx)
                    }
                    Err(e) => {
                        this.restore_home_draft(&draft, cx);
                        let what = if resuming { "resume" } else { "start" };
                        toast::error(cx, format!("Could not {what} the session"), Some(format!("{e:#}")));
                    }
                }
            },
        );
        cx.notify();
    }

    /// A Recent row: continue that transcript, the way the web's resumeById
    /// does (create with `resume`, on the account it belongs to).
    pub(super) fn resume(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.live.iter().any(|m| m.id == id) {
            return self.open_session(id, cx);
        }
        if self.resuming.is_some() {
            return;
        }
        let Some(h) = self.history.iter().find(|h| h.id == id).cloned() else {
            // From the full list (the palette): only the id and folder are known.
            return self.resume_entry(id, cx);
        };
        self.selected = Some(id.to_string());
        self.clear_snooze(id, cx);
        let body = CreateSession { cwd: h.cwd, title: h.title, resume: h.id, cli: h.cli, check_elsewhere: true, ..Default::default() };
        self.create(h.machine, body, None, None, cx);
    }

    /// Resumes a session known only from the palette's full history list.
    fn resume_entry(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(h) = self.overlay_history().into_iter().find(|h| h.id == id) else { return };
        self.selected = Some(id.to_string());
        let body = CreateSession { cwd: h.cwd, title: h.title, resume: h.id, cli: h.cli, check_elsewhere: true, ..Default::default() };
        self.create(h.machine, body, None, None, cx);
    }

    fn on_home_composer(&mut self, ev: &ComposerEvent, cx: &mut Context<Self>) {
        let text = match ev {
            ComposerEvent::Send(text) => text,
            // Files staged on the new-session box were uploaded to the machine
            // the session starts on, so they go with its first message.
            ComposerEvent::SendWith { text, attachments } => return self.start_from_home(text.clone(), attachments.clone(), cx),
            ComposerEvent::SetModel(m) => {
                let account = if self.home.cli.is_empty() { self.default_account() } else { self.home.cli.clone() };
                if self.stats.provider_models.contains_key(&account) {
                    return self.home_pick(|h| h.provider_model = m.clone(), cx);
                }
                return self.home_pick(|h| h.model = m.clone(), cx);
            }
            // The new session starts on that provider or account instead.
            ComposerEvent::SwitchModel { account, model } => {
                let runs = self.stats.provider_models.get(account).cloned();
                let (account, model) = (account.clone(), model.clone());
                return self.home_pick(
                    move |h| {
                        h.cli = account;
                        match runs {
                            Some(runs) => h.provider_model = if runs == model { String::new() } else { model },
                            None => {
                                h.model = model;
                                h.provider_model.clear();
                            }
                        }
                    },
                    cx,
                );
            }
            ComposerEvent::SetEffort(e) => return self.home_pick(|h| h.effort = e.clone(), cx),
            ComposerEvent::SetMode(m) => return self.home_pick(|h| h.mode = m.clone(), cx),
            // Where the new session will start; its model follows the account.
            ComposerEvent::SetAccount(name) => {
                let name = name.clone();
                return self.home_pick(
                    move |h| {
                        h.cli = name;
                        h.provider_model.clear();
                    },
                    cx,
                );
            }
            ComposerEvent::AccountsOpened => return self.refresh_quotas(None, cx),
            ComposerEvent::ModelsOpened => {
                let account = if self.home.cli.is_empty() { self.default_account() } else { self.home.cli.clone() };
                if self.stats.provider_models.contains_key(&account) {
                    self.fetch_provider_models(&account, cx);
                }
                return;
            }
            ComposerEvent::Error(title, detail) => return toast::error(cx, title.clone(), detail.clone()),
            // The new-session box has no loop to stop.
            ComposerEvent::StopLoop | ComposerEvent::Stop => return,
        };
        self.start_from_home(text.clone(), Vec::new(), cx);
    }

    fn start_from_home(&mut self, text: String, attachments: Vec<crate::api::wire::Attachment>, cx: &mut Context<Self>) {
        let text = text.trim().to_string();
        if text.is_empty() && attachments.is_empty() {
            return;
        }
        let Some(cwd) = self.home.project.clone() else {
            // The box cleared itself on Send; give the words back, or a
            // first prompt is lost to a folder nobody had picked yet.
            self.restore_home_draft(&text, cx);
            toast::error(cx, "Pick a project folder first", Some("Choose one under the box, then send again.".into()));
            return;
        };
        let worktree = self.new_worktree(&cwd, cx);
        if worktree.is_some() {
            self.wt_started(cx);
        }
        let body = CreateSession {
            cwd,
            model: self.home.model.clone(),
            effort: self.home.effort.clone(),
            mode: self.home.mode.clone(),
            cli: self.home.cli.clone(),
            provider_model: self.home.provider_model.clone(),
            ..Default::default()
        };
        let first = if attachments.is_empty() { Command::prompt(text) } else { Command::prompt_with(text, attachments) };
        self.create(self.target.clone(), body, Some(first), worktree, cx);
    }

    /// Puts a prompt that could not start a session back in the new-session
    /// box, unless something has been typed there since.
    fn restore_home_draft(&mut self, text: &str, cx: &mut Context<Self>) {
        if text.is_empty() {
            return;
        }
        self.home_composer.update(cx, |c, cx| {
            if c.text().trim().is_empty() {
                c.set_text(text, cx);
            }
        });
    }

    fn home_pick(&mut self, set: impl FnOnce(&mut HomeState), cx: &mut Context<Self>) {
        set(&mut self.home);
        self.refresh_home_composer(cx);
        cx.notify();
    }

    /// Whether the chosen folder can hold a worktree, asked once per folder.
    fn probe_repo(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.home.project.clone() else { return };
        if self.home.is_repo.contains_key(&path) || self.client.is_none() {
            return;
        }
        self.home.is_repo.insert(path.clone(), false);
        self.call(cx, { let p = path.clone(); move |c| Ok(c.is_repo(&p)) }, move |this, res, _| {
            if let Ok(ok) = res {
                this.home.is_repo.insert(path, ok);
            }
        });
    }

    fn set_home_project(&mut self, path: String, cx: &mut Context<Self>) {
        if self.home.project.as_deref() != Some(path.as_str()) {
            self.home.wt_base.clear();
            self.home.branches = None;
        }
        self.home.project = Some(path);
        self.probe_repo(cx);
        cx.notify();
    }

    pub(super) fn go_home(&mut self, cx: &mut Context<Self>) {
        self.screen = Screen::Home;
        self.selected = None;
        self.overlay = None;
        cx.notify();
    }

    /// Shows one of the other screens, building its view the first time and
    /// asking it to refresh every time.
    pub(super) fn show_screen(&mut self, screen: Screen, cx: &mut Context<Self>) {
        self.overlay = None;
        self.screen = screen;
        self.selected = None;
        let client = self.view_client.clone();
        match screen {
            Screen::Usage => {
                let v = self
                    .usage_view
                    .get_or_insert_with(|| {
                        let v = cx.new(|cx| {
                            let mut v = UsageView::new(client, cx);
                            v.set_hosted();
                            v
                        });
                        // Its toolbar is drawn in this bar, so it is redrawn
                        // whenever the screen changes.
                        cx.observe(&v, |_, _, cx| cx.notify()).detach();
                        v
                    })
                    .clone();
                v.update(cx, |v, cx| v.refresh(cx));
            }
            Screen::Reviews => {
                if self.reviews_view.is_none() {
                    let v = cx.new(|cx| ReviewsView::new(client, cx));
                    self._subscriptions.push(cx.subscribe(&v, |this, _, ev: &ReviewsEvent, cx| match ev {
                        ReviewsEvent::OpenSession(id) => {
                            // Live by contract (see ReviewsEvent): attach.
                            let id = id.clone();
                            this.open_session(&id, cx);
                        }
                    }));
                    self.reviews_view = Some(v);
                }
                if let Some(v) = self.reviews_view.clone() {
                    v.update(cx, |v, cx| v.refresh(cx));
                }
            }
            Screen::Home | Screen::Session => {}
        }
        cx.notify();
    }

    fn select_row(&mut self, row: &SessionSummary, cx: &mut Context<Self>) {
        self.unread.remove(&*row.id);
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

    // --- session actions (the web's SessionMenu and chat header) ---

    fn patch_lists(&mut self, id: &str, f: impl Fn(&mut String, &mut bool, &mut String)) {
        for m in self.live.iter_mut().filter(|m| m.id == id) {
            f(&mut m.title, &mut m.pinned, &mut m.workspace);
        }
        for h in self.history.iter_mut().filter(|h| h.id == id) {
            f(&mut h.title, &mut h.pinned, &mut h.workspace);
        }
    }

    fn set_pinned(&mut self, id: &str, pinned: bool, cx: &mut Context<Self>) {
        self.patch_lists(id, |_, p, _| *p = pinned);
        let sid = id.to_string();
        self.call_for(&id.to_string(), cx, move |c| c.patch_session(&sid, serde_json::json!({ "pinned": pinned })), move |this, res, cx| {
            if let Err(e) = res {
                toast::error(cx, if pinned { "Could not pin it" } else { "Could not unpin it" }, Some(format!("{e:#}")));
            }
            this.kick();
        });
    }

    /// Parks a session on the snoozed shelf until `until` (unix ms; 0 wakes
    /// it). Applied to both lists at once so the row moves at the click; the
    /// server's copy is what makes it hold across devices.
    fn set_snooze(&mut self, id: &str, until: i64, cx: &mut Context<Self>) {
        let at = if until > 0 { now_ms() } else { 0 };
        for m in self.live.iter_mut().filter(|m| m.id == id) {
            (m.snoozed_until, m.snoozed_at) = (until, at);
        }
        for h in self.history.iter_mut().filter(|h| h.id == id) {
            (h.snoozed_until, h.snoozed_at) = (until, at);
        }
        let sid = id.to_string();
        self.call_for(&id.to_string(), cx, move |c| c.patch_session(&sid, serde_json::json!({ "snoozed_until": until })), move |this, res, cx| {
            if let Err(e) = res {
                toast::error(cx, if until > 0 { "Could not snooze it" } else { "Could not wake it" }, Some(format!("{e:#}")));
            }
            this.kick();
        });
    }

    /// Looking at a session is what retires its snooze, and with it the Woke
    /// note (server-side, so it clears on other devices too).
    fn clear_snooze(&mut self, id: &str, cx: &mut Context<Self>) {
        let snoozed = self.live.iter().any(|m| m.id == id && m.snoozed_until > 0)
            || self.history.iter().any(|h| h.id == id && h.snoozed_until > 0);
        if snoozed {
            self.set_snooze(id, 0, cx);
        }
    }

    /// An empty name clears the override, back to the derived title.
    fn rename(&mut self, id: &str, name: String, workspace: bool, cx: &mut Context<Self>) -> bool {
        let name = name.trim().to_string();
        if !workspace && !name.is_empty() {
            self.patch_lists(id, |t, _, _| *t = name.clone());
        }
        if workspace {
            self.patch_lists(id, |_, _, w| *w = name.clone());
        }
        let (sid, body) =
            (id.to_string(), if workspace { serde_json::json!({ "workspace": name }) } else { serde_json::json!({ "name": name }) });
        self.call_for(&id.to_string(), cx, move |c| c.patch_session(&sid, body), move |this, res, cx| {
            if let Err(e) = res {
                toast::error(cx, if workspace { "Could not name the workspace" } else { "Could not rename it" }, Some(format!("{e:#}")));
            }
            this.kick();
        });
        true
    }

    /// Ends the process and keeps the transcript, so it stays in Recent.
    fn close_session(&mut self, id: &str, cx: &mut Context<Self>) {
        let sid = id.to_string();
        self.call_for(&sid.clone(), cx, { let s = sid.clone(); move |c| c.close_session(&s) }, move |this, res, cx| match res {
            Ok(()) => {
                this.live.retain(|m| m.id != sid);
                // The session is gone, so its tab goes with it.
                this.close_tab(&sid, cx);
                if this.open.as_ref().is_some_and(|o| o.id == sid) {
                    this.open = None;
                    if this.screen == Screen::Session {
                        this.go_home(cx);
                    }
                }
                toast::success(cx, "Session closed", Some("It stays in Recent, ready to resume.".into()));
                this.kick();
            }
            Err(e) => toast::error(cx, "Could not close the session", Some(format!("{e:#}"))),
        });
    }

    /// Moves the open session to another account, or picks the account a new
    /// session starts on.
    // --- derived ---

    /// The sidebar, by the web's rules (see api::sidebar).
    fn sidebar_model(&self) -> crate::api::sidebar::Sidebar {
        self.sidebar_for(self.machine_filter.clone())
    }

    /// The sidebar for one machine (Some(key)) or for all of them (None).
    pub(super) fn sidebar_for(&self, filter: Option<String>) -> crate::api::sidebar::Sidebar {
        let machine = self.machine_name();
        let history: Vec<HistoryEntry> =
            self.history.iter().filter(|h| filter.as_ref().is_none_or(|f| *f == h.machine)).cloned().collect();
        let live: Vec<LiveRow> = self
            .live
            .iter()
            .filter(|m| filter.as_ref().is_none_or(|f| *f == m.machine))
            .map(|m| {
                let mut row = crate::api::sidebar::live_row(m, &machine);
                let mut looping = false;
                // The open session's socket knows more than the poll: its state
                // is a cycle fresher, and only it knows about a running loop.
                if let Some(o) = self.tab_session(&m.id).filter(|o| o.chat.heard) {
                    // Untitled everywhere stays called by its folder, as the web does.
                    if m.title.trim().is_empty() && !o.chat.title.trim().is_empty() {
                        row.title = o.chat.display_title();
                    }
                    row.state = crate::api::sidebar::state_of(&o.chat.state);
                    if row.state == SessionState::Running {
                        row.turn_started_ms = o.chat.turn_started_ms.or(row.turn_started_ms);
                    }
                    if let Some(n) = o.chat.note() {
                        row.note = Some(n);
                        looping = true;
                    }
                }
                if self.resuming.as_deref() == Some(&m.id) {
                    row.title = "Resuming\u{2026}".into();
                }
                LiveRow { meta: m, row, looping }
            })
            .collect();
        let mut sb = crate::api::sidebar::build(&live, &history, &machine, now_ms());
        // A delegated session sits right after the session that asked for it.
        let parents: HashMap<&str, &str> = self
            .live
            .iter()
            .map(|m| (m.id.as_str(), m.parent.as_str()))
            .chain(self.history.iter().map(|h| (h.id.as_str(), h.parent.as_str())))
            .filter(|(_, p)| !p.is_empty())
            .collect();
        if !parents.is_empty() {
            for g in &mut sb.groups {
                let rows = std::mem::take(&mut g.rows);
                g.rows = crate::api::sidebar::nest_delegates(rows, |id| parents.get(id).copied().unwrap_or("").to_string());
            }
        }
        if let Some(r) = &self.resuming {
            for row in sb.groups.iter_mut().flat_map(|g| g.rows.iter_mut()).chain(sb.pinned.iter_mut()) {
                if &*row.id == r.as_str() {
                    row.title = "Resuming\u{2026}".into();
                }
            }
        }
        // Each row names the machine it is on, for the sidebar to show when
        // there is more than one.
        let labels = self.machine_labels();
        let label_of = |id: &str| {
            let k = self.machine_of(id);
            labels.iter().find(|(x, _)| *x == k).map(|(_, l)| l.clone()).unwrap_or_default()
        };
        for row in sb.pinned.iter_mut().chain(sb.working.iter_mut()).chain(sb.snoozed.iter_mut()).chain(sb.groups.iter_mut().flat_map(|g| g.rows.iter_mut())) {
            row.machine = label_of(&row.id).into();
        }
        sb
    }

    /// The machine as a person names it: the host name without its domain.
    fn machine_name(&self) -> String {
        // A peer goes by its registry label: two kunais on one host share a
        // host name, and the label is what the person chose to call it.
        if !self.target.is_empty() && self.fixture_rows.is_none() {
            return self.machine_label(&self.target);
        }
        short_host(&self.stats.hostname)
    }

    fn needs_you(&self) -> Vec<SessionSummary> {
        let sb = self.sidebar_model();
        sb.working.into_iter().chain(sb.pinned).filter(|r| r.state == SessionState::AwaitingPermission).collect()
    }

    /// Project folders a new session can start in: every codebase a live or
    /// recent session belongs to, live ones first.
    /// Only the target machine's: a folder is a place on one machine.
    fn project_choices(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let paths = self
            .live
            .iter()
            .filter(|m| m.machine == self.target)
            .map(|m| [m.repo.as_str(), m.project.as_str(), m.cwd.as_str()])
            // A folder that no longer exists is no place to start: offered
            // (and picked by default, as the newest), the first Send failed
            // with "not a directory". The sidebar hides these for the same
            // reason.
            .chain(
                self.history
                    .iter()
                    .filter(|h| h.machine == self.target && !h.cwd_gone)
                    .map(|h| [h.repo.as_str(), h.project.as_str(), h.cwd.as_str()]),
            );
        for p in paths {
            if let Some(p) = p.into_iter().find(|p| !p.is_empty())
                && !out.iter().any(|o| o == p)
            {
                out.push(p.to_string());
            }
        }
        out
    }

    /// The account the open session runs on, or the one a new session will.
    fn current_account(&self) -> String {
        let default = self.stats.clis.first().cloned().unwrap_or_else(|| "Claude".into());
        let session = (self.screen == Screen::Session)
            .then(|| self.open.as_ref().and_then(|o| self.live.iter().find(|m| m.id == o.id)))
            .flatten();
        match session {
            Some(m) => self.session_account(&m.id),
            None if !self.home.cli.is_empty() => self.home.cli.clone(),
            None => self.usage.as_ref().map(|u| u.cli.clone()).filter(|c| !c.is_empty()).unwrap_or(default),
        }
    }

    // --- overlays ---

    pub(super) fn set_overlay(&mut self, o: Overlay, cx: &mut Context<Self>) {
        self.overlay = Some(o);
        cx.notify();
    }

    /// Closes whatever floats, and gives the keyboard back to the screen.
    pub(super) fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay.take().is_none() {
            return;
        }
        match self.screen {
            Screen::Session => self.composer.update(cx, |c, cx| c.focus(window, cx)),
            Screen::Home => self.home_composer.update(cx, |c, cx| c.focus(window, cx)),
            _ => window.focus(&self.focus, cx),
        }
        cx.notify();
    }

    /// Where the top bar's title starts: 16px after the open sidebar, or
    /// after the rail, the window buttons and the toggle when it is closed
    /// (topbar.rs).
    pub(super) fn title_x(&self, window: &Window) -> f32 {
        if self.collapsed { rail::RAIL_W + rail::bar_pad(window) } else { sidebar::SIDEBAR_W + 16. }
    }

    /// A point just under the top bar, `x` from the left of the window.
    pub(super) fn under_bar(x: f32) -> Point<Pixels> {
        point(px(x), px(50.))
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
                Block::Chart(c) => out.push_str(&format!("    chart: {:?} {:?}\n", c.spec.kind, c.spec.title)),
                Block::Delegate(c) => out.push_str(&format!("    delegate: {} {} {:?}\n", c.account, c.status, c.child)),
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
        // On Windows the system moves the window itself (and snaps it, and
        // maximises it on a double click) once it knows this is a title bar.
        el.when(crate::ui::wincontrols::SHOWN, |d| d.window_control_area(gpui::WindowControlArea::Drag)).on_mouse_down(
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

    fn render_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let full = |child: gpui::AnyElement| div().flex_1().min_h_0().flex().flex_col().child(child).into_any_element();
        let previews = if self.screen == Screen::Session { self.render_previews(cx) } else { None };
        // Above the composer, before the previews: each is a decision about
        // the conversation itself (elsewhere.rs).
        let ask = if self.screen == Screen::Session { self.render_resume_ask(cx) } else { None };
        let banner = if self.screen == Screen::Session { self.render_elsewhere_banner(cx) } else { None };
        match self.screen {
            Screen::Home => self.render_home(window, cx),
            Screen::Session => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .children(self.render_worktree(cx))
                .child(div().flex_1().min_h_0().flex().flex_col().child(self.conversation.clone()))
                .child(
                    div()
                        .flex_none()
                        .px(px(28.))
                        .pt(px(6.))
                        .pb(px(18.))
                        .child(
                            div()
                                .w_full()
                                .max_w(px(760.))
                                .mx_auto()
                                .flex()
                                .flex_col()
                                .children(ask)
                                .children(banner)
                                .children(previews)
                                .child(self.composer.clone()),
                        ),
                )
                .into_any_element(),
            Screen::Usage => match &self.usage_view {
                Some(v) => full(v.clone().into_any_element()),
                None => div().into_any_element(),
            },
            Screen::Reviews => match &self.reviews_view {
                Some(v) => full(v.clone().into_any_element()),
                None => div().into_any_element(),
            },
        }
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf::count(crate::perf::Counter::ShellRender);
        let t = theme::calm();
        let side_bg = theme::astra().side;
        // Open or folded, the sidebar runs the full height (its top holds the
        // window buttons on a Mac) and the page beside it carries the top bar.
        let (sidebar, main) = if self.collapsed {
            let page = div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .bg(t.canvas)
                .child(self.render_topbar(window, cx))
                .child(self.render_screen(window, cx));
            (Some(self.render_rail(window, cx)), page)
        } else {
            let page = div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .bg(t.canvas)
                // The sidebar is a shade warmer than the page and the page starts at a
                // hairline, so the two read as separate places without a heavy rule.
                .border_l_1()
                .border_color(theme::astra().rule)
                .child(self.render_topbar(window, cx))
                .child(self.render_screen(window, cx));
            (Some(self.render_open_sidebar(window, cx)), page)
        };

        // Settings takes the whole window: its tree where the sidebar was,
        // its page where the screen was.
        let (sidebar, main) = match self.render_settings(window, cx) {
            Some(settings) => (None, div().flex_1().min_w_0().h_full().child(settings)),
            None => (sidebar, main),
        };
        let overlay = self.render_overlay(window, cx);
        let add_machine = crate::ui::addmachine::render(cx);
        let page_left = if self.collapsed { rail::RAIL_W } else { sidebar::SIDEBAR_W };
        let server_setup = crate::ui::serversetup::render(page_left, cx);
        let toasts = toast::render(cx, 62.);

        div()
            .id("shell")
            .key_context("Shell")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, window, cx| this.menu_key(ev, window, cx)))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| this.toggle_sidebar(cx)))
            .on_action(cx.listener(|this, _: &crate::app::ToggleQuick, _, cx| this.toggle_quick(cx)))
            .on_action(cx.listener(|this, _: &NewSession, window, cx| this.new_session(window, cx)))
            .on_action(cx.listener(|this, _: &Search, window, cx| this.toggle_search(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleSettings, _, cx| this.toggle_settings(cx)))
            // A signed-out session's toast: Settings at Accounts, on the
            // machine the session runs on.
            .on_action(cx.listener(|this, _: &OpenAccounts, _, cx| {
                let machine = this.open.as_ref().and_then(|o| this.live.iter().find(|m| m.id == o.id)).map(|m| m.machine.clone()).unwrap_or_default();
                let v = this.open_settings(cx);
                v.update(cx, |v, cx| {
                    if machine.is_empty() {
                        v.show(crate::ui::settings::Tab::Accounts, cx)
                    } else {
                        v.open_accounts_for(&machine, cx)
                    }
                });
            }))
            // The mic with no voice key: Settings, at the row that takes one.
            .on_action(cx.listener(|this, _: &crate::ui::composer::OpenVoiceSettings, window, cx| {
                let v = this.open_settings(cx);
                v.update(cx, |v, cx| v.open_voice(window, cx));
                // The key's field has the keyboard; Settings must not take it.
                this.dock.focus = false;
            }))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| {
                if this.overlay.is_some() {
                    this.close_overlay(window, cx);
                } else {
                    this.dismiss_settings(cx);
                }
            }))
            .relative()
            .size_full()
            .flex()
            .bg(side_bg)
            .text_color(t.text)
            .font_family(theme::SANS)
            .children(sidebar)
            .child(main)
            .children(crate::ui::wincontrols::render(window, cx))
            .children(overlay)
            .children(add_machine)
            .children(server_setup)
            .children(toasts)
            // The theme switch's circle, over everything (reveal.rs).
            .child(reveal::overlay())
    }
}

/// The sidebar's ground (the window behind it), a shade warmer than the page,
/// and the hairline where the page begins.

/// The scrim behind a dialog.
pub(crate) fn scrim_color() -> gpui::Rgba {
    theme::calm().scrim
}
