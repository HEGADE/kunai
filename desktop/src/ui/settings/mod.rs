// Settings: a place of its own. Opening it swaps the app's sidebar for the
// Settings tree (treeview.rs) and the main area for the page picked in it
// (page.rs), and "Back to sessions" (or Escape) swaps them back. The tree is
// "App" and its pages, then every kunai machine with its own: the
// machine the window is pointed at open, the others folded (tree.rs).
//
// Contract with the shell (do not change the signatures without changing the
// shell): `SettingsView::new(client, cx)` builds it, the shell calls `refresh`
// each time Settings opens, `open_accounts_for` lands on one machine's
// accounts, `dismiss` answers Escape (a menu, then a flow, before Settings
// itself), and the view emits `SettingsEvent::Close` for Back to sessions.
//
// Files:
//   mod.rs        state, plumbing, which page is up and what it loads
//   tree.rs       the tree as data and its fold rule; treeview.rs draws it
//   page.rs       the content pane: breadcrumb, the page's head, its sections
//   controls.rs   inputs, drop-downs and row menus; one flow open at a time
//   look.rs       the colours and geometry; rows.rs the pieces
//   accounts.rs   Claude accounts, the account a session starts on, failover;
//                 accounts/flow.rs adding one and signing one in again
//   providers.rs  Codex, Grok, Kimi, GLM; providers/flow.rs adds one
//   network.rs    the tailnet device and the network PIN (network/pin.rs)
//   channels.rs   Telegram: token, pairing codes, who may use it
//   schedules.rs  scheduled prompts; schedules/form.rs the form
//   unattended.rs keep awake, lid, the thermal guard
//   power.rs      the battery and its alerts; battery.rs draws the battery
//   reviews.rs    the GitHub App reviews post as, and what they run on
//   xrayexport.rs whether X-ray events leave the machine, and what one holds
//   voicetab.rs   Voice: talking, pointing, the speech key, permissions;
//                 voice.rs the talk and key groups, permissions.rs the Mac's
//   app.rs        App: appearance, the quick panel, the machines, About
//   machines.rs   the fleet: reading it, updating, adding, removing
//   fixture.rs    the reference fleet, for --fixture screenshots
//   widgets.rs    pieces the Add a machine sheet shares; clock.rs dates
// The one-line text field is the app's own (ui/shell/input).

mod accounts;
mod about;
pub mod battery;
mod app;
mod channels;
pub mod clock;
mod controls;
mod keyrec;
mod look;
mod machines;
mod network;
mod server;
mod page;
mod fixture;
mod fleet;
pub mod tree;
mod treeview;
mod permissions;
mod power;
mod providers;
mod reviews;
mod rowactions;
mod rows;
mod schedules;
mod unattended;
mod voice;
mod voicetab;
mod welcome;
pub mod widgets;
mod xrayexport;

use crate::api::Client;
use crate::api::reach::Reach;
use crate::api::settings::{Api, MachineInfo, MachineStats, Req, ThermalConfig, req};
use crate::ui::shell::input::{InputEvent, TextInput};
use gpui::{App, Context, Entity, EventEmitter, FocusHandle, ScrollHandle, Window, prelude::*};
use std::time::{Duration, Instant};

/// A page of Settings: one of a machine's, or one of this app's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Accounts,
    Network,
    Channels,
    Automation,
    /// The battery and who hears about it; only a machine with one has it.
    Power,
    GitHub,
    /// "App" itself: every one of the app's sections on one page.
    App,
    Appearance,
    /// Whether X-ray events leave the machine.
    Xray,
    /// Talking, pointing, and what they need from the system.
    Voice,
    /// The quick panel's shortcut.
    Quick,
    /// The app's version and the fleet's.
    Updates,
}

