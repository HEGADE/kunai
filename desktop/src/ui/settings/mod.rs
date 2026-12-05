// The Settings screen: accounts, providers, channels, schedules, the GitHub
// App, network and the machine itself, as the web's Settings shows them
// (web/src/components/Settings.svelte and what it opens). The shell renders
// it as a screen and never looks inside.
//
// Contract with the shell (do not change the signatures without changing the
// shell): `SettingsView::new(client, cx)` builds it, the shell calls `refresh`
// each time the screen is opened, and the view emits nothing.
//
// The left rail is organised by SCOPE, as the web's is: Machines is the fleet,
// and everything under the machine's own name changes that one machine. Pick
// a different machine in Machines and the heading renames itself, which is
// what says which switches follow the pick.
//
// Files:
//   mod.rs        the frame: rail, section header, machines, shared plumbing
//   machines.rs   the fleet list, finding and adding machines, self-update
//   accounts.rs   Claude accounts and signing one in from here; failover
//   providers.rs  Codex, Grok, Kimi: sign in, pick a model
//   channels.rs   Telegram: token, pairing codes, who may use it
//   schedules.rs  scheduled prompts: list, create, edit, pause, delete
//   network.rs    the tailnet device and the network PIN
//   unattended.rs keep awake, lid, the thermal guard
//   reviews.rs    the GitHub App reviews post as, and what they run on
//   input.rs      the one-line text field, widgets.rs the shared pieces,
//   clock.rs      dates

mod accounts;
mod app;
mod channels;
pub mod clock;
pub mod input;
mod machines;
mod network;
mod providers;
mod reviews;
mod schedules;
mod unattended;
pub mod widgets;

