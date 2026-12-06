// Reaching the machine: the address and options read into a target, the
// probe, the first-use host key, and the key file picked or dropped.

use super::model::{self, ClaudeCode, Kunai, Link, Linger, SignIn};
use super::{AddMachine, AuthKind, Stage};
use crate::remote::plan::Probe;
use crate::remote::ssh::{Auth, ConnectError, Target};
use crate::remote::{self};
use gpui::{App, Context, PathPromptOptions};
use std::path::PathBuf;

/// Runs blocking SSH work on a thread of its own. Not the shared background
/// executor: the fleet poller can hold its threads on a machine that does not
/// answer, and a connection queued behind that looks like a slow machine.
pub(super) async fn on_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.await.expect("the SSH thread ended without an answer")
}

/// `~/x` to the home folder's x, for a typed key path.
pub(super) fn expand_home(p: &str) -> String {
    match (p.strip_prefix("~/"), crate::userdirs::home_string()) {
        (Some(rest), Some(home)) => format!("{home}/{rest}"),
        _ => p.to_string(),
    }
}

impl AddMachine {
    /// The target the form describes, or what is missing from it.
    pub(super) fn target_from_form(&self, cx: &App) -> Result<Target, String> {
        let a = model::parse_address(self.addr.read(cx).text())?;
        let port = match a.port {
            Some(p) => p,
            None => match self.text(&self.port, cx) {
                p if p.is_empty() => 22,
                p => p.parse::<u16>().ok().filter(|p| *p > 0).ok_or("The port is a number from 1 to 65535.")?,
            },
        };
        let user = a.user.or_else(|| std::env::var("USER").ok()).or_else(|| std::env::var("USERNAME").ok()).unwrap_or_default();
        if user.is_empty() {
            return Err("Type the user to sign in as, before an @.".into());
        }
        // After my keys were refused, the note asks for a password or a key
        // file; whichever was given is used.
        let auth = match (self.stage == Stage::NoKey, self.auth) {
            (true, _) => match (&self.key_file, self.password.read(cx).text()) {
                (Some(path), _) => Auth::Key { path: path.clone(), passphrase: self.passphrase.read(cx).text().to_string() },
                (None, pw) if !pw.is_empty() => Auth::Password(pw.to_string()),
                _ => return Err("Type its password, or drop in the key file it expects.".into()),
            },
            (false, AuthKind::Mine) => Auth::Mine,
            (false, AuthKind::File) => match &self.key_file {
                Some(path) => Auth::Key { path: path.clone(), passphrase: self.passphrase.read(cx).text().to_string() },
                None => return Err("Choose the private key file you sign in with, or drop it here.".into()),
            },
            (false, AuthKind::Password) => match self.password.read(cx).text() {
                "" => return Err("Type the password.".into()),
                pw => Auth::Password(pw.to_string()),
            },
        };
        Ok(Target { host: a.host, port, user, auth })
    }

    pub(super) fn connect(&mut self, cx: &mut Context<Self>) {
        if self.stage == Stage::Connecting {
            return;
        }
        let t = match self.target_from_form(cx) {
            Ok(t) => t,
            Err(e) => {
                self.error = Some(e);
                return cx.notify();
            }
        };
        self.error = None;
        // A refusal goes back to the form it came from: the note keeps
        // asking for a password or a key once my keys were refused.
        self.no_key = self.stage == Stage::NoKey;
        self.stage = Stage::Connecting;
        self.probe_with(t, cx);
        cx.notify();
    }