impl Tab {
    pub const ALL: [Tab; 12] = [
        Tab::Accounts,
        Tab::Network,
        Tab::Channels,
        Tab::Automation,
        Tab::Power,
        Tab::GitHub,
        Tab::Xray,
        Tab::App,
        Tab::Appearance,
        Tab::Voice,
        Tab::Quick,
        Tab::Updates,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Tab::Accounts => "Accounts",
            Tab::Network => "Network",
            Tab::Channels => "Channels",
            Tab::Automation => "Automation",
            Tab::Power => "Power",
            Tab::GitHub => "GitHub",
            Tab::App => "App",
            Tab::Appearance => "Appearance",
            Tab::Xray => "X-ray",
            Tab::Voice => "Voice",
            Tab::Quick => "Quick panel",
            Tab::Updates => "Updates",
        }
    }

    /// About this computer's app rather than a kunai machine.
    pub fn is_app(self) -> bool {
        matches!(self, Tab::App | Tab::Appearance | Tab::Voice | Tab::Quick | Tab::Updates)
    }

    /// For a command line: "network" -> Network, "app" -> App,
    /// "quick" -> Quick panel.
    pub fn parse(s: &str) -> Option<Tab> {
        match s.to_ascii_lowercase().as_str() {
            "app" => Some(Tab::App),
            "quick" => Some(Tab::Quick),
            _ => Tab::ALL.into_iter().find(|t| t.name().eq_ignore_ascii_case(s)),
        }
    }
}

pub enum SettingsEvent {
    /// Back to sessions: the shell puts the sidebar and its screen back.
    Close,
}

/// One machine of the fleet, as Settings sees it.
pub struct Machine {
    pub info: MachineInfo,
    pub api: Api,
    /// Whether it answers, from this run only (api/reach.rs): unknown until
    /// its own stats request or the hub says otherwise, and never online off
    /// a remembered state.
    pub reach: Reach,
    /// What it was when the fleet was last saved. It orders the tree and
    /// words a note; it is never drawn as the machine's state.
    pub last: Reach,
    pub stats: Option<MachineStats>,
    /// Its own stats request has finished since the app started: `reach`
    /// is what it said, not what the hub reported.
    pub answered: bool,
}

/// The text fields, one entity each so each keeps its own cursor and focus.
pub(crate) struct Inputs {
    machine_label: Entity<TextInput>,
    machine_url: Entity<TextInput>,
    account_name: Entity<TextInput>,
    account_code: Entity<TextInput>,
    provider_code: Entity<TextInput>,
    provider_key: Entity<TextInput>,
    channel_token: Entity<TextInput>,
    app_id: Entity<TextInput>,
    app_key: Entity<TextInput>,
    pin: Entity<TextInput>,
    pin_again: Entity<TextInput>,
    sched_prompt: Entity<TextInput>,
    sched_cwd: Entity<TextInput>,
    sched_offset: Entity<TextInput>,
    sched_at: Entity<TextInput>,
    server_url: Entity<TextInput>,
    xray_key: Entity<TextInput>,
    xray_host: Entity<TextInput>,
    tn_owner: Entity<TextInput>,
    tn_allowed: Entity<TextInput>,
}

pub struct SettingsView {
    /// The address the window is pointed at (the machine new sessions start
    /// on). It only chooses which machine Settings opens on.
    view: String,
    /// The server the app runs beside, always: the registry is read here, so
    /// `is_self` (and "This Mac") can only ever mean this computer.
    hub: Api,
    tab: Tab,
    machines: Vec<Machine>,
    machines_loaded: bool,
    /// The machine the tabs are about; None means this one.
    picked: Option<String>,
    /// `picked` still follows the window's machine: nothing has been picked
    /// by hand since Settings opened, so a registry that names it late may
    /// still move the page onto it.
    follow: bool,
    /// Which menu is open, and the one a click outside just closed (a click
    /// on its own opener closes it first and must not reopen it).
    menu: Option<String>,
    menu_closed: Option<(String, Instant)>,
    /// When the panel was last drawn: polling stops once it is not on screen.
    drawn: Instant,
    ticks: u64,
    scroll: ScrollHandle,
    /// The panel's own focus, so Escape still reaches the shell once the
    /// field that had the keyboard is gone (a flow moved on, or closed).
    focus: FocusHandle,
    /// Set while drawing when a field drawn this frame has the keyboard.
    focus_drawn: std::cell::Cell<bool>,
    /// A field to give the keyboard at the next draw, for a flow started
    /// from a menu pick, which has no window to focus it with.
    focus_next: Option<Entity<TextInput>>,
    inputs: Inputs,
    /// Which machines the tree has open or folded by hand.
    folds: tree::Folds,
    /// Drawing the reference fleet rather than reading a server.
    fixture: bool,
    /// The top of the tree was pressed: a move now drags the window.
    dragging: bool,
    mach: machines::State,
    acc: accounts::State,
    prov: providers::State,
    chan: channels::State,
    sched: schedules::State,
    net: network::State,
    unatt: unattended::State,
    pw: power::State,
    gh: reviews::State,
    xray: xrayexport::State,
    app: app::State,
    voice: voice::State,
    perms: permissions::State,
    server: server::State,
}

