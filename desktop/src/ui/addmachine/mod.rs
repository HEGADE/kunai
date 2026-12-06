// "Add a machine": install kunai on another computer over SSH and come back
// with its link. One sheet, five steps, each a state of its own:
//
//   Connect  host, port, user, and a key file or a password; a first
//            connection shows the machine's key to trust before anything
//            else is sent
//   Check    what the machine has: system, Claude Code, Tailscale, kunai
//   Install  Claude Code first if it is missing, then kunai's own installer,
//            read line by line into steps (the raw output behind "Details")
//   Link     the address other devices use: the tailnet one, or the device
//            sign-in link and then the device's address; lingering on Linux
//   Done     registered with this hub, and an account to sign in next
//
// The sheet floats over whatever screen opened it (Settings > Machines, or
// the machine picker) and belongs to neither: it lives in a GPUI global the
// shell draws, and the opener hands in what to do once a machine is added.
//
// Credentials are used for this install and dropped with the sheet. They are
// never written anywhere and never logged: the details log is the remote
// installer's own output, and a password reaches the other machine only on a
// command's stdin (for sudo), never on its command line.

use crate::api::settings::{Api, MachineInfo, MachineStats, req};
use crate::remote::known_hosts::KnownHosts;
use crate::remote::plan::{self, InstallOptions, Phase, Probe, Said};
use crate::remote::ssh::{Auth, ConnectError, Target};
use crate::remote::{self, Event};
use crate::theme;
use crate::ui::conversation::spinner::Spinner;
use crate::ui::shell::input::{InputEvent, TextInput};
use crate::ui::settings::widgets::{self, Weight, button, ico};
use futures::StreamExt;
use gpui::{
    AnyElement, App, ClickEvent, ClipboardItem, Context, Div, Entity, ExternalPaths, FocusHandle, FontWeight, Global,
    IntoElement, PathPromptOptions, Render, ScrollHandle, SharedString, Window, div, prelude::*, px,
};
use std::rc::Rc;

pub type Hook = Rc<dyn Fn(&MachineInfo, &mut App)>;

/// What the opener wants done once a machine is added, and when the person
/// asks to sign an account in on it.
#[derive(Clone)]
pub struct Hooks {
    pub added: Hook,
    pub add_account: Hook,
}

/// The open sheet, if any. The shell observes it and draws it.
#[derive(Default)]
pub struct Sheet(Option<Entity<AddMachine>>);

impl Global for Sheet {}

/// Opens the sheet against the hub at `hub_base`.
pub fn open(hub_base: &str, hooks: Hooks, window: &mut Window, cx: &mut App) {
    let hub = Api::new(hub_base);
    let view = cx.new(|cx| AddMachine::new(hub, hooks, cx));
    view.update(cx, |v, cx| v.host.update(cx, |i, cx| i.focus(window, cx)));
    cx.set_global(Sheet(Some(view)));
}

pub fn close(cx: &mut App) {
    cx.set_global(Sheet(None));
}

pub fn is_open(cx: &App) -> bool {
    cx.try_global::<Sheet>().is_some_and(|s| s.0.is_some())
}

/// The sheet over a scrim, or nothing.
pub fn render(cx: &App) -> Option<AnyElement> {
    let view = cx.try_global::<Sheet>()?.0.clone()?;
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
            .items_start()
            .pt(px(56.))
            .child(view)
            .into_any_element(),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AuthKind {
    Key,
    Password,
}

/// The machine the hub registered, once it has.
#[derive(Clone, Debug)]
struct Added(MachineInfo);

impl PartialEq for Added {
    fn eq(&self, other: &Self) -> bool {
        self.0.id == other.0.id && self.0.url == other.0.url
    }
}

impl Eq for Added {}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    Connect,
    Connecting,
    HostKey { key: String, fingerprint: String, algorithm: String },
    HostChanged { fingerprint: String, file: String },
    Check,
    Install,
    Link,
    Done(Added),
}

