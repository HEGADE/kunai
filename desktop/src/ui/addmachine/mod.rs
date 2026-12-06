// "Add a machine": install kunai on another computer over SSH and come back
// with it linked. One sheet in two halves: on the left the two machines and
// the line between them (art.rs), on the right what is happening now.
//
//   Where      one field, `user@host[:port]`, and Sign-in options folded
//              under it (port, my keys / a key file / a password)
//   No key     only when "my keys" were all refused: a password or a key
//              file, asked in place rather than as a failure
//   Host key   a first connection shows the machine's key to trust before
//              anything else is sent; a changed key is refused
//   Work       one checklist: signed in, the system, Claude Code (installed
//              with Anthropic's own installer if it is missing, or skipped),
//              kunai, signing in to Claude on it, and linking it here
//   Done       every row ticked, and a session can start there
//
// The order of the work is the installer's, not the picture's: kunai's
// install.sh refuses to run without Claude Code on the machine, so Claude
// Code is asked about first.
//
// The sheet floats over whatever screen opened it and belongs to neither: it
// lives in a GPUI global the shell draws. Hide keeps it working out of sight;
// it comes back by itself when it needs an answer or is done.
//
// Credentials are used for this install and dropped with the sheet. They are
// never written anywhere and never logged, and a password reaches the other
// machine only on a command's stdin (for sudo), never on its command line.

mod art;
mod claude;
mod connect;
mod fixture;
pub use fixture::STATES as FIXTURE_STATES;
mod form;
pub mod model;
mod parts;
mod progress;
mod run;
mod steps;

use crate::api::settings::{Api, MachineInfo, MachineStats, req};
use crate::remote::known_hosts::KnownHosts;
use crate::remote::plan::Probe;
use crate::remote::ssh::Target;
use crate::theme;
use crate::ui::shell::input::{InputEvent, TextInput};
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, ExternalPaths, FocusHandle, Global, IntoElement, Render, Window, div, prelude::*, px,
    rgb,
};
use model::{ClaudeCode, Kunai, Link, Linger, Run, SignIn};
use std::path::PathBuf;
use std::rc::Rc;

pub type Hook = Rc<dyn Fn(&MachineInfo, &mut Window, &mut App)>;
pub type AddedHook = Rc<dyn Fn(&MachineInfo, &mut App)>;

/// What the opener wants done once a machine is added, and when the person
/// asks to start a session on it.
#[derive(Clone)]
pub struct Hooks {
    pub added: AddedHook,
    pub start_session: Hook,
}

/// The sheet, if one is open, and whether it is hidden while it works.
#[derive(Default)]
pub struct Sheet {
    view: Option<Entity<AddMachine>>,
    hidden: bool,
}

impl Global for Sheet {}

/// Opens the sheet against the hub at `hub_base`, or brings back the one
/// that was hidden while it worked.
pub fn open(hub_base: &str, hooks: Hooks, window: &mut Window, cx: &mut App) {
    if let Some(s) = cx.try_global::<Sheet>()
        && let Some(v) = s.view.clone()
    {
        cx.set_global(Sheet { view: Some(v), hidden: false });
        return;
    }
    let hub = Api::new(hub_base);
    let view = cx.new(|cx| AddMachine::new(hub, hooks, cx));
    view.update(cx, |v, cx| v.addr.update(cx, |i, cx| i.focus(window, cx)));
    cx.set_global(Sheet { view: Some(view), hidden: false });
}

/// Opens it in a state of its own, with made-up facts and no network, so
/// every state can be looked at and screenshot (examples/addmachine.rs).
pub fn open_fixture(state: &str, window: &mut Window, cx: &mut App) {
    let hooks = Hooks { added: Rc::new(|_, _| {}), start_session: Rc::new(|_, _, _| {}) };
    let view = cx.new(|cx| {
        let mut v = AddMachine::blank(Api::new("http://127.0.0.1:9"), hooks, cx);
        v.fixture(state, cx);
        v
    });
    view.update(cx, |v, cx| v.addr.update(cx, |i, cx| i.focus(window, cx)));
    cx.set_global(Sheet { view: Some(view), hidden: false });
}

pub fn close(cx: &mut App) {
    cx.set_global(Sheet::default());
}

pub fn is_open(cx: &App) -> bool {
    cx.try_global::<Sheet>().is_some_and(|s| s.view.is_some() && !s.hidden)
}

