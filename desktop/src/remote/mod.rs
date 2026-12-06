// Installing kunai on another machine over SSH, for "Add a machine".
//
//   ssh.rs          one connection: host key check, sign-in, run a command
//   known_hosts.rs  the host keys this app has been told to trust
//   plan.rs         the commands, and reading what they print (pure, tested)
//   claude.rs       Claude Code, installed with Anthropic's own installer
//
// Everything here blocks and runs on a thread of its own; the sheet
// (ui/addmachine) only sees the events it sends.

pub mod claude;
pub mod known_hosts;
pub mod plan;
pub mod ssh;

use futures::channel::mpsc::UnboundedSender;
use known_hosts::KnownHosts;
use plan::{InstallOptions, Lines, Probe, Said};
use ssh::{ConnectError, Session, Target};

/// Connects and looks at the machine.
pub fn probe(t: &Target, store: &KnownHosts) -> Result<Probe, ConnectError> {
    let s = Session::connect(t, store)?;
    let out = s
        .run(&plan::probe_command(&plan::extra_env()), Some(plan::PROBE.as_bytes()))
        .map_err(|e| ConnectError::Unreachable(format!("Connected, but could not look around: {e}")))?;
    Ok(Probe::parse(&out.text))
}

/// Trusts the key a first connection showed, so the next one goes through.
pub fn trust(store: &KnownHosts, t: &Target, key: &str) -> anyhow::Result<()> {
    let k = russh::keys::PublicKey::from_openssh(key)?;
    store.trust(&t.host_id(), &k)?;
    Ok(())
}

/// What the install thread reports.
#[derive(Debug)]
pub enum Event {
    /// kunai's installer started.
    KunaiStarted,
    /// A line of output, for the details log.
    Line(String),
    /// Something the installer said that moves the sheet along.
    Said(Said),
    /// The installer ended: its exit status, or why it could not be run.
    Finished(Result<Option<u32>, String>),
}

/// A kunai binary to copy over instead of downloading one, from
/// KUNAI_DESKTOP_INSTALL_BINARY: a file, or a folder of `kunai-<platform>`
/// files. For a machine with no way out to the internet, and for testing
/// against a stand-in machine with a kunai built from this checkout.
pub fn local_binary(platform: &str) -> Option<Vec<u8>> {
    let p = std::path::PathBuf::from(std::env::var_os("KUNAI_DESKTOP_INSTALL_BINARY")?);
    let file = if p.is_dir() { p.join(format!("kunai-{platform}")) } else { p };
    std::fs::read(file).ok()
}

/// Runs kunai's installer on its own thread, every line of output sent as it
/// arrives. Claude Code is there first: install.sh refuses without it.
pub fn install(t: Target, store: KnownHosts, probe: Probe, mut opts: InstallOptions, tx: UnboundedSender<Event>) {
    std::thread::spawn(move || {
        let send = |e: Event| {
            let _ = tx.unbounded_send(e);
        };
        let s = match Session::connect(&t, &store) {
            Ok(s) => s,
            Err(e) => return send(Event::Finished(Err(e.to_string()))),
        };
        let stream = |cmd: &str, stdin: Option<&[u8]>, read: bool| -> anyhow::Result<Option<u32>> {
            let mut lines = Lines::default();
            let code = s.stream(cmd, stdin, |d| {
                for l in lines.push(d) {
                    if read && let Some(said) = plan::read_line(&l) {
                        send(Event::Said(said));
                    }
                    send(Event::Line(plan::strip_ansi(&l)));
                }
            })?;
            if let Some(l) = lines.finish() {
                if read && let Some(said) = plan::read_line(&l) {
                    send(Event::Said(said));
                }
                send(Event::Line(plan::strip_ansi(&l)));
            }
            Ok(code)
        };
        send(Event::KunaiStarted);
        let staged = s.run(&plan::stage_command(), Some(plan::INSTALL_SH.as_bytes()));
        if let Err(e) = staged.as_ref().map_err(|e| e.to_string()).and_then(|o| if o.code == Some(0) { Ok(()) } else { Err(o.text.clone()) }) {
            return send(Event::Finished(Err(format!("Could not copy the installer over: {e}"))));
        }
        if opts.upload_binary
            && let Some(bin) = local_binary(&probe.platform())
        {
            send(Event::Said(Said::Fetching("Copying a build from this computer".into())));
            send(Event::Line(format!("copying a local kunai build ({} MB) ...", bin.len() / 1_000_000)));
            match s.run(&plan::upload_command(&probe.platform()), Some(&bin)) {
                Ok(o) if o.code == Some(0) => {}
                Ok(o) => return send(Event::Finished(Err(format!("Could not copy kunai over: {}", o.text.trim())))),
                Err(e) => return send(Event::Finished(Err(format!("Could not copy kunai over: {e}")))),
            }
        } else {
            opts.upload_binary = false;
        }
        let res = stream(&plan::install_command(&opts), None, true);
        send(Event::Finished(res.map_err(|e| e.to_string())));
    });
}