    pub(super) fn probe_with(&mut self, t: Target, cx: &mut Context<Self>) {
        let store = self.store.clone();
        let epoch = self.epoch;
        cx.spawn(async move |this, cx| {
            let t2 = t.clone();
            let res = on_thread(move || remote::probe(&t2, &store)).await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                this.rechecking = false;
                let working = this.stage == Stage::Work;
                match res {
                    Ok(p) if working => this.rechecked(p, cx),
                    Ok(p) => this.reached(p, t, cx),
                    Err(ConnectError::UnknownHost { key, fingerprint, algorithm }) => {
                        this.target = Some(t);
                        this.stage = Stage::HostKey { key, fingerprint, algorithm };
                    }
                    Err(ConnectError::HostKeyChanged { fingerprint, file }) => {
                        this.target = Some(t);
                        this.stage = Stage::HostChanged { fingerprint, file };
                    }
                    Err(e) if working => crate::ui::shell::toast::error(cx, "Could not reach the machine", Some(e.to_string())),
                    Err(ConnectError::NoKeyWorked(_)) => {
                        this.target = Some(t);
                        this.stage = Stage::NoKey;
                        this.error = None;
                    }
                    Err(e) => {
                        this.stage = if this.no_key { Stage::NoKey } else { Stage::Where };
                        this.error = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Connected and looked around: the work starts.
    fn reached(&mut self, p: Probe, t: Target, cx: &mut Context<Self>) {
        self.linger = if p.needs_linger() { Linger::Off } else { Linger::Unneeded };
        self.claude = if p.has_claude() { ClaudeCode::Present } else { ClaudeCode::Missing };
        self.kunai = Kunai::Waiting;
        self.run = None;
        self.account = SignIn::Unknown;
        self.register = Link::Waiting;
        self.probe = Some(p);
        self.target = Some(t);
        self.stage = Stage::Work;
        self.proceed(cx);
    }

    /// Looked again (Check again): an address that has turned up is taken.
    fn rechecked(&mut self, p: Probe, cx: &mut Context<Self>) {
        if let (Some(link), Some(run)) = (p.link(), self.run.as_mut())
            && run.phone.is_none()
        {
            run.phone = Some(link);
            run.failed = None;
        }
        self.probe = Some(p);
        self.proceed(cx);
    }

    pub(super) fn trust(&mut self, key: String, cx: &mut Context<Self>) {
        let Some(t) = self.target.clone() else { return };
        if let Err(e) = remote::trust(&self.store, &t, &key) {
            self.stage = if self.no_key { Stage::NoKey } else { Stage::Where };
            self.error = Some(format!("Could not save the machine's key: {e}"));
            return cx.notify();
        }
        self.stage = Stage::Connecting;
        self.probe_with(t, cx);
        cx.notify();
    }

    pub(super) fn forget_key(&mut self, cx: &mut Context<Self>) {
        let Some(t) = self.target.clone() else { return };
        if let Err(e) = self.store.forget(&t.host_id()) {
            crate::ui::shell::toast::error(cx, "Could not forget the old key", Some(e.to_string()));
            return;
        }
        self.stage = Stage::Connecting;
        self.probe_with(t, cx);
        cx.notify();
    }

    pub(super) fn pick_key(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Use this key".into()) });
        cx.spawn(async move |this, cx| {
            let res = rx.await;
            let _ = this.update(cx, |this, cx| match res {
                Ok(Ok(Some(paths))) => {
                    if let Some(p) = paths.first() {
                        this.set_key(p.clone(), cx);
                    }
                }
                Ok(Ok(None)) | Err(_) => {}
                Ok(Err(e)) => crate::ui::shell::toast::error(cx, "Could not open the file picker", Some(format!("{e:#}. Drop the key file on this window instead."))),
            });
        })
        .detach();
    }

    /// A key file, picked or dropped: it is what signs in from now on.
    pub(super) fn set_key(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if !matches!(self.stage, Stage::Where | Stage::NoKey) {
            return;
        }
        let path = PathBuf::from(expand_home(&path.display().to_string()));
        self.key_file = Some(path);
        if self.stage == Stage::Where {
            self.auth = AuthKind::File;
            self.options_open = true;
        }
        self.error = None;
        cx.notify();
    }

    pub(super) fn remove_key(&mut self, cx: &mut Context<Self>) {
        self.key_file = None;
        cx.notify();
    }

    /// Whether the key file, if any, looks like it needs a passphrase, so the
    /// row only shows when it applies.
    pub(super) fn key_needs_passphrase(&self) -> bool {
        let Some(p) = &self.key_file else { return false };
        match std::fs::read_to_string(p) {
            Ok(text) => russh::keys::decode_secret_key(&text, None).is_err() && !text.starts_with("ssh-") && !text.contains("PUBLIC KEY"),
            // Unreadable: say so on Connect, not by hiding a field.
            Err(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_is_expanded_in_a_typed_key_path() {
        let home = crate::userdirs::home_string().unwrap();
        assert_eq!(expand_home("~/.ssh/id"), format!("{home}/.ssh/id"));
        assert_eq!(expand_home("/k"), "/k");
    }
}
