// The Settings screen: the desktop app's own settings, and every kunai
// machine's (accounts, providers, channels, schedules, network, unattended
// work, the GitHub App). The shell renders it as a screen and never looks
// inside.
//
// Contract with the shell (do not change the signatures without changing the
// shell): `SettingsView::new(client, cx)` builds it, the shell calls `refresh`
// each time the screen is opened, `open_accounts_for` lands on one machine's
// accounts, and the view emits nothing.
//
// The page is chosen at the TOP: "This app" first, then one tab per machine,
// then a quiet "Manage machines" that opens the fleet. A machine's settings
// are one scrolling page read like a document, each section a heading, a
// sentence saying what it is, and its rows; a contents list floats beside it
// on a wide window. Which machine a switch changes is never in doubt, because
// its name is the tab you are on.
//
// Files:
//   mod.rs        state, plumbing, which page is up and what it loads
//   page.rs       the frame: title, tabs, the document column, contents
//   machines.rs   the fleet page: the list, finding and adding, updating
//   app.rs        This app: the quick panel's shortcut
//   accounts.rs   Claude accounts and signing one in from here; failover
//   providers.rs  Codex, Grok, Kimi, GLM: the list; providers/flow.rs adds one
//   channels.rs   Telegram: token, pairing codes, who may use it
//   schedules.rs  scheduled prompts: the list; schedules/form.rs the form
//   network.rs    the tailnet device and the network PIN
//   unattended.rs keep awake, lid, the thermal guard
//   reviews.rs    the GitHub App reviews post as, and what they run on
//   widgets.rs    the shared pieces, clock.rs dates
// The one-line text field is the app's own (ui/shell/input).

mod accounts;
mod app;
mod channels;
pub mod clock;
mod machines;
mod network;
mod page;
mod providers;
mod reviews;
mod schedules;
mod unattended;
pub mod widgets;

use crate::api::Client;
use crate::api::settings::{Api, MachineInfo, MachineStats, Req, ThermalConfig, req};
use crate::ui::shell::input::{InputEvent, TextInput};
use gpui::{AnyElement, App, Context, Entity, ScrollHandle, SharedString, Window, prelude::*};
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Machines,
    Accounts,
    Providers,
    Channels,
    Schedules,
    Network,
    Unattended,
    Reviews,
    /// The desktop app itself on this computer (app.rs).
    App,
}

impl Section {
    /// A machine's page, top to bottom.
    const MACHINE: [Section; 7] =
        [Section::Accounts, Section::Providers, Section::Channels, Section::Schedules, Section::Network, Section::Unattended, Section::Reviews];

    fn title(self) -> &'static str {
        match self {
            Section::Machines => "Machines",
            Section::Accounts => "Accounts",
            Section::Providers => "Providers",
            Section::Channels => "Channels",
            Section::Schedules => "Schedules",
            Section::Network => "Network",
            Section::Unattended => "Unattended",
            Section::Reviews => "GitHub",
            Section::App => "This app",
        }
    }

    /// What the section is, said once: a settings page that lists only nouns
    /// makes you open every one to find the switch you came for.
    fn blurb(self) -> &'static str {
        match self {
            Section::Machines => "Every machine running kunai on your tailnet, and what each one is running.",
            Section::Accounts => "The Claude subscriptions this machine can run sessions on.",
            Section::Providers => "Non-Claude models this machine can run the same agent on.",
            Section::Channels => "Ways to reach this machine other than the app.",
            Section::Schedules => "Prompts this machine runs on its own, at a set time or when a usage limit resets.",
            Section::Network => "Who on your network can reach this machine, and how they prove it.",
            Section::Unattended => "What this machine may do while nobody is watching it.",
            Section::Reviews => "The GitHub App this machine posts pull request reviews as.",
            Section::App => "The desktop app on this computer: how you reach it from anywhere.",
        }
    }
}

/// Which page the tabs have up.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    /// The desktop app's own settings.
    App,
    /// The picked machine's settings, all sections on one page.
    Machine,
    /// Manage machines: the fleet.
    Fleet,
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
    sched_prompt: Entity<TextInput>,
    sched_cwd: Entity<TextInput>,
    sched_offset: Entity<TextInput>,
    sched_at: Entity<TextInput>,
    soft_c: Entity<TextInput>,
    max_hours: Entity<TextInput>,
    hard_c: Entity<TextInput>,
}