use crate::api::Client;
use crate::api::settings::{Api, MachineInfo, MachineStats, Req, req};
use crate::theme;
use gpui::{
    AnyElement, App, Context, Entity, FontWeight, IntoElement, Render, SharedString, Window, div, prelude::*, px,
};
use input::{InputEvent, TextInput};
use std::rc::Rc;
use std::time::{Duration, Instant};
use widgets::{Dot, dot, ico};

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

    fn icon(self) -> &'static str {
        match self {
            Section::Machines => "hard-drives",
            Section::Accounts => "user-circle",
            Section::Providers => "cpu",
            Section::Channels => "chat-circle-text",
            Section::Schedules => "clock-counter-clockwise",
            Section::Network => "globe-simple",
            Section::Unattended => "moon",
            Section::Reviews => "list-checks",
            Section::App => "sliders-horizontal",
        }
    }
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
    section: Section,
    machines: Vec<Machine>,
    machines_loaded: bool,
    /// The machine the machine sections are about; None means this one.
    picked: Option<String>,
    /// Which picker menu is open, and the one a click outside just closed (a
    /// click on its own picker closes it first and must not reopen it).
    menu: Option<String>,
    menu_closed: Option<(String, Instant)>,
    /// When the screen was last drawn: polling stops once it is not on screen.
    drawn: Instant,
    ticks: u64,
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
        let field = |cx: &mut Context<Self>, ph: &str| cx.new(|cx| TextInput::new(ph.to_string(), cx));
        let inputs = Inputs {
            machine_label: field(cx, "Studio Mac"),
            machine_url: cx.new(|cx| TextInput::new("https://host.tailnet.ts.net:8443", cx).mono()),
            account_name: field(cx, "Work"),
            account_code: cx.new(|cx| TextInput::new("paste it here", cx).mono()),
            provider_code: cx.new(|cx| TextInput::new("paste it here", cx).mono()),
            provider_key: cx.new(|cx| TextInput::new("Paste your API key", cx).secret()),
            channel_token: cx.new(|cx| TextInput::new("Bot token", cx).secret()),
            app_id: cx.new(|cx| TextInput::new("4426586", cx).digits()),
            app_key: cx.new(|cx| TextInput::new("-----BEGIN RSA PRIVATE KEY-----", cx).mono()),
            pin: cx.new(|cx| TextInput::new("000000", cx).digits()),
            sched_prompt: field(cx, "What should Claude do?"),
            sched_cwd: cx.new(|cx| TextInput::new("/path/to/project", cx).mono()),
            sched_offset: cx.new(|cx| TextInput::new("1", cx).digits()),
            sched_at: cx.new(|cx| TextInput::new("2026-12-06 09:30", cx).mono()),
            soft_c: cx.new(|cx| TextInput::new("90", cx).digits()),
            max_hours: cx.new(|cx| TextInput::new("0", cx).digits()),
            hard_c: cx.new(|cx| TextInput::new("100", cx).digits()),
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
        // Typing re-renders the parts of the screen that judge the text (the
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
            section: Section::Machines,
            machines: Vec::new(),
            machines_loaded: false,
            picked: None,
            menu: None,
            menu_closed: None,
            drawn: Instant::now(),
            ticks: 0,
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
    /// from elsewhere in the app).
    pub fn show(&mut self, section: Section, cx: &mut Context<Self>) {
        self.go(section, cx);
    }

    /// Accounts for one machine, by its registry id: where "Add a machine"
    /// sends somebody to sign an account in on the machine it just added.
    /// The list is re-read, since that machine may be new to it.
    pub fn open_accounts_for(&mut self, id: &str, cx: &mut Context<Self>) {
        self.leave_section(cx);
        self.picked = Some(id.to_string());
        self.clear_machine_state();
        self.section = Section::Accounts;
        self.menu = None;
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
    #[allow(clippy::too_many_arguments)]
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

    fn go(&mut self, section: Section, cx: &mut Context<Self>) {
        if self.section != section {
            self.leave_section(cx);
            self.section = section;
            self.menu = None;
        }
        self.load_section(cx);
        cx.notify();
    }

    /// Anything a section had in flight that must not outlive it (a sign-in
    /// half done is cancelled on the server, as the web's reset does).
    fn leave_section(&mut self, cx: &mut Context<Self>) {
        self.reset_account_flow(cx);
        self.reset_provider_flow(cx);
    }

    fn pick_machine(&mut self, id: String, cx: &mut Context<Self>) {
        if self.sel_id() != id {
            self.leave_section(cx);
            self.picked = Some(id);
            self.clear_machine_state();
        }
        cx.notify();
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

    fn load_section(&mut self, cx: &mut Context<Self>) {
        match self.section {
            Section::Machines => {}
            Section::Accounts => self.load_accounts(cx),
            Section::Providers => self.load_providers(cx),
            Section::Channels => self.load_channels(cx),
            Section::Schedules => self.load_schedules(cx),
            Section::Network => self.load_network(cx),
            Section::Unattended => self.sync_limits(cx),
            Section::Reviews => self.load_reviews(cx),
            Section::App => {}
        }
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.ticks += 1;
        if self.drawn.elapsed() > Duration::from_secs(4) {
            return;
        }
        match self.section {
            Section::Accounts => self.poll_account_login(cx),
            Section::Providers => self.poll_provider_login(cx),
            // Anyone waiting to be let in should appear without a refresh: a
            // code read out over the phone.
            Section::Channels if self.ticks.is_multiple_of(5) => self.load_channels(cx),
            Section::Network => self.poll_network(cx),
            _ => {}
        }
    }

    // ---- the fleet ----------------------------------------------------------

    /// Loads the machine list from the hub and every machine's stats, then the
    /// open section. `section` false reloads only the list (after a change to
    /// a machine's own state, which the section has already applied).
    fn load_machines(&mut self, section: bool, cx: &mut Context<Self>) {
        let hub = self.hub.clone();
        let base = self.client.base().to_string();
        let known: Vec<(MachineInfo, Api)> = self.machines.iter().map(|m| (m.info.clone(), m.api.clone())).collect();
        self.spawn(
            cx,
            move || Ok(fetch_fleet(&hub, &base, known)),
            move |this, res: anyhow::Result<Vec<Machine>>, cx| {
                if let Ok(list) = res {
                    let before = this.sel_id();
                    this.machines = list;
                    this.machines_loaded = true;
                    if this.sel_id() != before && !before.is_empty() {
                        this.clear_machine_state();
                    }
                    this.after_machines(cx);
                    if section {
                        this.load_section(cx);
                    }
                }
            },
        );
    }

    /// Re-reads one machine's stats after something changed it.
    fn reload_stats(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.sel() else { return };
        let (api, id) = (m.api.clone(), m.info.id.clone());
        self.spawn(cx, move || api.fetch::<MachineStats>(&req::stats()), move |this, res, cx| {
            if let Some(m) = this.machines.iter_mut().find(|m| m.info.id == id) {
                match res {
                    Ok(s) => {
                        m.stats = Some(s);
                        m.online = true;
                    }
                    Err(_) => m.online = false,
                }
            }
            if this.section == Section::Unattended {
                this.sync_limits(cx);
            }
        });
    }

    // ---- render ---------------------------------------------------------------

    fn render_rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let group = |s: &str| {
            div()
                .px(px(10.))
                .pt(px(18.))
                .pb(px(6.))
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text3)
                .child(s.to_string())
        };
        let mut rail = div()
            .w(px(200.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(1.))
            .child(div().px(px(10.)).pb(px(6.)).font_family(theme::SERIF).text_size(px(26.)).child("Settings"))
            // This computer first: it is the one thing here that is not a
            // kunai machine, and it never depends on one being reachable.
            .child(group("This computer"))
            .child(self.rail_link(Section::App, None, cx))
            .child(div().h(px(10.)))
            .child(group("Fleet"))
            .child(self.rail_link(Section::Machines, Some(self.machines.len().max(1).to_string()), cx));
        if let Some(m) = self.sel() {
            // The machine's own name as the heading: a word like "Machine"
            // would be one more thing that does not say which one.
            rail = rail.child(
                div()
                    .mt(px(12.))
                    .mx(px(10.))
                    .pt(px(14.))
                    .pb(px(6.))
                    .border_t_1()
                    .border_color(t.line)
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(dot(if m.online { Dot::On } else { Dot::Off }))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .font_family(theme::MONO)
                            .text_size(px(12.))
                            .text_color(t.text2)
                            .child(m.info.label.clone()),
                    ),
            );
            for s in Section::MACHINE {
                let count = (s == Section::Channels)
                    .then(|| self.chan.channels.iter().map(|c| c.waiting.len()).sum::<usize>())
                    .filter(|n| *n > 0)
                    .map(|n| format!("{n} waiting"));
                rail = rail.child(self.rail_link(s, count, cx));
            }
        }
        rail
    }

    fn rail_link(&self, s: Section, count: Option<String>, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let on = self.section == s;
        div()
            .id(SharedString::from(format!("rail-{}", s.title().to_lowercase())))
            .h(px(32.))
            .px(px(10.))
            .rounded(px(8.))
            .flex()
            .items_center()
            .gap(px(10.))
            .cursor_pointer()
            .text_size(px(13.5))
            .when(on, |d| d.bg(t.sunk).font_weight(FontWeight::MEDIUM))
            .text_color(if on { t.text } else { t.text2 })
            .hover(|d| d.bg(theme::calm().sunk))
            .child(ico(s.icon(), 17., if on { t.text } else { t.text3 }))
            .child(div().flex_1().child(s.title()))
            .children(count.map(|c| div().font_family(theme::MONO).text_size(px(11.)).text_color(t.text3).child(c)))
            .on_click(cx.listener(move |this, _, _, cx| this.go(s, cx)))
    }

    fn render_section(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.section == Section::Machines {
            return self.render_machines(cx);
        }
        if self.section == Section::App {
            return self.render_app(window, cx);
        }
        let Some(m) = self.sel() else {
            let msg = if self.machines_loaded { "No machines yet." } else { "Reading the machine\u{2026}" };
            return widgets::note(msg).into_any_element();
        };
        if !m.online {
            return widgets::note(format!("{} is offline. Nothing here can be changed until it is back.", m.info.label)).into_any_element();
        }
        match self.section {
            Section::Machines | Section::App => unreachable!(),
            Section::Accounts => self.render_accounts(window, cx),
            Section::Providers => self.render_providers(cx),
            Section::Channels => self.render_channels(cx),
            Section::Schedules => self.render_schedules(cx),
            Section::Network => self.render_network(cx),
            Section::Unattended => self.render_unattended(cx),
            Section::Reviews => self.render_reviews(cx),
        }
    }
}

