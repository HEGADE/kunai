// Settings: a panel docked on the right edge of the main window (the shell
// slides it in and out, ui/shell/dock.rs). It holds the desktop app's own
// settings and every kunai machine's (accounts, providers, channels,
// schedules, network, unattended work, the GitHub App).
//
// Contract with the shell (do not change the signatures without changing the
// shell): `SettingsView::new(client, cx)` builds it, the shell calls `refresh`
// each time the panel opens, `open_accounts_for` lands on one machine's
// accounts, `dismiss` answers Escape (a menu, then a flow, before the panel
// itself), and the view emits `SettingsEvent::Close` when its X is pressed.
//
// Six tabs across the top; under them, for every tab but App, the machine
// card says which machine the switches change, and Switch picks another.
//
// Files:
//   mod.rs        state, plumbing, which tab is up and what it loads
//   panel.rs      the frame: header, tabs, the machine card, the body
//   look.rs       the panel's colours and geometry; rows.rs its pieces
//   accounts.rs   Claude accounts, the account a session starts on, failover;
//                 accounts/flow.rs adding one and signing one in again
//   providers.rs  Codex, Grok, Kimi, GLM; providers/flow.rs adds one
//   network.rs    the tailnet device and the network PIN (network/pin.rs)
//   channels.rs   Telegram: token, pairing codes, who may use it
//   schedules.rs  scheduled prompts; schedules/form.rs the form
//   unattended.rs keep awake, lid, the thermal guard
//   reviews.rs    the GitHub App reviews post as, and what they run on
//   app.rs        This app: the quick panel's shortcut, the machines, About
//   machines.rs   the fleet: reading it, updating, adding, removing
//   widgets.rs    pieces the Add a machine sheet shares; clock.rs dates
// The one-line text field is the app's own (ui/shell/input).

mod accounts;
mod app;
mod channels;
pub mod clock;
mod look;
mod machines;
mod network;
mod panel;
mod providers;
mod reviews;
mod rows;
mod schedules;
mod unattended;
pub mod widgets;

use crate::api::Client;
use crate::api::settings::{Api, MachineInfo, MachineStats, Req, ThermalConfig, req};
use crate::ui::shell::input::{InputEvent, TextInput};
use gpui::{AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, ScrollHandle, SharedString, Window, prelude::*};
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Accounts,
    Network,
    Channels,
    Automation,
    GitHub,
    /// The desktop app itself on this computer, and the fleet.
    App,
}

impl Tab {
    pub const ALL: [Tab; 6] = [Tab::Accounts, Tab::Network, Tab::Channels, Tab::Automation, Tab::GitHub, Tab::App];

    pub fn name(self) -> &'static str {
        match self {
            Tab::Accounts => "Accounts",
            Tab::Network => "Network",
            Tab::Channels => "Channels",
            Tab::Automation => "Automation",
            Tab::GitHub => "GitHub",
            Tab::App => "App",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Tab::Accounts => "user-circle",
            Tab::Network => "globe-simple",
            Tab::Channels => "chat-circle-text",
            Tab::Automation => "clock-counter-clockwise",
            Tab::GitHub => "git-branch",
            Tab::App => "gear-six",
        }
    }

    /// For a command line: "network" -> Network.
    pub fn parse(s: &str) -> Option<Tab> {
        Tab::ALL.into_iter().find(|t| t.name().eq_ignore_ascii_case(s))
    }
}

pub enum SettingsEvent {
    /// The panel's own X: the shell slides it away.
    Close,
}

/// One machine of the fleet, as Settings sees it.
pub struct Machine {
    pub info: MachineInfo,
    pub api: Api,
    pub online: bool,
    pub stats: Option<MachineStats>,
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
}

