// The work, in order: Claude Code (asked about first, since kunai's
// installer refuses without it), kunai, signing in to Claude there, and
// linking it here. `proceed` is the one place that decides what happens
// next; every step calls it when it lands.

use super::connect::on_thread;
use super::model::{ClaudeCode, Kunai, Link, Linger, Run, SignIn};
use super::{AddMachine, Stage};
use crate::api::settings::{Api, MachineInfo, req};
use crate::remote::plan::{self, InstallOptions};
use crate::remote::{self, Event};
use futures::StreamExt;
use gpui::{AppContext as _, Context};

impl AddMachine {
    /// Why this machine cannot take kunai at all, if it cannot.
    pub(super) fn unsupported(&self) -> Option<String> {
        let p = self.probe.as_ref()?;
        if !p.supported() {
            return Some("kunai is published for Linux and macOS on 64-bit Intel and ARM.".into());
        }
        if !p.bash {
            return Some("kunai's installer needs bash, and this machine has none.".into());
        }
        if !p.fetch && remote::local_binary(&p.platform()).is_none() {
            return Some("Neither curl nor wget is there, and kunai has to be downloaded. Install one of them first.".into());
        }
        None
    }

    /// The address the new machine's kunai answers on: the installer's,
    /// else what the machine says.
    pub(super) fn link(&self) -> Option<String> {
        self.run.as_ref().and_then(|r| r.phone.clone()).or_else(|| self.probe.as_ref().and_then(|p| p.link()))
    }