impl EventEmitter<SettingsEvent> for SettingsView {}

impl SettingsView {
    pub fn new(client: Client, cx: &mut Context<Self>) -> Self {
        let field = |cx: &mut Context<Self>, ph: &str, f: fn(TextInput) -> TextInput| cx.new(|cx| f(TextInput::new(ph.to_string(), cx)));
        let plain = |i: TextInput| i;
        let inputs = Inputs {
            machine_label: field(cx, "Label", plain),
            machine_url: field(cx, "https://host.tailnet.ts.net:8443", TextInput::mono),
            account_name: field(cx, "Name this account", plain),
            account_code: field(cx, "paste code", TextInput::mono),
            provider_code: field(cx, "paste code", TextInput::mono),
            provider_key: field(cx, "Paste your API key", TextInput::secret),
            channel_token: field(cx, "Bot token", TextInput::secret),
            app_id: field(cx, "4426586", TextInput::digits),
            // A pasted private key keeps its line breaks: the server needs them.
            app_key: field(cx, "Paste or choose .pem", |i| i.mono().keep_breaks()),
            pin: field(cx, "6 to 12 digits", TextInput::digits),
            pin_again: field(cx, "Again", TextInput::digits),
            sched_prompt: field(cx, "What should Claude do?", plain),
            sched_cwd: field(cx, "/path/to/project", TextInput::mono),
            sched_offset: field(cx, "1", TextInput::digits),
            sched_at: field(cx, "2026-12-06 09:30", TextInput::mono),
            server_url: field(cx, "https://host.tailnet.ts.net:8443", TextInput::mono),
            xray_key: field(cx, "phc_...", TextInput::secret),
            xray_host: field(cx, "https://us.i.posthog.com", TextInput::mono),
            tn_owner: field(cx, "you@example.com", TextInput::mono),
            tn_allowed: field(cx, "friend@example.com, another@example.com", TextInput::mono),
        };
        Self::on_enter(&inputs.machine_url, cx, |this, cx| this.add_machine(cx));
        Self::on_enter(&inputs.account_name, cx, |this, cx| this.begin_account_link(cx));
        Self::on_enter(&inputs.account_code, cx, |this, cx| this.finish_account_login(cx));
        Self::on_enter(&inputs.provider_code, cx, |this, cx| this.finish_provider_login(cx));
        Self::on_enter(&inputs.provider_key, cx, |this, cx| this.save_keyed_provider(cx));
        Self::on_enter(&inputs.channel_token, cx, |this, cx| this.connect_channel(cx));
        // Enter in the first PIN moves on to typing it again.
        Self::on_enter(&inputs.pin, cx, |this, _| this.focus_next = Some(this.inputs.pin_again.clone()));
        Self::on_enter(&inputs.pin_again, cx, |this, cx| this.save_pin(cx));
        Self::on_enter(&inputs.app_key, cx, |this, cx| this.save_app(cx));
        Self::on_enter(&inputs.server_url, cx, |this, cx| this.connect_server(cx));
        Self::on_enter(&inputs.tn_allowed, cx, |this, cx| this.save_access(cx));
        // Typing re-renders the rows that judge the text (the PIN rule, the
        // buttons that need a value).
        for i in [
            &inputs.machine_label,
            &inputs.machine_url,
            &inputs.account_name,
            &inputs.account_code,
            &inputs.provider_code,
            &inputs.provider_key,
            &inputs.channel_token,
            &inputs.app_id,
            &inputs.app_key,
            &inputs.pin,
            &inputs.pin_again,
            &inputs.sched_prompt,
            &inputs.sched_cwd,
            &inputs.sched_offset,
            &inputs.sched_at,
            &inputs.server_url,
            &inputs.xray_key,
            &inputs.xray_host,
        ] {
            // A field answers Escape itself, so the shell never sees it: the
            // field passes it on here, where it cancels the open flow first
            // and closes the panel only when nothing was open.
            cx.subscribe(i, |this, _, ev: &InputEvent, cx| match ev {
                InputEvent::Changed => cx.notify(),
                InputEvent::Cancel => {
                    if !this.dismiss(cx) {
                        cx.emit(SettingsEvent::Close);
                    }
                }
                _ => {}
            })
            .detach();
        }

        // One slow beat drives every poll (a login finishing on its own, a
        // channel's waiting list, the tailnet device settling), and only while
        // the panel is actually on screen.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                if this.update(cx, |this, cx| this.tick(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        let view = client.base().to_string();
        let hub = Api::new(&fleet::hub(crate::app::server(), &view));
        // The fleet as last seen, so this machine's pages draw before any
        // request is made (fleet.rs).
        let machines = fleet::seed(hub.base());
        let picked = fleet::opened_on(&machines, &view, hub.base());
        SettingsView {
            view,
            hub,
            tab: Tab::Accounts,
            machines,
            machines_loaded: false,
            picked,
            follow: true,
            menu: None,
            menu_closed: None,
            drawn: Instant::now(),
            ticks: 0,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            focus_drawn: Default::default(),
            focus_next: None,
            inputs,
            folds: Default::default(),
            fixture: false,
            dragging: false,
            mach: Default::default(),
            acc: Default::default(),
            prov: Default::default(),
            chan: Default::default(),
            sched: Default::default(),
            net: Default::default(),
            unatt: Default::default(),
            pw: Default::default(),
            gh: Default::default(),
            xray: Default::default(),
            app: Default::default(),
            voice: Default::default(),
            perms: Default::default(),
            server: Default::default(),
        }
    }