/// Turns lingering on: first as the user, then with sudo if we have the
/// password. Ok(true) when it is on afterwards.
pub fn enable_linger(t: &Target, store: &KnownHosts) -> Result<bool, String> {
    let s = Session::connect(t, store).map_err(|e| e.to_string())?;
    let first = s.run(&plan::linger_command(), None).map_err(|e| e.to_string())?;
    if first.text.trim() == "yes" {
        return Ok(true);
    }
    let Some(pw) = t.password() else { return Ok(false) };
    let input = format!("{pw}\n");
    let out = s.run(&plan::linger_sudo_command(), Some(input.as_bytes())).map_err(|e| e.to_string())?;
    if out.text.lines().last().map(str::trim) == Some("yes") {
        return Ok(true);
    }
    let why = out.text.lines().find(|l| !l.trim().is_empty()).unwrap_or("sudo refused").trim().to_string();
    Err(why)
}

/// Against a stand-in SSH server (KUNAI_SSH_RIG=host:port, with
/// KUNAI_SSH_RIG_KEY a key it accepts and KUNAI_SSH_RIG_PASSWORD its
/// password); skipped without one, since it needs a machine to talk to.
#[cfg(test)]
mod standin {
    use super::*;
    use ssh::Auth;

    fn server() -> Option<(String, u16)> {
        let v = std::env::var("KUNAI_SSH_RIG").ok()?;
        let (h, p) = v.rsplit_once(':')?;
        Some((h.to_string(), p.parse().ok()?))
    }

    #[test]
    fn first_use_password_key_and_wrong_password() {
        let Some((host, port)) = server() else { return };
        let dir = std::env::temp_dir().join(format!("kunai-standin-{}", std::process::id()));
        let store = KnownHosts::new(dir.join("known_hosts"));
        let pw = std::env::var("KUNAI_SSH_RIG_PASSWORD").unwrap();
        let t = Target { host: host.clone(), port, user: "tsdev".into(), auth: Auth::Password(pw.clone()) };
        let Err(ConnectError::UnknownHost { key, fingerprint, .. }) = probe(&t, &store) else { panic!("expected an unknown host") };
        assert!(fingerprint.starts_with("SHA256:"));
        trust(&store, &t, &key).unwrap();
        let p = probe(&t, &store).unwrap();
        assert_eq!(p.os, "Linux");
        assert!(p.has_claude(), "{p:?}");
        assert!(p.tailnet_ready(), "{p:?}");
        let bad = Target { auth: Auth::Password("nope".into()), ..t.clone() };
        let Err(ConnectError::Rejected(msg)) = probe(&bad, &store) else { panic!("expected a refusal") };
        assert!(msg.contains("password"), "{msg}");
        let key = std::env::var("KUNAI_SSH_RIG_KEY").unwrap();
        let k = Target { auth: Auth::Key { path: key.into(), passphrase: String::new() }, ..t.clone() };
        assert_eq!(probe(&k, &store).unwrap().os, "Linux");
    }

    /// "My keys" and Claude Code's installer against a throwaway sshd
    /// (KUNAI_SSH_MINE_RIG=host:port, KUNAI_SSH_MINE_USER the user it takes,
    /// KUNAI_SSH_MINE_HOME a home holding the key it accepts as
    /// .ssh/id_ed25519). With KUNAI_SSH_MINE_CLAUDE=1 it also runs Anthropic's
    /// real installer there, which downloads Claude Code into the rig's home.
    #[test]
    fn my_keys_then_claude_code() {
        let Ok(v) = std::env::var("KUNAI_SSH_MINE_RIG") else { return };
        let (host, port) = v.rsplit_once(':').unwrap();
        let user = std::env::var("KUNAI_SSH_MINE_USER").unwrap();
        let home = std::env::var("KUNAI_SSH_MINE_HOME").unwrap();
        let dir = std::env::temp_dir().join(format!("kunai-mine-{}", std::process::id()));
        let store = KnownHosts::new(dir.join("known_hosts"));
        // SAFETY: this test runs alone (it needs its rig); nothing else reads
        // the environment while it changes.
        unsafe {
            std::env::remove_var("SSH_AUTH_SOCK");
            std::env::set_var("HOME", &home);
        }
        let t = Target { host: host.into(), port: port.parse().unwrap(), user, auth: Auth::Mine };
        let Err(ConnectError::UnknownHost { key, .. }) = probe(&t, &store) else { panic!("expected an unknown host") };
        trust(&store, &t, &key).unwrap();
        let p = probe(&t, &store).expect("my keys open it");
        assert!(!p.os.is_empty(), "{p:?}");
        // No keys at all: not a failure, the sheet asks for a password.
        let empty = dir.join("empty-home");
        std::fs::create_dir_all(&empty).unwrap();
        unsafe { std::env::set_var("HOME", &empty) };
        let Err(ConnectError::NoKeyWorked(msg)) = probe(&t, &store) else { panic!("expected no key to work") };
        assert!(msg.contains("None of your keys"), "{msg}");
        // An agent holding the key (KUNAI_SSH_MINE_AGENT, its socket) opens
        // it with no key file in the home at all.
        if let Ok(sock) = std::env::var("KUNAI_SSH_MINE_AGENT") {
            unsafe { std::env::set_var("SSH_AUTH_SOCK", sock) };
            probe(&t, &store).expect("the agent's key opens it");
            unsafe { std::env::remove_var("SSH_AUTH_SOCK") };
        }
        unsafe { std::env::set_var("HOME", &home) };
        if std::env::var("KUNAI_SSH_MINE_CLAUDE").is_ok_and(|v| v == "1") {
            let v = claude::install(&t, &store, &p.os).expect("Claude Code installs");
            assert!(v.contains("Claude Code"), "{v}");
            assert!(probe(&t, &store).unwrap().has_claude());
        }
    }
}