/// The machine list, with this machine always in it and each one's stats.
/// The self entry is reached at the address this app is talking to, which is
/// the one proven reachable (the registry's URL for it is its tailnet name).
fn fetch_fleet(hub: &Api, base: &str, known: Vec<(MachineInfo, Api)>) -> Vec<Machine> {
    let infos: Vec<MachineInfo> = match hub.fetch::<Vec<MachineInfo>>(&req::machines()) {
        Ok(v) => v,
        // Keep whatever we had; a blipped answer must not empty the list.
        Err(_) if !known.is_empty() => known.iter().map(|(i, _)| i.clone()).collect(),
        Err(_) => Vec::new(),
    };
    let mut infos = infos;
    if !infos.iter().any(|m| m.is_self) {
        infos.insert(0, MachineInfo { id: "self".into(), label: String::new(), url: String::new(), is_self: true });
    }
    let handles: Vec<_> = infos
        .into_iter()
        .map(|info| {
            let api = if info.is_self || info.url.is_empty() { Api::new(base) } else { Api::new(&info.url) };
            std::thread::spawn(move || {
                let stats = api.fetch::<MachineStats>(&req::stats());
                (info, api, stats)
            })
        })
        .collect();
    handles
        .into_iter()
        .filter_map(|h| h.join().ok())
        .map(|(mut info, api, stats)| {
            let online = stats.is_ok();
            let stats = stats.ok();
            if info.label.is_empty() {
                info.label = stats.as_ref().map(|s| s.hostname.clone()).filter(|h| !h.is_empty()).unwrap_or_else(|| "This machine".into());
            }
            Machine { info, api, online, stats }
        })
        .collect()
}