    /// Called by the shell whenever the panel opens.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.drawn = Instant::now();
        // Settings opens on the machine the window is pointed at.
        self.follow = true;
        let opened_on = fleet::opened_on(&self.machines, &self.view, self.hub.base());
        if self.picked != opened_on {
            let before = self.sel_id();
            self.close_flows(cx);
            self.picked = opened_on;
            self.clear_machine_state();
            self.folds.switch_current(&before, &self.sel_id());
        }
        if self.fixture {
            cx.notify();
            return;
        }
        self.load_machines(true, cx);
        cx.notify();
    }

    /// Opens one tab directly (the example's --tab, and links from elsewhere).
    pub fn show(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.go(tab, cx);
    }

    /// One page on one machine, by its registry id (the example's --machine).
    pub fn show_on(&mut self, id: &str, tab: Tab, cx: &mut Context<Self>) {
        self.open_page(Some(id.to_string()), tab, cx);
    }

    /// Accounts for one machine, by its registry id: where "Add a machine"
    /// sends somebody to sign an account in on the machine it just added.
    /// The list is re-read, since that machine may be new to it.
    pub fn open_accounts_for(&mut self, id: &str, cx: &mut Context<Self>) {
        self.close_flows(cx);
        let before = self.sel_id();
        self.picked = Some(id.to_string());
        self.follow = false;
        self.folds.switch_current(&before, id);
        self.clear_machine_state();
        self.tab = Tab::Accounts;
        self.menu = None;
        self.to_top();
        self.load_machines(true, cx);
        cx.notify();
    }

    /// Escape, while the panel is open: an open menu closes first, then an
    /// open flow is cancelled. False when there was nothing to close, and
    /// the panel itself should go.
    /// Whether the panel or one of its fields has the keyboard.
    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    pub fn dismiss(&mut self, cx: &mut Context<Self>) -> bool {
        if self.menu.take().is_some() {
            cx.notify();
            return true;
        }
        if self.any_flow_open() {
            self.close_flows(cx);
            cx.notify();
            return true;
        }
        false
    }

    fn on_enter(input: &Entity<TextInput>, cx: &mut Context<Self>, f: impl Fn(&mut Self, &mut Context<Self>) + 'static) {
        cx.subscribe(input, move |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Submit) {
                f(this, cx);
                cx.notify();
            }
        })
        .detach();
    }

    // ---- plumbing ---------------------------------------------------------

    /// Runs `work` off the UI thread and hands its result to `done`.
    fn spawn<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, anyhow::Result<T>, &mut Context<Self>) + 'static,
    ) {
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { work() }).await;
            let _ = this.update(cx, |this, cx| {
                done(this, res, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Sends one request to the selected machine, and gives the answer to
    /// `done` only if that machine is still the one on screen.
    fn call<T: for<'de> serde::Deserialize<'de> + Send + 'static>(
        &mut self,
        r: Req,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, anyhow::Result<T>, &mut Context<Self>) + 'static,
    ) {
        if self.fixture {
            return;
        }
        let Some(m) = self.sel() else { return };
        let (api, id) = (m.api.clone(), m.info.id.clone());
        self.spawn(cx, move || api.fetch::<T>(&r), move |this, res, cx| {
            if this.sel_id() == id {
                done(this, res, cx)
            }
        });
    }

    fn text(&self, input: &Entity<TextInput>, cx: &App) -> String {
        input.read(cx).text().to_string()
    }

    fn set_text(input: &Entity<TextInput>, text: &str, cx: &mut Context<Self>) {
        input.update(cx, |i, cx| i.set_text(text, cx));
    }

    fn focus(input: &Entity<TextInput>, window: &mut Window, cx: &mut Context<Self>) {
        input.update(cx, |i, cx| i.focus(window, cx));
    }


    pub(crate) fn sel(&self) -> Option<&Machine> {
        let by_pick = self.picked.as_ref().and_then(|id| self.machines.iter().find(|m| &m.info.id == id));
        by_pick.or_else(|| self.machines.iter().find(|m| m.info.is_self)).or_else(|| self.machines.first())
    }

    fn sel_id(&self) -> String {
        self.sel().map(|m| m.info.id.clone()).unwrap_or_default()
    }

    fn sel_stats(&self) -> Option<&MachineStats> {
        self.sel().and_then(|m| m.stats.as_ref())
    }

    // ---- tabs and machines ------------------------------------------------

    fn go(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.close_flows(cx);
            self.tab = tab;
            self.to_top();
        }
        self.load_tab(cx);
        cx.notify();
    }

    /// The machine the tabs change: its settings, read afresh.
    fn pick_machine(&mut self, id: String, cx: &mut Context<Self>) {
        self.follow = false;
        if self.sel_id() != id {
            self.close_flows(cx);
            self.folds.switch_current(&self.sel_id(), &id);
            self.picked = Some(id);
            self.clear_machine_state();
            self.to_top();
            self.load_tab(cx);
        }
        self.menu = None;
        cx.notify();
    }

    fn to_top(&mut self) {
        self.scroll.set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
    }

    /// What one machine's tabs loaded must not show under another's name.
    fn clear_machine_state(&mut self) {
        self.acc = Default::default();
        self.prov = Default::default();
        self.chan = Default::default();
        self.sched = Default::default();
        self.net = Default::default();
        self.unatt = Default::default();
        self.pw.mine = None;
        self.gh = Default::default();
        if self.fixture {
            self.seed_fixture_state();
        }
        self.xray = Default::default();
    }

    /// Reads what the open tab shows.
    fn load_tab(&mut self, cx: &mut Context<Self>) {
        match self.tab {
            Tab::Accounts => {
                self.load_accounts(cx);
                self.load_providers(cx);
            }
            Tab::Network => self.load_network(cx),
            Tab::Channels => self.load_channels(cx),
            Tab::Automation => self.load_schedules(cx),
            Tab::Power => self.load_power(cx),
            Tab::GitHub => self.load_reviews(cx),
            Tab::Voice | Tab::App => self.read_permissions(cx),
            Tab::Appearance | Tab::Quick | Tab::Updates => {}
            Tab::Xray => self.load_xray_export(cx),
        }
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.ticks += 1;
        if self.drawn.elapsed() > Duration::from_secs(4) {
            return;
        }
        self.poll_account_login(cx);
        self.poll_provider_login(cx);
        if self.tab == Tab::Network {
            self.poll_network(cx);
        }
        if self.tab == Tab::Xray {
            self.poll_xray_export(cx);
        }
        // The battery moves and the hub's record of the fleet with it; the
        // hub is also what the tree's offline glyphs are read from.
        if self.ticks.is_multiple_of(5) {
            if self.tab == Tab::Power {
                self.load_power(cx);
            } else {
                self.load_hub_power(cx);
            }
        }
        // A permission granted in System Settings turns its row On by itself.
        if matches!(self.tab, Tab::Voice | Tab::App) {
            self.read_permissions(cx);
        }
        // Anyone waiting to be let in should appear without a refresh: a code
        // read out over the phone. Read on every tab, since the Channels tab
        // marks itself when somebody is waiting.
        if self.ticks.is_multiple_of(5) {
            self.load_channels(cx);
        }
    }

    /// Loads the machine list from the hub and every machine's stats, then the
    /// open tab. `tab` false reloads only the list (after a change to a
    /// machine's own state, which the tab has already applied).
    fn load_machines(&mut self, tab: bool, cx: &mut Context<Self>) {
        if self.fixture {
            return;
        }
        let hub = self.hub.clone();
        let started = Instant::now();
        // The open tab reads this machine straight away: it is already in the
        // list (seeded, or from the last read), and waiting on the registry
        // to ask it the same question again would only add a round trip.
        if tab {
            self.load_tab(cx);
            self.load_channels(cx);
            self.load_hub_power(cx);
        }
        self.spawn(
            cx,
            move || hub.fetch::<Vec<MachineInfo>>(&req::machines()),
            move |this, res, cx| {
                trace("registry", started);
                // A blipped answer keeps the list we have rather than empty it.
                let list = match res {
                    Ok(infos) => fleet::with_registry(&this.machines, infos, this.hub.base()),
                    Err(_) => {
                        this.machines_loaded = true;
                        return;
                    }
                };
                let (before, before_self) = (this.sel_id(), this.sel().is_some_and(|m| m.info.is_self));
                this.machines = list;
                this.machines_loaded = true;
                // Until something is picked by hand, the page stays on the
                // window's machine, which a first run's list may only now name.
                if this.follow {
                    this.picked = fleet::opened_on(&this.machines, &this.view, this.hub.base());
                }
                // This machine getting its real name is not a different machine.
                let renamed_self = before_self && this.picked.is_none();
                if this.sel_id() != before && !before.is_empty() && !renamed_self {
                    this.folds.switch_current(&before, &this.sel_id());
                    this.clear_machine_state();
                    if tab {
                        this.load_tab(cx);
                    }
                }
                fleet::save(this.hub.base(), &this.machines);
                this.read_each_machine(started, cx);
            },
        );
    }

    /// Asks every machine for its stats at once and takes each answer as it
    /// lands: a machine that is offline turns offline when its own request
    /// gives up, and holds no other machine (least of all this one) back.
    fn read_each_machine(&mut self, started: Instant, cx: &mut Context<Self>) {
        let each: Vec<(Api, String)> = self.machines.iter().map(|m| (m.api.clone(), m.info.id.clone())).collect();
        for (api, id) in each {
            self.spawn(cx, move || api.probe_stats(), move |this, res, cx| {
                trace(&format!("stats {id} {}", if res.is_ok() { "ok" } else { "failed" }), started);
                let Some(m) = this.machines.iter_mut().find(|m| m.info.id == id) else { return };
                fleet::with_stats(m, res.map_err(|_| ()));
                fleet::save(this.hub.base(), &this.machines);
                this.after_machines(cx);
            });
        }
    }

    /// Re-reads one machine's stats after something changed it.
    fn reload_stats(&mut self, cx: &mut Context<Self>) {
        if self.fixture {
            return;
        }
        let Some(m) = self.sel() else { return };
        let (api, id) = (m.api.clone(), m.info.id.clone());
        self.spawn(cx, move || api.fetch::<MachineStats>(&req::stats()), move |this, res, _| {
            if let Some(m) = this.machines.iter_mut().find(|m| m.info.id == id) {
                match res {
                    Ok(s) => fleet::with_stats(m, Ok(s)),
                    Err(_) => fleet::with_stats(m, Err(())),
                }
            }
        });
    }

    /// The machine's thermal policy, for the rows that change part of it.
    fn thermal(&self) -> Option<ThermalConfig> {
        self.sel_stats().map(ThermalConfig::of)
    }
}

/// With KUNAI_DESKTOP_PERF set, when each step of reading the fleet landed,
/// counted from the moment Settings asked.
fn trace(what: &str, started: Instant) {
    if crate::perf::enabled() {
        eprintln!("kunai-perf: settings fleet: {what} after {:?}", started.elapsed());
    }
}

/// A button's request failed: say so as a toast, the server's sentence as the
/// detail. (An error beside the FIELD that caused it stays beside the field.)
pub(crate) fn fail(cx: &mut App, title: impl Into<String>, e: anyhow::Error) {
    crate::ui::shell::toast::error(cx, title, Some(e.to_string()));
}