pub struct SettingsView {
    client: Client,
    hub: Api,
    page: Page,
    machines: Vec<Machine>,
    machines_loaded: bool,
    /// The machine the machine page is about; None means this one.
    picked: Option<String>,
    /// Which picker menu is open, and the one a click outside just closed (a
    /// click on its own picker closes it first and must not reopen it).
    menu: Option<String>,
    menu_closed: Option<(String, Instant)>,
    /// When the screen was last drawn: polling stops once it is not on screen.
    drawn: Instant,
    ticks: u64,
    /// The page's scroll, which also says which section is in view.
    scroll: ScrollHandle,
    /// The section last picked in the contents list: near the bottom of the
    /// page a short section can never reach the top, and the list must still
    /// say the one you asked for.
    toc_pick: Option<Section>,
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

impl SettingsView {
    pub fn new(client: Client, cx: &mut Context<Self>) -> Self {
        let field = |cx: &mut Context<Self>, ph: &str, f: fn(TextInput) -> TextInput| cx.new(|cx| f(TextInput::new(ph.to_string(), cx).framed()));
        let plain = |i: TextInput| i;
        let inputs = Inputs {
            machine_label: field(cx, "Studio Mac", plain),
            machine_url: field(cx, "https://host.tailnet.ts.net:8443", TextInput::mono),
            account_name: field(cx, "Work", plain),
            account_code: field(cx, "paste it here", TextInput::mono),
            provider_code: field(cx, "paste it here", TextInput::mono),
            provider_key: field(cx, "Paste your API key", TextInput::secret),
            channel_token: field(cx, "Bot token", TextInput::secret),
            app_id: field(cx, "4426586", TextInput::digits),
            // A pasted private key keeps its line breaks: the server needs them.
            app_key: field(cx, "-----BEGIN RSA PRIVATE KEY-----", |i| i.mono().keep_breaks()),
            pin: field(cx, "000000", TextInput::digits),
            sched_prompt: field(cx, "What should Claude do?", plain),
            sched_cwd: field(cx, "/path/to/project", TextInput::mono),
            sched_offset: field(cx, "1", TextInput::digits),
            sched_at: field(cx, "2026-12-06 09:30", TextInput::mono),
            soft_c: field(cx, "90", TextInput::digits),
            max_hours: field(cx, "0", TextInput::digits),
            hard_c: field(cx, "100", TextInput::digits),
        };
        Self::on_enter(&inputs.machine_url, cx, |this, cx| this.add_machine(cx));
        Self::on_enter(&inputs.account_name, cx, |this, cx| this.begin_account_link(cx));
        Self::on_enter(&inputs.account_code, cx, |this, cx| this.finish_account_login(cx));
        Self::on_enter(&inputs.provider_code, cx, |this, cx| this.finish_provider_login(cx));
        Self::on_enter(&inputs.provider_key, cx, |this, cx| this.save_keyed_provider(cx));
        Self::on_enter(&inputs.channel_token, cx, |this, cx| this.connect_channel(cx));
        Self::on_enter(&inputs.pin, cx, |this, cx| this.save_pin(cx));
        Self::on_enter(&inputs.soft_c, cx, |this, cx| this.commit_limits(cx));
        Self::on_enter(&inputs.max_hours, cx, |this, cx| this.commit_limits(cx));
        Self::on_enter(&inputs.hard_c, cx, |this, cx| this.commit_limits(cx));
        // Typing re-renders the parts of the page that judge the text (the
        // PIN rule line, the Save buttons that need a value).
        for i in [
            &inputs.machine_url,
            &inputs.account_name,
            &inputs.account_code,
            &inputs.provider_code,
            &inputs.provider_key,
            &inputs.channel_token,
            &inputs.app_id,
            &inputs.app_key,
            &inputs.pin,
            &inputs.sched_prompt,
            &inputs.sched_cwd,
            &inputs.sched_offset,
            &inputs.sched_at,
            &inputs.soft_c,
            &inputs.max_hours,
            &inputs.hard_c,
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
        // the screen is actually on screen.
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
            page: Page::Machine,
            machines: Vec::new(),
            machines_loaded: false,
            picked: None,
            menu: None,
            menu_closed: None,
            drawn: Instant::now(),
            ticks: 0,
            scroll: ScrollHandle::new(),
            toc_pick: None,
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

    /// Called by the shell whenever the screen is shown.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.drawn = Instant::now();
        self.load_machines(true, cx);
        cx.notify();
    }

    /// Opens a section directly (the example's --section, and a future link
    /// from elsewhere in the app): its page, scrolled to it.
    pub fn show(&mut self, section: Section, cx: &mut Context<Self>) {
        match section {
            Section::App => self.go(Page::App, cx),
            Section::Machines => self.go(Page::Fleet, cx),
            s => {
                self.go(Page::Machine, cx);
                self.scroll_to(s, cx);
            }
        }
    }

    /// Accounts for one machine, by its registry id: where "Add a machine"
    /// sends somebody to sign an account in on the machine it just added.
    /// The list is re-read, since that machine may be new to it.
    pub fn open_accounts_for(&mut self, id: &str, cx: &mut Context<Self>) {
        self.leave_page(cx);
        self.picked = Some(id.to_string());
        self.clear_machine_state();
        self.page = Page::Machine;
        self.menu = None;
        self.scroll_to(Section::Accounts, cx);
        self.load_machines(true, cx);
        cx.notify();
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
            // The click that closed it from outside was on this picker.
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

    /// A picker (closed or open) bound to a menu key.
    fn menu_field(
        &self,
        key: &str,
        value: impl Into<SharedString>,
        items: Vec<(String, String)>,
        current: &str,
        cx: &mut Context<Self>,
        on_pick: impl Fn(&mut Self, String, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let open = self.menu.as_deref() == Some(key);
        let k = key.to_string();
        let mut p = widgets::picker(SharedString::from(format!("pick-{key}")), value, open, cx.listener(move |this, _, _, cx| this.toggle_menu(&k, cx)));
        if open {
            let pick = self.pick(cx, on_pick);
            let close = self.close_menu(cx);
            p = p.child(widgets::menu_list(key, items, current, pick, close));
        }
        p.into_any_element()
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

    // ---- pages ------------------------------------------------------------

    fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page != page {
            self.leave_page(cx);
            self.page = page;
            self.menu = None;
            self.to_top();
        }
        self.load_page(cx);
        cx.notify();
    }

    /// A machine's tab: its page, read afresh.
    fn pick_machine(&mut self, id: String, cx: &mut Context<Self>) {
        if self.sel_id() != id || self.page != Page::Machine {
            self.leave_page(cx);
            self.picked = Some(id);
            self.clear_machine_state();
            self.page = Page::Machine;
            self.menu = None;
            self.to_top();
            self.load_page(cx);
        }
        cx.notify();
    }

    fn to_top(&mut self) {
        self.scroll.set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
        self.toc_pick = None;
    }

    /// Brings one section of the machine page to the top. Applied at the next
    /// layout, so it works for a page that is only now being drawn.
    fn scroll_to(&mut self, s: Section, cx: &mut Context<Self>) {
        if let Some(ix) = Section::MACHINE.iter().position(|m| *m == s) {
            self.scroll.scroll_to_top_of_item(ix);
            self.toc_pick = Some(s);
            cx.notify();
        }
    }

    /// Anything a page had in flight that must not outlive it (a sign-in
    /// half done is cancelled on the server, as the web's reset does).
    fn leave_page(&mut self, cx: &mut Context<Self>) {
        self.reset_account_flow(cx);
        self.reset_provider_flow(cx);
    }

    /// What one machine's sections loaded must not show under another's name.
    fn clear_machine_state(&mut self) {
        self.acc = Default::default();
        self.prov = Default::default();
        self.chan = Default::default();
        self.sched = Default::default();
        self.net = Default::default();
        self.unatt = Default::default();
        self.gh = Default::default();
    }

    /// A machine page reads every section at once: it is one page.
    fn load_page(&mut self, cx: &mut Context<Self>) {
        if self.page != Page::Machine {
            return;
        }
        self.load_accounts(cx);
        self.load_providers(cx);
        self.load_channels(cx);
        self.load_schedules(cx);
        self.load_network(cx);
        self.sync_limits(cx);
        self.load_reviews(cx);
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.ticks += 1;
        if self.drawn.elapsed() > Duration::from_secs(4) || self.page != Page::Machine {
            return;
        }
        self.poll_account_login(cx);
        self.poll_provider_login(cx);
        self.poll_network(cx);
        // Anyone waiting to be let in should appear without a refresh: a code
        // read out over the phone.
        if self.ticks.is_multiple_of(5) {
            self.load_channels(cx);
        }
    }

    /// Loads the machine list from the hub and every machine's stats, then the
    /// open page. `page` false reloads only the list (after a change to a
    /// machine's own state, which the page has already applied).
    fn load_machines(&mut self, page: bool, cx: &mut Context<Self>) {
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
                    if page {
                        this.load_page(cx);
                    }
                }
            },
        );
    }

    /// Re-reads one machine's stats after something changed it. The thermal
    /// limits are put back into their fields only when the saved ones moved,
    /// so a number half typed survives an unrelated change.
    fn reload_stats(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.sel() else { return };
        let (api, id) = (m.api.clone(), m.info.id.clone());
        let before = m.stats.as_ref().map(ThermalConfig::of);
        self.spawn(cx, move || api.fetch::<MachineStats>(&req::stats()), move |this, res, cx| {
            let mut moved = false;
            if let Some(m) = this.machines.iter_mut().find(|m| m.info.id == id) {
                match res {
                    Ok(s) => {
                        moved = before.as_ref() != Some(&ThermalConfig::of(&s));
                        m.stats = Some(s);
                        m.online = true;
                    }
                    Err(_) => m.online = false,
                }
            }
            if moved {
                this.sync_limits(cx);
            }
        });
    }
}

/// A button's request failed: say so as a toast, the server's sentence as the
/// detail. (An error beside the FIELD that caused it stays beside the field.)
pub(crate) fn fail(cx: &mut App, title: impl Into<String>, e: anyhow::Error) {
    crate::ui::shell::toast::error(cx, title, Some(e.to_string()));
}