    /// Takes the next step, or waits on the one that needs an answer.
    pub(super) fn proceed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.stage != Stage::Work {
            return;
        }
        if self.unsupported().is_some() {
            return self.surface(cx);
        }
        match self.claude {
            ClaudeCode::Present | ClaudeCode::Installed(_) => {}
            ClaudeCode::Installing | ClaudeCode::Unknown => return,
            ClaudeCode::Missing | ClaudeCode::Failed { .. } | ClaudeCode::Skipped => return self.surface(cx),
        }
        match &self.kunai {
            Kunai::Waiting => {
                let p = self.probe.clone().unwrap_or_default();
                if !p.kunai_version.is_empty() && p.link().is_some() {
                    self.kunai = Kunai::Existing(p.kunai_version.clone());
                    return self.surface(cx);
                }
                return self.install_kunai(cx);
            }
            Kunai::Existing(_) => return self.surface(cx),
            Kunai::Installing => {
                let Some(r) = &self.run else { return };
                if r.failed.is_some() || (r.finished && self.link().is_none()) {
                    return self.surface(cx);
                }
                if !(r.live() && self.link().is_some()) {
                    return;
                }
            }
            Kunai::Kept => {}
        }
        match &self.account {
            SignIn::Unknown => return self.check_accounts(cx),
            SignIn::Checking | SignIn::Starting | SignIn::Waiting | SignIn::Finishing => return,
            SignIn::Ready | SignIn::Failed(_) => return self.surface(cx),
            SignIn::Unneeded | SignIn::Done | SignIn::Later => {}
        }
        match self.register {
            Link::Waiting => self.register(cx),
            Link::Doing => {}
            Link::Failed(_) => self.surface(cx),
            Link::Done => {
                self.stage = Stage::Done;
                self.surface(cx);
            }
        }
    }

    pub(super) fn install_claude(&mut self, cx: &mut Context<Self>) {
        let (Some(t), Some(p)) = (self.target.clone(), self.probe.clone()) else { return };
        self.claude = ClaudeCode::Installing;
        let store = self.store.clone();
        let epoch = self.epoch;
        cx.spawn(async move |this, cx| {
            let res = on_thread(move || remote::claude::install(&t, &store, &p.os)).await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                this.claude = match res {
                    Ok(v) => ClaudeCode::Installed(v),
                    Err((why, tail)) => ClaudeCode::Failed { why, tail },
                };
                this.proceed(cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn skip_claude(&mut self, cx: &mut Context<Self>) {
        self.claude = ClaudeCode::Skipped;
        cx.notify();
    }

    /// kunai is already running there and is kept as it is.
    pub(super) fn keep_kunai(&mut self, cx: &mut Context<Self>) {
        self.kunai = Kunai::Kept;
        self.proceed(cx);
    }

    /// Runs kunai's installer, reading its output into the checklist.
    pub(super) fn install_kunai(&mut self, cx: &mut Context<Self>) {
        let (Some(t), Some(p)) = (self.target.clone(), self.probe.clone()) else { return };
        self.run = Some(Run::new(p.tailnet_ready()));
        self.kunai = Kunai::Installing;
        let opts = InstallOptions {
            nightly: self.hub_stats.as_ref().is_some_and(|s| s.channel == "nightly"),
            hub_url: self.hub_url.clone(),
            upload_binary: remote::local_binary(&p.platform()).is_some(),
            extra: plan::extra_env(),
        };
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<Event>();
        remote::install(t, self.store.clone(), p, opts, tx);
        let epoch = self.epoch;
        cx.spawn(async move |this, cx| {
            while let Some(first) = rx.next().await {
                let mut batch = vec![first];
                while let Ok(e) = rx.try_recv() {
                    batch.push(e);
                }
                let ok = this.update(cx, |this, cx| {
                    if this.epoch != epoch {
                        return false;
                    }
                    let Some(run) = this.run.as_mut() else { return false };
                    for e in batch {
                        run.apply(e);
                    }
                    let live = run.live();
                    if run.no_linger && this.linger == Linger::Unneeded {
                        this.linger = Linger::Off;
                    }
                    // install.sh turns lingering on before it starts the
                    // service and says so only when it could not, so a
                    // machine that is live with no such note has it on.
                    if live && !run.no_linger && this.linger == Linger::Off {
                        this.linger = Linger::On;
                    }
                    this.proceed(cx);
                    true
                });
                if !matches!(ok, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// Looks at the machine again, for an address that has since turned up.
    pub(super) fn recheck(&mut self, cx: &mut Context<Self>) {
        let Some(t) = self.target.clone() else { return };
        self.rechecking = true;
        self.probe_with(t, cx);
        cx.notify();
    }

    pub(super) fn enable_linger(&mut self, cx: &mut Context<Self>) {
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

    /// Adds the machine to this app's machines ("Link it here").
    pub(super) fn register(&mut self, cx: &mut Context<Self>) {
        let (Some(url), Some(p), Some(t)) = (self.link(), self.probe.clone(), self.target.clone()) else { return };
        self.register = Link::Doing;
        let label = plan::machine_label(&p, &t.host);
        let hub = self.hub.clone();
        let epoch = self.epoch;
        cx.spawn(async move |this, cx| {
            let res = cx.background_spawn(async move { hub.fetch::<MachineInfo>(&req::add_machine(&label, &url)) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                match res {
                    Ok(info) => {
                        (this.hooks.added)(&info, cx);
                        if cx.try_global::<super::Sheet>().is_some_and(|s| s.hidden) {
                            crate::ui::shell::toast::success(cx, format!("{} is in", info.label), Some("It is in your sidebar now.".into()));
                        }
                        this.added = Some(info);
                        this.register = Link::Done;
                        // Setting the global again tells the shell to read
                        // the fleet now, so the sidebar has it at once.
                        let hidden = cx.try_global::<super::Sheet>().is_some_and(|s| s.hidden);
                        let view = Some(cx.entity());
                        cx.set_global(super::Sheet { view, hidden });
                    }
                    Err(e) => this.register = Link::Failed(format!("This app's server would not add it: {e}")),
                }
                this.proceed(cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// The new machine's own kunai, for its accounts.
    pub(super) fn peer(&mut self) -> Option<Api> {
        if self.peer.is_none() {
            self.peer = self.link().map(|l| Api::new(&l));
        }
        self.peer.clone()
    }
}