/// The sheet over a scrim, or nothing (none open, or hidden).
pub fn render(cx: &App) -> Option<AnyElement> {
    let s = cx.try_global::<Sheet>()?;
    if s.hidden {
        return None;
    }
    let view = s.view.clone()?;
    Some(
        div()
            .id("add-machine-scrim")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .bg(crate::ui::shell::scrim_color())
            .flex()
            .justify_center()
            .items_center()
            .child(view)
            .into_any_element(),
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum AuthKind {
    /// The agent and the default keys.
    Mine,
    File,
    Password,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Where,
    Connecting,
    /// "My keys" were all refused: a password or a key file, in place.
    NoKey,
    HostKey { key: String, fingerprint: String, algorithm: String },
    HostChanged { fingerprint: String, file: String },
    Work,
    Done,
}

pub struct AddMachine {
    hub: Api,
    hooks: Hooks,
    store: KnownHosts,
    focus: FocusHandle,
    addr: Entity<TextInput>,
    port: Entity<TextInput>,
    passphrase: Entity<TextInput>,
    password: Entity<TextInput>,
    account_name: Entity<TextInput>,
    code: Entity<TextInput>,
    key_file: Option<PathBuf>,
    auth: AuthKind,
    options_open: bool,
    stage: Stage,
    /// What went wrong reaching the machine, in the note above the form.
    error: Option<String>,
    /// The last Connect came from the no-key note, so a refusal returns there.
    no_key: bool,
    probe: Option<Probe>,
    /// The connection the probe was made with, reused for every later step.
    target: Option<Target>,
    claude: ClaudeCode,
    kunai: Kunai,
    run: Option<Run>,
    account: SignIn,
    register: Link,
    linger: Linger,
    rechecking: bool,
    /// The new machine's kunai, once it has an address.
    peer: Option<Api>,
    /// The accounts already listed there, so a typed name that is one of
    /// them signs that one in rather than adding a second.
    peer_accounts: Vec<String>,
    login_id: String,
    login_url: String,
    show_code: bool,
    editing_name: bool,
    code_error: Option<String>,
    added: Option<MachineInfo>,
    /// Bumped by "Add another", so answers for the machine before are dropped.
    epoch: u64,
    /// The hub's channel and its own tailnet origin, read on open.
    hub_stats: Option<MachineStats>,
    hub_url: Option<String>,
}

impl AddMachine {
    fn new(hub: Api, hooks: Hooks, cx: &mut Context<Self>) -> Self {
        let me = Self::blank(hub, hooks, cx);
        me.read_hub(cx);
        me
    }

    fn blank(hub: Api, hooks: Hooks, cx: &mut Context<Self>) -> Self {
        let addr = cx.new(|cx| TextInput::new("you@studio.local", cx).mono());
        let port = cx.new(|cx| TextInput::new("22", cx).digits());
        let passphrase = cx.new(|cx| TextInput::new("Only if the key has one", cx).secret());
        let password = cx.new(|cx| TextInput::new("Its password", cx).secret());
        let account_name = cx.new(|cx| TextInput::new("Claude", cx));
        let code = cx.new(|cx| TextInput::new("Paste the code", cx).mono());
        for i in [&addr, &port, &passphrase, &password] {
            cx.subscribe(i, |this, _, ev: &InputEvent, cx| match ev {
                InputEvent::Changed => {
                    if this.stage == Stage::Where {
                        this.error = None;
                    }
                    cx.notify()
                }
                InputEvent::Submit => {
                    if matches!(this.stage, Stage::Where | Stage::NoKey) {
                        this.connect(cx);
                    }
                }
                // Escape in a field closes the sheet, as it does elsewhere on it.
                InputEvent::Cancel => this.dismiss(cx),
                InputEvent::Up | InputEvent::Down => {}
            })
            .detach();
        }
        cx.subscribe(&account_name, |this, _, ev: &InputEvent, cx| match ev {
            InputEvent::Submit => this.start_sign_in(cx),
            InputEvent::Cancel => {
                this.editing_name = false;
                cx.notify()
            }
            _ => cx.notify(),
        })
        .detach();
        cx.subscribe(&code, |this, _, ev: &InputEvent, cx| match ev {
            InputEvent::Submit => this.submit_code(cx),
            InputEvent::Cancel => {
                this.show_code = false;
                cx.notify()
            }
            _ => {
                this.code_error = None;
                cx.notify()
            }
        })
        .detach();
        AddMachine {
            hub,
            hooks,
            store: KnownHosts::default_store(),
            focus: cx.focus_handle(),
            addr,
            port,
            passphrase,
            password,
            account_name,
            code,
            key_file: None,
            auth: AuthKind::Mine,
            options_open: false,
            stage: Stage::Where,
            error: None,
            no_key: false,
            probe: None,
            target: None,
            claude: ClaudeCode::Unknown,
            kunai: Kunai::Waiting,
            run: None,
            account: SignIn::Unknown,
            register: Link::Waiting,
            linger: Linger::Unneeded,
            rechecking: false,
            peer: None,
            peer_accounts: vec![],
            login_id: String::new(),
            login_url: String::new(),
            show_code: false,
            editing_name: false,
            code_error: None,
            added: None,
            epoch: 0,
            hub_stats: None,
            hub_url: None,
        }
    }

    /// The hub's channel (a nightly hub gets a nightly peer) and its own
    /// tailnet origin (where the new machine forwards push wake-ups).
    fn read_hub(&self, cx: &mut Context<Self>) {
        let hub = self.hub.clone();
        cx.spawn(async move |this, cx| {
            let (stats, machines) = cx
                .background_spawn(async move { (hub.fetch::<MachineStats>(&req::stats()), hub.fetch::<Vec<MachineInfo>>(&req::machines())) })
                .await;
            let _ = this.update(cx, |this, _| {
                this.hub_stats = stats.ok();
                this.hub_url = machines.ok().and_then(|m| m.into_iter().find(|m| m.is_self)).map(|m| m.url).filter(|u| !u.is_empty());
            });
        })
        .detach();
    }

    fn text(&self, i: &Entity<TextInput>, cx: &App) -> String {
        i.read(cx).text().trim().to_string()
    }

    /// The new machine's short name, for headings: what the machine calls
    /// itself once probed, else what was typed.
    fn host(&self, cx: &App) -> String {
        if let Some(p) = &self.probe
            && let Some(t) = &self.target
        {
            return crate::remote::plan::machine_label(p, &t.host);
        }
        model::parse_address(self.addr.read(cx).text()).map(|a| model::short_host(&a.host)).unwrap_or_default()
    }

    /// Something is running over there that closing would orphan.
    fn working(&self) -> bool {
        matches!(self.claude, ClaudeCode::Installing)
            || self.run.as_ref().is_some_and(|r| !r.finished && !(r.live() && r.phone.is_some()))
            || matches!(self.account, SignIn::Checking | SignIn::Starting | SignIn::Waiting | SignIn::Finishing)
            || self.register == Link::Doing
    }

    /// Paused on a question (Claude Code missing, kunai already there, the
    /// Claude sign-in): hidden, the answer is still waiting when it is back.
    fn waiting_on_person(&self) -> bool {
        self.claude == ClaudeCode::Missing || matches!(self.kunai, Kunai::Existing(_)) || self.account == SignIn::Ready
    }

    /// Escape, the close button, Cancel: work under way is hidden, not
    /// dropped, since it carries on over there regardless.
    fn dismiss(&mut self, cx: &mut Context<Self>) {
        if self.stage == Stage::Work && (self.working() || self.waiting_on_person()) {
            return self.hide(cx);
        }
        self.cancel_login(cx);
        close(cx);
    }

    fn hide(&mut self, cx: &mut Context<Self>) {
        cx.set_global(Sheet { view: Some(cx.entity()), hidden: true });
    }

    /// Brings a hidden sheet back: it needs an answer, or it is done.
    fn surface(&mut self, cx: &mut Context<Self>) {
        if cx.try_global::<Sheet>().is_some_and(|s| s.hidden) {
            cx.set_global(Sheet { view: Some(cx.entity()), hidden: false });
        }
    }

    /// Back to an empty Where, for the next machine.
    fn add_another(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_login(cx);
        let hub = self.hub.clone();
        let hooks = self.hooks.clone();
        let (stats, url) = (self.hub_stats.take(), self.hub_url.take());
        let epoch = self.epoch + 1;
        *self = Self::blank(hub, hooks, cx);
        self.hub_stats = stats;
        self.hub_url = url;
        self.epoch = epoch;
        self.addr.update(cx, |i, cx| i.focus(window, cx));
        cx.notify();
    }
}

impl Render for AddMachine {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let art = art::render(self.art(cx), cx);
        let right = match self.stage.clone() {
            Stage::Where | Stage::Connecting | Stage::NoKey => self.render_where(window, cx),
            Stage::HostKey { fingerprint, algorithm, .. } => self.render_host_key(&fingerprint, &algorithm, cx),
            Stage::HostChanged { fingerprint, file } => self.render_host_changed(&fingerprint, &file, cx),
            Stage::Work | Stage::Done => self.render_work(window, cx),
        };
        let t = theme::calm();
        div()
            .id("add-machine")
            .key_context("AddMachine")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &crate::app::Dismiss, _, cx| this.dismiss(cx)))
            .occlude()
            .relative()
            .w(px(820.))
            .min_h(px(500.))
            .flex()
            .rounded(px(22.))
            .overflow_hidden()
            .bg(rgb(parts::SHEET))
            .shadow_lg()
            .text_color(t.text)
            .font_family(theme::SANS)
            .drag_over::<ExternalPaths>(|s, _, _, _| s.opacity(0.92))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                if let Some(p) = paths.paths().first() {
                    this.set_key(p.clone(), cx);
                }
            }))
            .child(art)
            .child(div().flex_1().min_w_0().flex().flex_col().pt(px(46.)).px(px(44.)).pb(px(34.)).child(right))
            .child(
                div()
                    .id("am-x")
                    .absolute()
                    .top(px(18.))
                    .right(px(18.))
                    .size(px(30.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(parts::WELL)))
                    .child(crate::ui::settings::widgets::ico("x", 14., rgb(parts::QUIET)))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.dismiss(cx))),
            )
    }
}