pub struct SettingsView {
    client: Client,
    hub: Api,
    tab: Tab,
    machines: Vec<Machine>,
    machines_loaded: bool,
    /// The machine the tabs are about; None means this one.
    picked: Option<String>,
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
    inputs: Inputs,
    mach: machines::State,
    acc: accounts::State,
    prov: providers::State,
    chan: channels::State,
    sched: schedules::State,
    net: network::State,
    unatt: unattended::State,
    gh: reviews::State,
    app: app::State,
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
        };
        Self::on_enter(&inputs.machine_url, cx, |this, cx| this.add_machine(cx));
        Self::on_enter(&inputs.account_name, cx, |this, cx| this.begin_account_link(cx));
        Self::on_enter(&inputs.account_code, cx, |this, cx| this.finish_account_login(cx));
        Self::on_enter(&inputs.provider_code, cx, |this, cx| this.finish_provider_login(cx));
        Self::on_enter(&inputs.provider_key, cx, |this, cx| this.save_keyed_provider(cx));
        Self::on_enter(&inputs.channel_token, cx, |this, cx| this.connect_channel(cx));
        Self::on_enter(&inputs.pin_again, cx, |this, cx| this.save_pin(cx));
        Self::on_enter(&inputs.app_key, cx, |this, cx| this.save_app(cx));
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
        ] {
            cx.subscribe(i, |_, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Changed) {
                    cx.notify();
                }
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

        let hub = Api::new(client.base());
        SettingsView {
            client,
            hub,
            tab: Tab::Accounts,
            machines: Vec::new(),
            machines_loaded: false,
            picked: None,
            menu: None,
            menu_closed: None,
            drawn: Instant::now(),
            ticks: 0,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            focus_drawn: Default::default(),
            inputs,
            mach: Default::default(),
            acc: Default::default(),
            prov: Default::default(),
            chan: Default::default(),
            sched: Default::default(),
            net: Default::default(),
            unatt: Default::default(),
            gh: Default::default(),
            app: Default::default(),
        }
    }

    /// Called by the shell whenever the panel opens.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.drawn = Instant::now();
        self.load_machines(true, cx);
        cx.notify();
    }

    /// Opens one tab directly (the example's --tab, and links from elsewhere).
    pub fn show(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.go(tab, cx);
    }

    /// Accounts for one machine, by its registry id: where "Add a machine"
    /// sends somebody to sign an account in on the machine it just added.
    /// The list is re-read, since that machine may be new to it.
    pub fn open_accounts_for(&mut self, id: &str, cx: &mut Context<Self>) {
        self.close_flows(cx);
        self.picked = Some(id.to_string());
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

    // ---- flows ------------------------------------------------------------

    fn any_flow_open(&self) -> bool {
        self.acc.step != accounts::Step::Idle
            || self.prov.step != providers::Step::Idle
            || self.chan.connecting.is_some()
            || self.net.editing
            || self.sched.form.is_some()
            || self.gh.show_key
            || self.mach.adding_open
    }

    /// One flow open at a time: everything half done is put away (a sign-in
    /// half done is cancelled on the server, as the web's reset does) before
    /// another starts.
    fn close_flows(&mut self, cx: &mut Context<Self>) {
        self.reset_account_flow(cx);
        self.reset_provider_flow(cx);
        self.chan.connecting = None;
        Self::set_text(&self.inputs.channel_token, "", cx);
        self.cancel_pin(cx);
        self.sched.form = None;
        self.gh.show_key = false;
        self.gh.error = None;
        self.mach.adding_open = false;
        self.menu = None;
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

    /// An input in its box, its focus ring drawn when it has the keyboard.
    fn field(&self, input: &Entity<TextInput>, window: &Window, cx: &App) -> gpui::Div {
        let i = input.read(cx);
        let focused = i.focus_handle(cx).is_focused(window);
        if focused {
            self.focus_drawn.set(true);
        }
        rows::input_box(input.clone(), focused, i.is_mono())
    }

    /// Whether one of the panel's fields has the keyboard.
    fn field_focused(&self, window: &Window, cx: &App) -> bool {
        let i = &self.inputs;
        [
            &i.machine_label,
            &i.machine_url,
            &i.account_name,
            &i.account_code,
            &i.provider_code,
            &i.provider_key,
            &i.channel_token,
            &i.app_id,
            &i.app_key,
            &i.pin,
            &i.pin_again,
            &i.sched_prompt,
            &i.sched_cwd,
            &i.sched_offset,
            &i.sched_at,
        ]
        .into_iter()
        .any(|e| e.read(cx).focus_handle(cx).is_focused(window))
    }

    /// An input that sits in a row's column the way a drop-down does: its box
    /// starts left of the column's text edge so its text lands on that edge.
    fn col_field(&self, input: &Entity<TextInput>, window: &Window, cx: &App) -> gpui::Div {
        use gpui::{Styled, px};
        self.field(input, window, cx).ml(px(-look::COL_TEXT)).w(px(look::COL_W)).pl(px(look::COL_TEXT)).h(px(look::CONTROL_H))
    }

    /// A callback for a widget that picks a value, routed back into the view.
    fn pick(&self, cx: &mut Context<Self>, f: impl Fn(&mut Self, String, &mut Context<Self>) + 'static) -> impl Fn(String, &mut Window, &mut App) + Clone + 'static {
        let f = Rc::new(f);
        let weak = cx.weak_entity();
        move |v, _w, cx| {
            let f = f.clone();
            let _ = weak.update(cx, |this, cx| {
                this.menu = None;
                f(this, v, cx);
                cx.notify();
            });
        }
    }

    fn toggle_menu(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.menu.as_deref() == Some(key) {
            self.menu = None;
        } else if self.menu_closed.as_ref().is_some_and(|(k, at)| k == key && at.elapsed() < Duration::from_millis(250)) {
            // The click that closed it from outside was on this opener.
        } else {
            self.menu = Some(key.to_string());
        }
        cx.notify();
    }

    fn close_menu(&self, cx: &mut Context<Self>) -> impl Fn(&mut Window, &mut App) + 'static {
        let weak = cx.weak_entity();
        move |_w, cx| {
            let _ = weak.update(cx, |this, cx| {
                if let Some(k) = this.menu.take() {
                    this.menu_closed = Some((k, Instant::now()));
                }
                cx.notify();
            });
        }
    }

    /// A drop-down in a row's column, bound to a menu key.
    fn dropdown(
        &self,
        key: &str,
        value: impl Into<SharedString>,
        entries: Vec<rows::Item>,
        current: &str,
        enabled: bool,
        cx: &mut Context<Self>,
        on_pick: impl Fn(&mut Self, String, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let open = self.menu.as_deref() == Some(key);
        let k = key.to_string();
        let mut d = rows::dropdown(SharedString::from(format!("pick-{key}")), value, open, enabled, cx.listener(move |this, _, _, cx| this.toggle_menu(&k, cx)));
        if open {
            let pick = self.pick(cx, on_pick);
            let close = self.close_menu(cx);
            d = d.child(rows::menu(key, entries, current, look::CONTROL_H + 4., false, pick, close));
        }
        d.into_any_element()
    }

    /// A menu hanging from a row (its other actions), drawn when open.
    fn row_menu(&self, key: &str, entries: Vec<rows::Item>, cx: &mut Context<Self>, on_pick: impl Fn(&mut Self, String, &mut Context<Self>) + 'static) -> Option<AnyElement> {
        if self.menu.as_deref() != Some(key) {
            return None;
        }
        let pick = self.pick(cx, on_pick);
        let close = self.close_menu(cx);
        Some(rows::menu(key, entries, "", look::ROW_H - 4., true, pick, close).into_any_element())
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
        if self.sel_id() != id {
            self.close_flows(cx);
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
        self.gh = Default::default();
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
            Tab::GitHub => self.load_reviews(cx),
            Tab::App => {}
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
        let hub = self.hub.clone();
        let base = self.client.base().to_string();
        let known: Vec<(MachineInfo, Api)> = self.machines.iter().map(|m| (m.info.clone(), m.api.clone())).collect();
        self.spawn(
            cx,
            move || Ok(machines::fetch_fleet(&hub, &base, known)),
            move |this, res: anyhow::Result<Vec<Machine>>, cx| {
                if let Ok(list) = res {
                    let before = this.sel_id();
                    this.machines = list;
                    this.machines_loaded = true;
                    if this.sel_id() != before && !before.is_empty() {
                        this.clear_machine_state();
                    }
                    this.after_machines(cx);
                    if tab {
                        this.load_tab(cx);
                        this.load_channels(cx);
                    }
                }
            },
        );
    }

    /// Re-reads one machine's stats after something changed it.
    fn reload_stats(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.sel() else { return };
        let (api, id) = (m.api.clone(), m.info.id.clone());
        self.spawn(cx, move || api.fetch::<MachineStats>(&req::stats()), move |this, res, _| {
            if let Some(m) = this.machines.iter_mut().find(|m| m.info.id == id) {
                match res {
                    Ok(s) => {
                        m.stats = Some(s);
                        m.online = true;
                    }
                    Err(_) => m.online = false,
                }
            }
        });
    }

    /// The machine's thermal policy, for the rows that change part of it.
    fn thermal(&self) -> Option<ThermalConfig> {
        self.sel_stats().map(ThermalConfig::of)
    }
}

/// A button's request failed: say so as a toast, the server's sentence as the
/// detail. (An error beside the FIELD that caused it stays beside the field.)
pub(crate) fn fail(cx: &mut App, title: impl Into<String>, e: anyhow::Error) {
    crate::ui::shell::toast::error(cx, title, Some(e.to_string()));
}