impl Step {
    /// Which of the five steps the trail marks.
    fn index(&self) -> usize {
        match self {
            Step::Connect | Step::Connecting | Step::HostKey { .. } | Step::HostChanged { .. } => 0,
            Step::Check => 1,
            Step::Install => 2,
            Step::Link => 3,
            Step::Done(_) => 4,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mark {
    Waiting,
    Doing,
    Done,
    Failed,
}

/// One install, as the sheet shows it.
#[derive(Default)]
struct Run {
    /// Claude Code's own step, when it was missing.
    claude: Option<Mark>,
    claude_version: String,
    claude_error: Option<String>,
    kunai_started: bool,
    phases: Vec<(Phase, Mark)>,
    fetching: Option<String>,
    log: Vec<String>,
    sign_in: Option<String>,
    signed_in: bool,
    certifying: bool,
    phone: Option<String>,
    no_phone: Option<String>,
    local_only: bool,
    no_linger: bool,
    failed: Option<String>,
    /// The installer's last words before it stopped.
    fail_context: Vec<String>,
    finished: bool,
}

const LOG_KEEP: usize = 2000;

impl Run {
    fn new(claude: bool, tailnet: bool) -> Run {
        Run {
            claude: claude.then_some(Mark::Waiting),
            phases: Phase::all(tailnet).into_iter().map(|p| (p, Mark::Waiting)).collect(),
            ..Default::default()
        }
    }

    fn live(&self) -> bool {
        self.phases.iter().any(|(p, m)| *p == Phase::Live && *m == Mark::Done)
    }

    /// The next stage not yet done is the one under way.
    fn advance(&mut self) {
        if !self.kunai_started || self.failed.is_some() {
            return;
        }
        let mut seen_doing = false;
        for (_, m) in self.phases.iter_mut() {
            match *m {
                Mark::Done => {}
                _ if !seen_doing => {
                    *m = Mark::Doing;
                    seen_doing = true;
                }
                _ => *m = Mark::Waiting,
            }
        }
    }

    fn apply(&mut self, e: Event) {
        match e {
            Event::ClaudeStarted => self.claude = Some(Mark::Doing),
            Event::ClaudeDone(Ok(v)) => {
                self.claude = Some(Mark::Done);
                self.claude_version = v;
            }
            Event::ClaudeDone(Err(e)) => {
                self.claude = Some(Mark::Failed);
                self.claude_error = Some(e.clone());
                self.failed = Some(format!("Claude Code did not install: {e}"));
                self.finished = true;
            }
            Event::KunaiStarted => {
                self.kunai_started = true;
                self.advance();
            }
            Event::Line(l) => {
                self.log.push(l);
                if self.log.len() > LOG_KEEP {
                    self.log.drain(..self.log.len() - LOG_KEEP);
                }
            }
            Event::Said(s) => match s {
                Said::Done(p) => {
                    if let Some(x) = self.phases.iter_mut().find(|(q, _)| *q == p) {
                        x.1 = Mark::Done;
                    }
                    // A certificate that would not mint drops the step.
                    if p == Phase::Service {
                        for x in self.phases.iter_mut().filter(|(q, m)| *q == Phase::Certificate && *m != Mark::Done) {
                            x.1 = Mark::Done;
                        }
                    }
                    self.advance();
                }
                Said::Fetching(f) => self.fetching = Some(f),
                Said::SignIn(u) => self.sign_in = Some(u),
                Said::SignedIn => self.signed_in = true,
                Said::Certifying => {
                    self.signed_in = true;
                    self.certifying = true;
                }
                Said::Phone(u) => self.phone = Some(u),
                Said::NoPhone(r) => self.no_phone = Some(r),
                Said::NoLinger => self.no_linger = true,
                Said::LocalOnly => {
                    self.local_only = true;
                    self.phases.retain(|(p, _)| *p != Phase::Certificate);
                }
                Said::Failed(r) => {
                    // "see log above" means the terminal; the lines it means
                    // are the last few before it, so they are shown with it.
                    self.failed = Some(r.replace(" (see log above)", "").replace(" (see above)", ""));
                    // Only what it printed since the last stage it reported.
                    let mut last: Vec<String> = self
                        .log
                        .iter()
                        .rev()
                        .take_while(|l| plan::read_line(l).is_none())
                        .filter(|l| !l.trim().is_empty())
                        .take(4)
                        .map(|l| l.trim().to_string())
                        .collect();
                    last.reverse();
                    self.fail_context = last;
                }
            },
            Event::Finished(res) => {
                self.finished = true;
                match res {
                    Ok(Some(0)) => {}
                    Ok(code) if self.failed.is_none() && !(self.live() && self.phone.is_some()) => {
                        self.failed = Some(match code {
                            Some(c) => format!("The installer stopped (exit {c}) without saying why. The details have its output."),
                            None => "The connection closed before the installer finished.".into(),
                        });
                    }
                    Ok(_) => {}
                    Err(e) => self.failed = Some(if self.failed.is_some() { self.failed.take().unwrap() } else { e }),
                }
                if self.failed.is_some() {
                    for x in self.phases.iter_mut().filter(|(_, m)| *m == Mark::Doing) {
                        x.1 = Mark::Failed;
                    }
                }
            }
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Linger {
    Unneeded,
    Off,
    Working,
    On,
    Failed(String),
}

pub struct AddMachine {
    hub: Api,
    hooks: Hooks,
    store: KnownHosts,
    focus: FocusHandle,
    host: Entity<TextInput>,
    port: Entity<TextInput>,
    user: Entity<TextInput>,
    key_path: Entity<TextInput>,
    passphrase: Entity<TextInput>,
    password: Entity<TextInput>,
    auth: AuthKind,
    step: Step,
    /// What went wrong on the Connect step, beside the fields.
    error: Option<String>,
    probe: Option<Probe>,
    /// The connection the probe was made with, reused for every later step.
    target: Option<Target>,
    run: Option<Run>,
    details: bool,
    log_scroll: ScrollHandle,
    body_scroll: ScrollHandle,
    linger: Linger,
    registering: bool,
    register_error: Option<String>,
    rechecking: bool,
    /// The hub's channel and its own tailnet origin, read on open.
    hub_stats: Option<MachineStats>,
    hub_url: Option<String>,
}

impl AddMachine {
    fn new(hub: Api, hooks: Hooks, cx: &mut Context<Self>) -> Self {
        let field = |cx: &mut Context<Self>, ph: &str| cx.new(|cx| TextInput::new(ph.to_string(), cx).framed());
        let host = field(cx, "studio.local or 192.168.1.20");
        let port = cx.new(|cx| TextInput::new("22", cx).digits().framed());
        port.update(cx, |i, cx| i.set_text("22", cx));
        let user = field(cx, "you");
        if let Ok(me) = std::env::var("USER") {
            user.update(cx, |i, cx| i.set_text(&me, cx));
        }
        let key_path = cx.new(|cx| TextInput::new("~/.ssh/id_ed25519", cx).mono().framed());
        let passphrase = cx.new(|cx| TextInput::new("only if the key has one", cx).secret().framed());
        let password = cx.new(|cx| TextInput::new("", cx).secret().framed());
        for i in [&host, &port, &user, &key_path, &passphrase, &password] {
            cx.subscribe(i, |this, _, ev: &InputEvent, cx| match ev {
                InputEvent::Changed => cx.notify(),
                InputEvent::Submit => {
                    if this.step == Step::Connect {
                        this.connect(cx);
                    }
                }
                // Escape in a field closes the sheet, as it does elsewhere on it.
                InputEvent::Cancel => this.dismiss(cx),
                InputEvent::Up | InputEvent::Down => {}
            })
            .detach();
        }
        let me = AddMachine {
            hub,
            hooks,
            store: KnownHosts::default_store(),
            focus: cx.focus_handle(),
            host,
            port,
            user,
            key_path,
            passphrase,
            password,
            auth: AuthKind::Key,
            step: Step::Connect,
            error: None,
            probe: None,
            target: None,
            run: None,
            details: false,
            log_scroll: ScrollHandle::new(),
            body_scroll: ScrollHandle::new(),
            linger: Linger::Unneeded,
            registering: false,
            register_error: None,
            rechecking: false,
            hub_stats: None,
            hub_url: None,
        };
        me.read_hub(cx);
        me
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

    fn busy(&self) -> bool {
        matches!(self.step, Step::Connecting) || self.run.as_ref().is_some_and(|r| !r.finished)
    }

    fn dismiss(&mut self, cx: &mut Context<Self>) {
        if self.run.as_ref().is_some_and(|r| !r.finished && !r.live()) {
            // An install half done is not something to walk away from by
            // accident; it carries on over there regardless.
            return;
        }
        close(cx);
    }

    /// The target the form describes, or what is missing from it.
    fn target_from_form(&self, cx: &App) -> Result<Target, String> {
        let host = self.text(&self.host, cx);
        if host.is_empty() {
            return Err("Type the machine's name or address.".into());
        }
        let port: u16 = match self.text(&self.port, cx) {
            p if p.is_empty() => 22,
            p => p.parse().map_err(|_| "The port is a number from 1 to 65535.".to_string())?,
        };
        let user = self.text(&self.user, cx);
        if user.is_empty() {
            return Err("Type the user to sign in as.".into());
        }
        let auth = match self.auth {
            AuthKind::Key => {
                let p = self.text(&self.key_path, cx);
                if p.is_empty() {
                    return Err("Choose the private key file you sign in with.".into());
                }
                Auth::Key { path: expand_home(&p).into(), passphrase: self.passphrase.read(cx).text().to_string() }
            }
            AuthKind::Password => {
                let p = self.password.read(cx).text().to_string();
                if p.is_empty() {
                    return Err("Type the password.".into());
                }
                Auth::Password(p)
            }
        };
        Ok(Target { host, port, user, auth })
    }

    fn connect(&mut self, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let t = match self.target_from_form(cx) {
            Ok(t) => t,
            Err(e) => {
                self.error = Some(e);
                cx.notify();
                return;
            }
        };
        self.error = None;
        self.step = Step::Connecting;
        self.probe_with(t, cx);
        cx.notify();
    }

    fn probe_with(&mut self, t: Target, cx: &mut Context<Self>) {
        let store = self.store.clone();
        cx.spawn(async move |this, cx| {
            let t2 = t.clone();
            let res = on_thread(move || remote::probe(&t2, &store)).await;
            let _ = this.update(cx, |this, cx| {
                this.rechecking = false;
                match res {
                    Ok(p) => {
                        this.linger = if p.needs_linger() { Linger::Off } else { Linger::Unneeded };
                        this.probe = Some(p);
                        this.target = Some(t);
                        if this.step != Step::Link {
                            this.step = Step::Check;
                        }
                    }
                    Err(ConnectError::UnknownHost { key, fingerprint, algorithm }) => {
                        this.target = Some(t);
                        this.step = Step::HostKey { key, fingerprint, algorithm };
                    }
                    Err(ConnectError::HostKeyChanged { fingerprint, file }) => {
                        this.target = Some(t);
                        this.step = Step::HostChanged { fingerprint, file };
                    }
                    Err(e) => {
                        if this.step == Step::Link {
                            crate::ui::shell::toast::error(cx, "Could not reach the machine", Some(e.to_string()));
                        } else {
                            this.step = Step::Connect;
                            this.error = Some(e.to_string());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn trust(&mut self, key: String, cx: &mut Context<Self>) {
        let Some(t) = self.target.clone() else { return };
        if let Err(e) = remote::trust(&self.store, &t, &key) {
            self.step = Step::Connect;
            self.error = Some(format!("Could not save the machine's key: {e}"));
            return cx.notify();
        }
        self.step = Step::Connecting;
        self.probe_with(t, cx);
        cx.notify();
    }

    fn forget_key(&mut self, cx: &mut Context<Self>) {
        let Some(t) = self.target.clone() else { return };
        if let Err(e) = self.store.forget(&t.host_id()) {
            crate::ui::shell::toast::error(cx, "Could not forget the old key", Some(e.to_string()));
            return;
        }
        self.step = Step::Connecting;
        self.probe_with(t, cx);
        cx.notify();
    }

    fn pick_key(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Use this key".into()) });
        cx.spawn(async move |this, cx| {
            let res = rx.await;
            let _ = this.update(cx, |this, cx| match res {
                Ok(Ok(Some(paths))) => {
                    if let Some(p) = paths.first() {
                        this.set_key(p.display().to_string(), cx);
                    }
                }
                Ok(Ok(None)) => {}
                Ok(Err(e)) => {
                    crate::ui::shell::toast::error(cx, "Could not open the file picker", Some(format!("{e:#}. Type the path, or drop the file on the field.")))
                }
                Err(_) => {}
            });
        })
        .detach();
    }

    fn set_key(&mut self, path: String, cx: &mut Context<Self>) {
        self.key_path.update(cx, |i, cx| i.set_text(&path, cx));
        self.error = None;
        cx.notify();
    }

    /// Starts the install: Claude Code first when it is missing, then kunai.
    fn install(&mut self, cx: &mut Context<Self>) {
        let (Some(t), Some(p)) = (self.target.clone(), self.probe.clone()) else { return };
        if self.busy() {
            return;
        }
        let claude = !p.has_claude();
        self.run = Some(Run::new(claude, p.tailnet_ready()));
        self.details = false;
        self.step = Step::Install;
        let opts = InstallOptions {
            nightly: self.hub_stats.as_ref().is_some_and(|s| s.channel == "nightly"),
            hub_url: self.hub_url.clone(),
            upload_binary: remote::local_binary(&p.platform()).is_some(),
            extra: plan::extra_env(),
        };
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<Event>();
        remote::install(t, self.store.clone(), p, opts, claude, tx);
        cx.spawn(async move |this, cx| {
            while let Some(first) = rx.next().await {
                let mut batch = vec![first];
                while let Ok(e) = rx.try_recv() {
                    batch.push(e);
                }
                let ok = this.update(cx, |this, cx| {
                    let Some(run) = this.run.as_mut() else { return };
                    for e in batch {
                        run.apply(e);
                    }
                    let (live, failed) = (run.live(), run.failed.is_some());
                    if run.no_linger && this.linger == Linger::Unneeded {
                        this.linger = Linger::Off;
                    }
                    // install.sh turns lingering on before it starts the
                    // service and says so only when it could not, so a
                    // machine that is live with no such note has it on.
                    if live && !run.no_linger && this.linger == Linger::Off {
                        this.linger = Linger::On;
                    }
                    if live && !failed && this.step == Step::Install {
                        this.step = Step::Link;
                    }
                    if this.details {
                        this.log_scroll.scroll_to_bottom();
                    }
                    cx.notify();
                });
                if ok.is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// kunai is there already and the person wants it as it is.
    fn use_existing(&mut self, cx: &mut Context<Self>) {
        self.run = None;
        self.step = Step::Link;
        cx.notify();
    }

    fn recheck(&mut self, cx: &mut Context<Self>) {
        let Some(t) = self.target.clone() else { return };
        self.rechecking = true;
        self.probe_with(t, cx);
        cx.notify();
    }

    fn enable_linger(&mut self, cx: &mut Context<Self>) {
        let Some(t) = self.target.clone() else { return };
        self.linger = Linger::Working;
        let store = self.store.clone();
        cx.spawn(async move |this, cx| {
            let res = on_thread(move || remote::enable_linger(&t, &store)).await;
            let _ = this.update(cx, |this, cx| {
                this.linger = match res {
                    Ok(true) => Linger::On,
                    Ok(false) => Linger::Failed("It needs sudo, and this connection has no password to give it.".into()),
                    Err(e) if e.contains("incorrect password") || e.contains("Sorry") => {
                        Linger::Failed("sudo did not take the password. It may differ from the one you signed in with.".into())
                    }
                    Err(e) if e.contains("not in the sudoers") => Linger::Failed(format!("{e}. Ask whoever runs that machine to turn it on.")),
                    Err(e) => Linger::Failed(e),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The address to register: the installer's, else what the machine says.
    fn link(&self) -> Option<String> {
        self.run.as_ref().and_then(|r| r.phone.clone()).or_else(|| self.probe.as_ref().and_then(|p| p.link()))
    }

    fn register(&mut self, cx: &mut Context<Self>) {
        let (Some(url), Some(p), Some(t)) = (self.link(), self.probe.clone(), self.target.clone()) else { return };
        if self.registering {
            return;
        }
        self.registering = true;
        self.register_error = None;
        let label = plan::machine_label(&p, &t.host);
        let hub = self.hub.clone();
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { hub.fetch::<MachineInfo>(&req::add_machine(&label, &url)) }).await;
            let _ = this.update(cx, |this, cx| this.registered(res, cx));
        })
        .detach();
        cx.notify();
    }

    fn registered(&mut self, res: anyhow::Result<MachineInfo>, cx: &mut Context<Self>) {
        self.registering = false;
        match res {
            Ok(info) => {
                (self.hooks.added)(&info, cx);
                // Setting the global again is what tells the shell to read
                // the fleet now, so the sidebar has the machine at once.
                cx.set_global(Sheet(Some(cx.entity())));
                self.step = Step::Done(Added(info));
            }
            Err(e) => self.register_error = Some(e.to_string()),
        }
        cx.notify();
    }
}

/// Runs blocking SSH work on a thread of its own. Not the shared background
/// executor: the fleet poller can hold its threads on a machine that does not
/// answer, and a connection queued behind that looks like a slow machine.
async fn on_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.await.expect("the SSH thread ended without an answer")
}

/// `~/x` to the home folder's x, for a typed key path.
fn expand_home(p: &str) -> String {
    match (p.strip_prefix("~/"), crate::userdirs::home_string()) {
        (Some(rest), Some(home)) => format!("{home}/{rest}"),
        _ => p.to_string(),
    }
}

// ---- drawing ----------------------------------------------------------------

const STEPS: [&str; 5] = ["Connect", "Check", "Install", "Link", "Done"];

fn para(s: impl Into<SharedString>) -> Div {
    let t = theme::calm();
    div().text_size(px(13.)).line_height(px(19.)).text_color(t.text2).child(s.into())
}

fn small(s: impl Into<SharedString>) -> Div {
    let t = theme::calm();
    div().text_size(px(12.)).line_height(px(17.)).text_color(t.text3).child(s.into())
}

/// A mono value in a sunken box: a fingerprint, a link, a command.
fn value_box(id: &str, text: String, copy: bool) -> impl IntoElement {
    let t = theme::calm();
    let copy_text = text.clone();
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(12.))
        .py(px(9.))
        .rounded(px(9.))
        .bg(t.sunk)
        .child(div().flex_1().min_w_0().font_family(theme::MONO).text_size(px(12.5)).line_height(px(18.)).text_color(t.text).child(text))
        .when(copy, |d| {
            d.child(
                div()
                    .id(SharedString::from(format!("copy-{id}")))
                    .flex_none()
                    .size(px(26.))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::calm().line))
                    .child(ico("copy", 15., t.text2))
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                        crate::ui::shell::toast::info(cx, "Copied", None);
                    }),
            )
        })
}

/// A check row: a mark, a name, and what was found.
fn check_row(mark: Mark, warn: bool, name: &str, detail: impl Into<SharedString>, first: bool) -> Div {
    let t = theme::calm();
    let icon = match (mark, warn) {
        (Mark::Done, _) => ico("check-circle-fill", 17., t.ok).into_any_element(),
        (Mark::Failed, _) => ico("x-fill", 15., t.del).into_any_element(),
        (_, true) => ico("warning-circle", 17., t.ask).into_any_element(),
        (Mark::Doing, _) => Spinner::new(SharedString::from(format!("chk-{name}")), t.line, t.text2).into_any_element(),
        (Mark::Waiting, _) => ico("circle", 17., t.line_strong).into_any_element(),
    };
    div()
        .flex()
        .items_start()
        .gap(px(12.))
        .px(px(14.))
        .py(px(11.))
        .when(!first, |d| d.border_t_1().border_color(t.line))
        .child(div().w(px(18.)).h(px(19.)).flex_none().flex().items_center().justify_center().child(icon))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).text_color(t.text).child(name.to_string()))
                .child(div().text_size(px(12.5)).line_height(px(18.)).text_color(if mark == Mark::Failed { t.del } else { t.text2 }).child(detail.into())),
        )
}

impl AddMachine {
    fn render_trail(&self) -> impl IntoElement {
        let t = theme::calm();
        let at = self.step.index();
        let mut row = div().flex().items_center().gap(px(6.));
        for (i, name) in STEPS.iter().enumerate() {
            if i > 0 {
                row = row.child(div().w(px(14.)).h(px(1.)).bg(if i <= at { t.text3 } else { t.line_strong }));
            }
            let (fg, weight) = if i == at { (t.text, FontWeight::SEMIBOLD) } else if i < at { (t.text2, FontWeight::MEDIUM) } else { (t.text3, FontWeight::NORMAL) };
            row = row.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .when(i < at, |d| d.child(ico("check", 12., t.ok)))
                    .child(div().text_size(px(12.)).font_weight(weight).text_color(fg).child(*name)),
            );
        }
        row
    }

    fn render_connect(&self, cx: &mut Context<Self>) -> Div {
        let t = theme::calm();
        let connecting = self.step == Step::Connecting;
        let mut body = div().flex().flex_col().gap(px(14.)).child(para(
            "kunai installs itself on another computer over SSH and comes back with its link. You need to be able to sign in to it, with a key or a password.",
        ));
        body = body.child(
            div()
                .flex()
                .gap(px(10.))
                .child(div().flex_1().child(widgets::field_label("Machine")).child(self.host.clone()))
                .child(div().w(px(84.)).child(widgets::field_label("Port")).child(self.port.clone())),
        );
        body = body.child(div().child(widgets::field_label("User")).child(self.user.clone()));
        let weak = cx.weak_entity();
        let pick = move |v: String, _: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |this, cx| {
                this.auth = if v == "password" { AuthKind::Password } else { AuthKind::Key };
                this.error = None;
                cx.notify();
            });
        };
        body = body.child(
            div()
                .child(widgets::field_label("Sign in with"))
                .child(widgets::segmented("am-auth", &[("key", "Key file"), ("password", "Password")], if self.auth == AuthKind::Key { "key" } else { "password" }, pick)),
        );
        body = match self.auth {
            AuthKind::Key => body
                .child(
                    div()
                        .id("am-key")
                        .child(widgets::field_label("Private key"))
                        .child(
                            div().flex().gap(px(8.)).child(div().flex_1().min_w_0().child(self.key_path.clone())).child(
                                button("am-choose-key", "Choose\u{2026}", Weight::Plain, !connecting, cx.listener(|this, _: &ClickEvent, _, cx| this.pick_key(cx)))
                                    .h(px(34.)),
                            ),
                        )
                        .drag_over::<ExternalPaths>(|s, _, _, _| s.opacity(0.7))
                        .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                            if let Some(p) = paths.paths().first() {
                                this.set_key(p.display().to_string(), cx);
                            }
                        })),
                )
                .child(div().child(widgets::field_label("Passphrase")).child(self.passphrase.clone())),
            AuthKind::Password => body.child(div().child(widgets::field_label("Password")).child(self.password.clone())),
        };
        if let Some(e) = &self.error {
            body = body.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(9.))
                    .rounded(px(9.))
                    .bg(gpui::rgba(0xb3452f14))
                    .child(div().mt(px(1.)).child(ico("warning-circle", 16., t.del)))
                    .child(div().flex_1().text_size(px(13.)).line_height(px(19.)).text_color(t.del).child(e.clone())),
            );
        }
        body
    }

    fn render_host_key(&self, fingerprint: &str, algorithm: &str) -> Div {
        let t = theme::calm();
        let host = self.target.as_ref().map(|t| t.host.clone()).unwrap_or_default();
        let kind = algorithm.trim_start_matches("ssh-").to_uppercase();
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(ico("shield-check", 20., t.text2))
                    .child(div().text_size(px(15.)).font_weight(FontWeight::MEDIUM).child(format!("First time connecting to {host}"))),
            )
            .child(para(
                "This app has not talked to this machine before. Its key is below; if you can, check that the machine shows the same one. Once trusted, you will not be asked again, and a different key later will be refused.",
            ))
            .child(div().child(widgets::field_label(format!("{kind} key fingerprint"))).child(value_box("fp", fingerprint.to_string(), false)))
            .child(small("On that machine, this prints it:"))
            .child(value_box("fpcmd", format!("ssh-keygen -lf /etc/ssh/ssh_host_{}_key.pub", key_file_kind(algorithm)), true))
    }

    fn render_host_changed(&self, fingerprint: &str, file: &str) -> Div {
        let t = theme::calm();
        let host = self.target.as_ref().map(|t| t.host.clone()).unwrap_or_default();
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(ico("shield-warning", 20., t.del))
                    .child(div().text_size(px(15.)).font_weight(FontWeight::MEDIUM).text_color(t.del).child(format!("{host} has a different key"))),
            )
            .child(para(
                "The key this machine presents is not the one trusted before, so nothing was sent to it. A reinstalled machine gets a new key; so does a connection something is sitting in the middle of. Only you can tell which.",
            ))
            .child(div().child(widgets::field_label("The key it shows now")).child(value_box("fp2", fingerprint.to_string(), false)))
            .child(small(format!("Trusted keys are kept in {file}. Forget the old one only if you know why it changed.")))
    }

    fn render_check(&self, cx: &mut Context<Self>) -> Div {
        let t = theme::calm();
        let Some(p) = &self.probe else { return div() };
        let target = self.target.as_ref();
        let mut rows = widgets::card();
        let sys_ok = p.supported();
        rows = rows.child(check_row(
            if sys_ok { Mark::Done } else { Mark::Failed },
            false,
            "System",
            if sys_ok { p.system_words() } else { format!("{}. kunai is published for Linux and macOS on 64-bit Intel and ARM.", p.system_words()) },
            true,
        ));
        rows = rows.child(if p.has_claude() {
            check_row(Mark::Done, false, "Claude Code", if p.claude_version.is_empty() { p.claude.clone() } else { p.claude_version.clone() }, false)
        } else {
            check_row(Mark::Waiting, true, "Claude Code", "Not installed. It is installed first, with its official installer, and signed in at the end.", false)
        });
        let ts = if p.tailnet_ready() {
            check_row(Mark::Done, false, "Tailscale", format!("Connected as {}", p.ts_dns), false)
        } else if !p.tailscale.is_empty() {
            check_row(Mark::Waiting, true, "Tailscale", "Installed but not connected. kunai joins your tailnet as a device of its own instead; you sign it in at the end.", false)
        } else {
            check_row(Mark::Waiting, true, "Tailscale", "Not installed, and not needed: kunai joins your tailnet as a device of its own. You sign it in at the end.", false)
        };
        rows = rows.child(ts);
        rows = rows.child(if !p.kunai_version.is_empty() {
            check_row(Mark::Done, false, "kunai", format!("{} is installed and running{}", p.kunai_version, p.link().map(|l| format!(" at {l}")).unwrap_or_default()), false)
        } else if p.has_kunai() {
            check_row(Mark::Waiting, true, "kunai", "Installed, but not answering. Installing again restarts it.", false)
        } else {
            check_row(Mark::Waiting, false, "kunai", "Not installed yet.", false)
        });
        if p.os == "Linux" && p.systemd {
            rows = rows.child(match p.linger.as_str() {
                "yes" => check_row(Mark::Done, false, "Keeps running after logout", "Yes, lingering is on.", false),
                _ => check_row(Mark::Waiting, true, "Keeps running after logout", "Not yet. Offered once kunai is running; it usually needs sudo.", false),
            });
        }
        let can_fetch = p.fetch || remote::local_binary(&p.platform()).is_some();
        if !can_fetch {
            rows = rows.child(check_row(Mark::Failed, false, "Downloads", "Neither curl nor wget is there, and kunai has to be downloaded. Install one of them first.", false));
        }
        if !p.bash {
            rows = rows.child(check_row(Mark::Failed, false, "bash", "kunai's installer needs bash, and this machine has none.", false));
        }
        let who = target.map(|t| format!("{}@{}", t.user, t.host)).unwrap_or_default();
        let _ = cx;
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(10.))
                    .child(div().text_size(px(15.)).font_weight(FontWeight::MEDIUM).child(plan::machine_label(p, target.map(|t| t.host.as_str()).unwrap_or(""))))
                    .child(div().font_family(theme::MONO).text_size(px(12.)).text_color(t.text3).child(who)),
            )
            .child(rows)
    }

    fn can_install(&self) -> bool {
        self.probe.as_ref().is_some_and(|p| p.supported() && p.bash && (p.fetch || remote::local_binary(&p.platform()).is_some()))
    }

    fn render_install(&self, cx: &mut Context<Self>) -> Div {
        let t = theme::calm();
        let Some(r) = &self.run else { return div() };
        let mut rows = widgets::card();
        let mut first = true;
        if let Some(m) = r.claude {
            let detail = match m {
                Mark::Done => format!("Installed: {}. Sign it in at the end.", r.claude_version),
                Mark::Failed => r.claude_error.clone().unwrap_or_default(),
                Mark::Doing => "Running its official installer (claude.ai/install.sh)".into(),
                Mark::Waiting => "First, because kunai needs it".into(),
            };
            rows = rows.child(check_row(m, false, "Installing Claude Code", detail, true));
            first = false;
        }
        for (p, m) in &r.phases {
            let detail = match (p, m) {
                (Phase::Binary, Mark::Doing) => r.fetching.clone().unwrap_or_else(|| "Finding the release for this machine".into()),
                (Phase::Binary, Mark::Done) => r.fetching.clone().map(|f| format!("{f}: done")).unwrap_or_else(|| "Done".into()),
                (Phase::Service, Mark::Doing) => {
                    if self.probe.as_ref().is_some_and(|p| p.os == "Darwin") { "A launch agent, so it starts at login".into() } else { "A user service, so it starts on its own".into() }
                }
                (_, Mark::Failed) => r.failed.clone().unwrap_or_default(),
                (_, Mark::Done) => "Done".into(),
                (_, Mark::Doing) => "Under way".into(),
                (_, Mark::Waiting) => String::new(),
            };
            rows = rows.child(check_row(*m, false, p.title(), detail, first));
            first = false;
        }
        let mut body = div().flex().flex_col().gap(px(12.)).child(rows);
        if let Some(f) = &r.failed {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(9.))
                    .bg(gpui::rgba(0xb3452f14))
                    .child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).text_color(t.del).child("The install stopped"))
                    .child(div().text_size(px(13.)).line_height(px(19.)).text_color(t.text).child(f.clone()))
                    .when(!r.fail_context.is_empty(), |d| {
                        d.child(
                            div()
                                .mt(px(4.))
                                .font_family(theme::MONO)
                                .text_size(px(11.5))
                                .line_height(px(17.))
                                .text_color(t.text2)
                                .children(r.fail_context.iter().map(|l| div().child(l.clone()))),
                        )
                    })
                    .child(small("The installer's own output is under Details. Running it again is safe: it replaces what it put there.")),
            );
        }
        body.child(self.render_details(cx))
    }

    fn render_details(&self, cx: &mut Context<Self>) -> Div {
        let t = theme::calm();
        let Some(r) = &self.run else { return div() };
        let toggle = div()
            .id("am-details")
            .flex()
            .items_center()
            .gap(px(6.))
            .cursor_pointer()
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.text2)
            .child(ico(if self.details { "caret-down" } else { "caret-right" }, 13., t.text3))
            .child(if self.details { "Hide details" } else { "Show details" })
            .child(div().font_family(theme::MONO).text_size(px(11.)).text_color(t.text3).child(format!("{} lines", r.log.len())))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.details = !this.details;
                if this.details {
                    // Once laid out: the newest lines, with the log in view.
                    let (log, body) = (this.log_scroll.clone(), this.body_scroll.clone());
                    window.on_next_frame(move |_, _| {
                        log.scroll_to_bottom();
                        body.scroll_to_bottom();
                    });
                }
                cx.notify();
            }));
        let mut out = div().flex().flex_col().gap(px(8.)).child(toggle);
        if self.details {
            let mut log = div()
                .id("am-log")
                .track_scroll(&self.log_scroll)
                .overflow_y_scroll()
                .max_h(px(200.))
                .px(px(12.))
                .py(px(10.))
                .rounded(px(9.))
                .bg(t.sunk)
                .font_family(theme::MONO)
                .text_size(px(11.5))
                .line_height(px(17.))
                .text_color(t.text2);
            if r.log.is_empty() {
                log = log.child("Nothing yet.");
            }
            for l in &r.log {
                log = log.child(div().child(l.clone()));
            }
            out = out.child(log);
        }
        out
    }

    fn render_link(&self, cx: &mut Context<Self>) -> Div {
        let t = theme::calm();
        let host = self.probe.as_ref().map(|p| plan::machine_label(p, "")).unwrap_or_default();
        let mut body = div().flex().flex_col().gap(px(12.));
        let run = self.run.as_ref();
        let link = self.link();
        let waiting_sign_in = run.is_some_and(|r| r.sign_in.is_some() && r.phone.is_none() && !r.finished);
        if let Some(url) = &link {
            body = body
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(ico("check-circle-fill", 20., t.ok))
                        .child(div().text_size(px(15.)).font_weight(FontWeight::MEDIUM).child(format!("kunai is running on {host}"))),
                )
                .child(para("This is its address for your phone and your other computers, anywhere on your tailnet."))
                .child(value_box("link", url.clone(), true));
        } else if waiting_sign_in {
            let r = run.unwrap();
            let auth = r.sign_in.clone().unwrap_or_default();
            let status = if r.certifying {
                "Signed in. Getting its HTTPS certificate, first time only, up to a minute\u{2026}"
            } else if r.signed_in {
                "Signed in. Restarting kunai once so it takes its new address\u{2026}"
            } else {
                "Waiting for you to sign in\u{2026}"
            };
            let open = auth.clone();
            body = body
                .child(div().text_size(px(15.)).font_weight(FontWeight::MEDIUM).child("Sign it in to your tailnet"))
                .child(para(format!(
                    "kunai on {host} is joining your tailnet as a device of its own, so {host} needs no Tailscale app. Open this link and sign in with your tailnet account."
                )))
                .child(
                    div().flex().gap(px(8.)).items_center().child(div().flex_1().min_w_0().child(value_box("auth", auth, true))).child(button(
                        "am-open-auth",
                        "Open",
                        Weight::Plain,
                        true,
                        move |_, _, cx| cx.open_url(&open),
                    )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(Spinner::new("am-wait", t.line, t.text2))
                        .child(div().text_size(px(12.5)).text_color(t.text2).child(status)),
                );
        } else if run.is_some_and(|r| !r.finished) {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(Spinner::new("am-wait2", t.line, t.text2))
                    .child(div().text_size(px(13.)).text_color(t.text2).child("kunai is up; waiting for its address\u{2026}")),
            );
        } else {
            let why = match run {
                Some(r) if r.local_only => "Its HTTPS certificate could not be minted, so it fell back to answering on that machine only. Turn on HTTPS Certificates in the Tailscale admin console (DNS tab), then install again.".to_string(),
                Some(r) if r.sign_in.is_some() => format!(
                    "It was not signed in to your tailnet while this waited. Sign it in from Settings > Network on {host} (open http://localhost:8443 there), or press Check again once it is."
                ),
                Some(r) => format!("The installer did not report one{}.", r.no_phone.as_ref().map(|n| format!(" ({n})")).unwrap_or_default()),
                None => "It is installed, but has no address other devices can reach. Install again so it joins your tailnet.".into(),
            };
            body = body
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(ico("warning-circle", 20., t.ask))
                        .child(div().text_size(px(15.)).font_weight(FontWeight::MEDIUM).child(format!("kunai is on {host}, with no link yet"))),
                )
                .child(para(why));
        }
        // Lingering, on Linux, once there is something to keep running.
        if self.linger != Linger::Unneeded {
            let user = self.target.as_ref().map(|t| t.user.clone()).unwrap_or_default();
            let has_pw = self.target.as_ref().is_some_and(|t| t.password().is_some());
            let (mark, detail) = match &self.linger {
                Linger::On => (Mark::Done, "On. kunai keeps running when you log out of that machine.".to_string()),
                Linger::Working => (Mark::Doing, "Turning it on\u{2026}".to_string()),
                Linger::Failed(e) => (Mark::Failed, e.clone()),
                _ => (Mark::Waiting, "Off. Linux stops your own services when you log out, unless lingering is on for your user, and turning it on usually needs sudo.".to_string()),
            };
            let mut card = widgets::card().child(check_row(mark, mark == Mark::Waiting, "Keep it running after you log out", detail, true));
            if matches!(self.linger, Linger::Off | Linger::Failed(_)) {
                let mut actions = div().flex().flex_col().gap(px(8.)).px(px(14.)).pb(px(12.)).pl(px(44.));
                if has_pw {
                    actions = actions.child(div().flex().child(button(
                        "am-linger",
                        if matches!(self.linger, Linger::Failed(_)) { "Try again with sudo" } else { "Turn on with sudo" },
                        Weight::Plain,
                        true,
                        cx.listener(|this, _: &ClickEvent, _, cx| this.enable_linger(cx)),
                    )));
                    actions = actions.child(small("Uses the password you signed in with, sent to sudo on that machine and nowhere else."));
                } else {
                    actions = actions.child(small("This connection used a key, so there is no password to give sudo. Run this on that machine:"));
                    actions = actions.child(value_box("linger-cmd", plan::linger_hint(&user), true));
                }
                card = card.child(actions);
            }
            body = body.child(card);
        }
        if let Some(e) = &self.register_error {
            body = body.child(widgets::bad_text(format!("Could not add it to your machines: {e}")));
        }
        if self.run.is_some() {
            body = body.child(self.render_details(cx));
        }
        body
    }

    fn render_done(&self, info: &MachineInfo) -> Div {
        let t = theme::calm();
        let fresh_claude = self.run.as_ref().is_some_and(|r| r.claude == Some(Mark::Done));
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(ico("check-circle-fill", 22., t.ok))
                    .child(div().font_family(theme::SERIF).text_size(px(22.)).child(format!("{} is one of your machines", info.label))),
            )
            .child(para("It is in the machine list and the sidebar now, and new sessions can start there."))
            .child(value_box("done-url", info.url.clone(), true))
            .child(para(if fresh_claude {
                "Claude Code was just installed there and is not signed in yet. Add a Claude account on it to start sessions: you sign in here, in your own browser."
            } else {
                "To start sessions there, it needs a Claude account signed in. If it has one already, you are done."
            }))
    }

    fn footer(&mut self, cx: &mut Context<Self>) -> (Option<SharedString>, Vec<AnyElement>) {
        let close = |label: &'static str, cx: &mut Context<Self>| {
            button("am-close", label, Weight::Ghost, true, cx.listener(|this, _: &ClickEvent, _, cx| this.dismiss(cx))).into_any_element()
        };
        let back = |cx: &mut Context<Self>| {
            button(
                "am-back",
                "Back",
                Weight::Ghost,
                true,
                cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.step = Step::Connect;
                    this.host.update(cx, |i, cx| i.focus(window, cx));
                    cx.notify();
                }),
            )
            .into_any_element()
        };
        match self.step.clone() {
            Step::Connect | Step::Connecting => {
                let busy = self.step == Step::Connecting;
                let host = self.text(&self.host, cx);
                (
                    Some("Used for this install only. Nothing you type here is saved.".into()),
                    vec![
                        close("Cancel", cx),
                        button(
                            "am-connect",
                            if busy { format!("Connecting to {host}\u{2026}") } else { "Connect".into() },
                            Weight::Solid,
                            !busy,
                            cx.listener(|this, _: &ClickEvent, _, cx| this.connect(cx)),
                        )
                        .into_any_element(),
                    ],
                )
            }
            Step::HostKey { key, .. } => (
                None,
                vec![
                    back(cx),
                    button("am-trust", "Trust and continue", Weight::Solid, true, cx.listener(move |this, _: &ClickEvent, _, cx| this.trust(key.clone(), cx)))
                        .into_any_element(),
                ],
            ),
            Step::HostChanged { .. } => (
                None,
                vec![
                    back(cx),
                    button("am-forget", "Forget the old key", Weight::Danger, true, cx.listener(|this, _: &ClickEvent, _, cx| this.forget_key(cx))).into_any_element(),
                ],
            ),
            Step::Check => {
                let p = self.probe.clone().unwrap_or_default();
                let ok = self.can_install();
                let what = if p.has_claude() { "Install kunai" } else { "Install Claude Code and kunai" };
                let mut b = vec![back(cx)];
                if p.has_kunai() {
                    b.push(button("am-upgrade", "Install again", Weight::Plain, ok, cx.listener(|this, _: &ClickEvent, _, cx| this.install(cx))).into_any_element());
                    b.push(button("am-use", "Use it as it is", Weight::Solid, true, cx.listener(|this, _: &ClickEvent, _, cx| this.use_existing(cx))).into_any_element());
                } else {
                    b.push(button("am-install", what, Weight::Solid, ok, cx.listener(|this, _: &ClickEvent, _, cx| this.install(cx))).into_any_element());
                }
                let note = if p.has_kunai() { "Installing again updates it to the latest release and keeps its data." } else { "Takes a minute or two. You can watch every step." };
                (Some(note.into()), b)
            }
            Step::Install => {
                let r = self.run.as_ref();
                let failed = r.is_some_and(|r| r.failed.is_some());
                let finished = r.is_some_and(|r| r.finished);
                if failed && finished {
                    (
                        None,
                        vec![
                            close("Close", cx),
                            button("am-retry", "Try again", Weight::Solid, true, cx.listener(|this, _: &ClickEvent, _, cx| this.install(cx))).into_any_element(),
                        ],
                    )
                } else {
                    (Some("It carries on over there if you close the app.".into()), vec![button("am-wait", "Installing\u{2026}", Weight::Solid, false, |_, _, _| {}).into_any_element()])
                }
            }
            Step::Link => {
                let has = self.link().is_some();
                let finished = self.run.as_ref().is_none_or(|r| r.finished);
                let mut b = vec![close("Close", cx)];
                if !has && finished {
                    b.push(
                        button(
                            "am-recheck",
                            if self.rechecking { "Checking\u{2026}" } else { "Check again" },
                            Weight::Plain,
                            !self.rechecking,
                            cx.listener(|this, _: &ClickEvent, _, cx| this.recheck(cx)),
                        )
                        .into_any_element(),
                    );
                    if self.run.is_none() || self.run.as_ref().is_some_and(|r| r.local_only) {
                        b.push(button("am-reinstall", "Install again", Weight::Plain, self.can_install(), cx.listener(|this, _: &ClickEvent, _, cx| this.install(cx))).into_any_element());
                    }
                }
                b.push(
                    button(
                        "am-register",
                        if self.registering { "Adding\u{2026}" } else { "Add to my machines" },
                        Weight::Solid,
                        has && !self.registering,
                        cx.listener(|this, _: &ClickEvent, _, cx| this.register(cx)),
                    )
                    .into_any_element(),
                );
                (None, b)
            }
            Step::Done(Added(info)) => {
                let hook = self.hooks.add_account.clone();
                (
                    None,
                    vec![
                        close("Close", cx),
                        button("am-account", "Add a Claude account", Weight::Solid, true, move |_, _, cx| {
                            crate::ui::addmachine::close(cx);
                            hook(&info, cx);
                        })
                        .into_any_element(),
                    ],
                )
            }
        }
    }
}