/// A button's request failed: say so as a toast, the server's sentence as the
/// detail. (An error beside the FIELD that caused it stays beside the field.)
pub(crate) fn fail(cx: &mut App, title: impl Into<String>, e: anyhow::Error) {
    crate::ui::shell::toast::error(cx, title, Some(e.to_string()));
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drawn = Instant::now();
        let t = theme::calm();
        let section = self.section;
        let body = self.render_section(window, cx);
        let panel = div()
            .flex_1()
            .min_w_0()
            .max_w(px(660.))
            .flex()
            .flex_col()
            .child(
                div()
                    .mb(px(16.))
                    .child(div().text_size(px(19.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(section.title()))
                    .child(div().mt(px(4.)).text_size(px(13.)).line_height(px(19.)).text_color(t.text3).child(section.blurb())),
            )
            .child(body);
        div()
            .id("settings")
            .size_full()
            .overflow_y_scroll()
            .bg(t.canvas)
            .text_color(t.text)
            .font_family(theme::SANS)
            .child(
                div()
                    .w_full()
                    .max_w(px(940.))
                    .mx_auto()
                    .px(px(28.))
                    .pt(px(30.))
                    .pb(px(80.))
                    .flex()
                    .gap(px(36.))
                    .child(self.render_rail(cx))
                    .child(panel),
            )
    }
}