fn key_file_kind(algorithm: &str) -> &'static str {
    if algorithm.contains("ed25519") {
        "ed25519"
    } else if algorithm.contains("ecdsa") {
        "ecdsa"
    } else {
        "rsa"
    }
}

impl Render for AddMachine {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let body = match self.step.clone() {
            Step::Connect | Step::Connecting => self.render_connect(cx),
            Step::HostKey { fingerprint, algorithm, .. } => self.render_host_key(&fingerprint, &algorithm),
            Step::HostChanged { fingerprint, file } => self.render_host_changed(&fingerprint, &file),
            Step::Check => self.render_check(cx),
            Step::Install => self.render_install(cx),
            Step::Link => self.render_link(cx),
            Step::Done(Added(info)) => self.render_done(&info),
        };
        let (note, buttons) = self.footer(cx);
        let closable = !self.run.as_ref().is_some_and(|r| !r.finished && !r.live());
        div()
            .id("add-machine")
            .key_context("AddMachine")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &crate::app::Dismiss, _, cx| this.dismiss(cx)))
            .occlude()
            .w(px(580.))
            .max_h(px(700.))
            .flex()
            .flex_col()
            .rounded(px(14.))
            .bg(t.box_bg)
            .border_1()
            .border_color(t.line)
            .shadow_lg()
            .text_color(t.text)
            .font_family(theme::SANS)
            .child(
                div()
                    .flex_none()
                    .px(px(22.))
                    .pt(px(18.))
                    .pb(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .border_b_1()
                    .border_color(t.line)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(ico("hard-drives", 18., t.text2))
                            .child(div().flex_1().text_size(px(16.)).font_weight(FontWeight::MEDIUM).child("Add a machine"))
                            .when(closable, |d| {
                                d.child(
                                    div()
                                        .id("am-x")
                                        .size(px(26.))
                                        .rounded(px(7.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(theme::calm().sunk))
                                        .child(ico("x", 15., t.text3))
                                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.dismiss(cx))),
                                )
                            }),
                    )
                    .child(self.render_trail()),
            )
            .child(div().id("am-body").track_scroll(&self.body_scroll).flex_1().min_h_0().overflow_y_scroll().px(px(22.)).py(px(18.)).child(body))
            .child(
                div()
                    .flex_none()
                    .px(px(22.))
                    .py(px(14.))
                    .border_t_1()
                    .border_color(t.line)
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().children(note.map(|n| small(n))))
                    .children(buttons),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_follows_the_installer() {
        let mut r = Run::new(true, false);
        assert_eq!(r.phases.len(), 4);
        r.apply(Event::ClaudeStarted);
        assert_eq!(r.claude, Some(Mark::Doing));
        r.apply(Event::ClaudeDone(Ok("2.1.330 (Claude Code)".into())));
        r.apply(Event::KunaiStarted);
        assert_eq!(r.phases[0].1, Mark::Doing);
        r.apply(Event::Said(Said::Done(Phase::Prerequisites)));
        assert_eq!(r.phases[0].1, Mark::Done);
        assert_eq!(r.phases[1].1, Mark::Doing);
        for p in [Phase::Binary, Phase::Service, Phase::Live] {
            r.apply(Event::Said(Said::Done(p)));
        }
        assert!(r.live());
        r.apply(Event::Said(Said::SignIn("https://login.tailscale.com/a/x".into())));
        r.apply(Event::Said(Said::Phone("https://kunai-box.t.ts.net".into())));
        r.apply(Event::Finished(Ok(Some(0))));
        assert!(r.failed.is_none());
        assert_eq!(r.phone.as_deref(), Some("https://kunai-box.t.ts.net"));
    }

    #[test]
    fn a_failure_marks_the_step_it_stopped_on() {
        let mut r = Run::new(false, true);
        r.apply(Event::KunaiStarted);
        for p in [Phase::Prerequisites, Phase::Binary, Phase::Certificate] {
            r.apply(Event::Said(Said::Done(p)));
        }
        r.apply(Event::Line("  \u{25b8} certificate ━━━━ 60%".into()));
        r.apply(Event::Line("kunai: bind: address already in use".into()));
        r.apply(Event::Said(Said::Failed("service failed to start (see log above)".into())));
        r.apply(Event::Finished(Ok(Some(1))));
        // "see log above" names a terminal the reader does not have; the
        // lines it means are carried with it instead.
        assert_eq!(r.failed.as_deref(), Some("service failed to start"));
        assert_eq!(r.fail_context, vec!["kunai: bind: address already in use".to_string()]);
        assert!(r.phases.iter().any(|(p, m)| *p == Phase::Service && *m == Mark::Failed));
    }

    #[test]
    fn a_silent_nonzero_exit_still_says_something() {
        let mut r = Run::new(false, false);
        r.apply(Event::KunaiStarted);
        r.apply(Event::Finished(Ok(Some(2))));
        assert!(r.failed.as_deref().unwrap().contains("exit 2"));
    }

    #[test]
    fn a_certificate_that_would_not_mint_drops_its_step() {
        let mut r = Run::new(false, true);
        r.apply(Event::KunaiStarted);
        r.apply(Event::Said(Said::LocalOnly));
        assert!(!r.phases.iter().any(|(p, _)| *p == Phase::Certificate));
    }

    #[test]
    fn claude_failing_stops_the_run() {
        let mut r = Run::new(true, false);
        r.apply(Event::ClaudeStarted);
        r.apply(Event::ClaudeDone(Err("no network".into())));
        assert!(r.finished);
        assert!(r.failed.as_deref().unwrap().contains("no network"));
    }

    #[test]
    fn home_is_expanded_in_a_typed_key_path() {
        let home = crate::userdirs::home_string().unwrap();
        assert_eq!(expand_home("~/.ssh/id"), format!("{home}/.ssh/id"));
        assert_eq!(expand_home("/k"), "/k");
    }
}
