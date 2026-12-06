// One SSH connection, used from a background thread with blocking calls: the
// sheet only ever runs one command at a time, so a whole async stack in the UI
// would buy nothing. Each connection owns a small single-threaded runtime.
//
// The secrets (a password, a key's passphrase) live only in the `Auth` the
// sheet hands in; nothing here logs or stores them, and `Auth`'s Debug says
// which kind it is and nothing else.

use super::known_hosts::{self, KnownHosts, Verdict};
use russh::client::{self, Handle, KeyboardInteractiveAuthResponse};
use russh::keys::{PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh::{ChannelMsg, MethodKind};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone)]
pub enum Auth {
    /// The keys this computer already has: the ssh agent's, then the
    /// default files in ~/.ssh, each tried in turn, as `ssh` itself does.
    Mine,
    /// A private key file, and its passphrase if it has one ("" if not).
    Key { path: PathBuf, passphrase: String },
    Password(String),
}

impl std::fmt::Debug for Auth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Auth::Mine => f.write_str("Mine"),
            Auth::Key { path, .. } => write!(f, "Key({})", path.display()),
            Auth::Password(_) => f.write_str("Password"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Target {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: Auth,
}

impl Target {
    pub fn host_id(&self) -> String {
        known_hosts::host_id(&self.host, self.port)
    }

    /// The password, when that is how we signed in: what `sudo -S` is fed.
    pub fn password(&self) -> Option<&str> {
        match &self.auth {
            Auth::Password(p) => Some(p),
            Auth::Mine | Auth::Key { .. } => None,
        }
    }
}

/// Why a connection did not happen, in words for the sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectError {
    /// First connection: the key to show before anything else is sent.
    UnknownHost { key: String, fingerprint: String, algorithm: String },
    /// The host's key is not the one on file.
    HostKeyChanged { fingerprint: String, file: String },
    /// The machine could not be reached at all.
    Unreachable(String),
    /// The machine answered but did not accept who we said we were.
    Rejected(String),
    /// The key file itself is the problem.
    BadKey(String),
    /// "My keys" was asked for and none of them was accepted (or there were
    /// none): not a failure, the sheet asks for a password or a key file.
    NoKeyWorked(String),
}

impl std::fmt::Display for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConnectError::UnknownHost { fingerprint, .. } => write!(f, "this machine's key is new to this app ({fingerprint})"),
            ConnectError::HostKeyChanged { fingerprint, .. } => write!(f, "this machine's key has changed (now {fingerprint})"),
            ConnectError::Unreachable(s) | ConnectError::Rejected(s) | ConnectError::BadKey(s) | ConnectError::NoKeyWorked(s) => {
                f.write_str(s)
            }
        }
    }
}

/// What the handler saw of the server's key, for after a refused connection.
#[derive(Default)]
struct Seen {
    key: Option<PublicKey>,
    verdict: Option<Verdict>,
}

struct Handler {
    id: String,
    store: KnownHosts,
    seen: Arc<Mutex<Seen>>,
}

impl client::Handler for Handler {
    type Error = russh::Error;

    async fn check_server_key(&mut self, server: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let key = match server {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.clone(),
            PublicKeyOrCertificate::Certificate(c) => PublicKey::from(c.public_key().clone()),
        };
        let verdict = self.store.check(&self.id, &key);
        let ok = verdict == Verdict::Known;
        let mut seen = self.seen.lock().unwrap();
        seen.key = Some(key);
        seen.verdict = Some(verdict);
        Ok(ok)
    }
}

pub struct Session {
    rt: tokio::runtime::Runtime,
    handle: Handle<Handler>,
}

/// The output of a finished command.
#[derive(Debug)]
pub struct Output {
    pub code: Option<u32>,
    pub text: String,
}

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

impl Session {
    /// Connects and signs in. An unknown or changed host key is reported
    /// before any credential is sent: the handshake proves the key first.
    pub fn connect(t: &Target, store: &KnownHosts) -> Result<Session, ConnectError> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .map_err(|e| ConnectError::Unreachable(e.to_string()))?;
        let handle = rt.block_on(connect(t, store))?;
        Ok(Session { rt, handle })
    }

    /// Runs `cmd`, feeding it `stdin` (then end of input), and hands every
    /// chunk of output (stdout and stderr together, as a terminal would show
    /// them) to `out`. Returns the exit status, if the server sent one.
    pub fn stream(&self, cmd: &str, stdin: Option<&[u8]>, mut out: impl FnMut(&[u8])) -> anyhow::Result<Option<u32>> {
        self.rt.block_on(async {
            let mut ch = self.handle.channel_open_session().await?;
            ch.exec(true, cmd).await?;
            if let Some(data) = stdin {
                ch.data_bytes(data.to_vec()).await?;
            }
            ch.eof().await?;
            let mut code = None;
            while let Some(msg) = ch.wait().await {
                match msg {
                    ChannelMsg::Data { data } => out(&data),
                    ChannelMsg::ExtendedData { data, .. } => out(&data),
                    ChannelMsg::ExitStatus { exit_status } => code = Some(exit_status),
                    _ => {}
                }
            }
            Ok(code)
        })
    }

    /// Runs `cmd` and collects what it printed.
    pub fn run(&self, cmd: &str, stdin: Option<&[u8]>) -> anyhow::Result<Output> {
        let mut buf = Vec::new();
        let code = self.stream(cmd, stdin, |d| buf.extend_from_slice(d))?;
        Ok(Output { code, text: String::from_utf8_lossy(&buf).into_owned() })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.rt.block_on(self.handle.disconnect(russh::Disconnect::ByApplication, "", "en"));
    }
}

async fn connect(t: &Target, store: &KnownHosts) -> Result<Handle<Handler>, ConnectError> {
    // Read the key before dialling, so a missing file or passphrase is said
    // without a round trip.
    let key = match &t.auth {
        Auth::Key { path, passphrase } => Some(load_key(path, passphrase)?),
        Auth::Mine | Auth::Password(_) => None,
    };
    let config = Arc::new(client::Config {
        inactivity_timeout: Some(Duration::from_secs(600)),
        keepalive_interval: Some(Duration::from_secs(20)),
        ..Default::default()
    });
    let seen = Arc::new(Mutex::new(Seen::default()));
    let handler = Handler { id: t.host_id(), store: store.clone(), seen: seen.clone() };
    let addr = (t.host.clone(), t.port);
    let dial = tokio::time::timeout(CONNECT_TIMEOUT, client::connect(config, addr, handler)).await;
    let mut handle = match dial {
        Err(_) => return Err(ConnectError::Unreachable(format!("{}:{} did not answer in {}s", t.host, t.port, CONNECT_TIMEOUT.as_secs()))),
        Ok(Ok(h)) => h,
        Ok(Err(e)) => {
            let seen = seen.lock().unwrap();
            return Err(match (&seen.verdict, &seen.key) {
                (Some(Verdict::Unknown), Some(k)) => ConnectError::UnknownHost {
                    key: k.to_openssh().unwrap_or_default(),
                    fingerprint: known_hosts::fingerprint(k),
                    algorithm: k.algorithm().as_str().to_string(),
                },
                (Some(Verdict::Changed), Some(k)) => ConnectError::HostKeyChanged {
                    fingerprint: known_hosts::fingerprint(k),
                    file: store.path().display().to_string(),
                },
                _ => ConnectError::Unreachable(unreachable_words(&t.host, t.port, &e)),
            });
        }
    };
    let ok = match (&t.auth, key) {
        (Auth::Mine, _) => {
            if !mine(&mut handle, &t.user).await? {
                return Err(ConnectError::NoKeyWorked(format!("None of your keys opened {}.", t.host)));
            }
            true
        }
        (Auth::Key { .. }, Some(key)) => {
            if !with_key(&mut handle, &t.user, key).await? {
                return Err(ConnectError::Rejected(format!(
                    "{} did not accept this key for {}. Is its public half in ~/.ssh/authorized_keys there?",
                    t.host, t.user
                )));
            }
            true
        }
        (Auth::Password(pw), _) => password(&mut handle, &t.user, pw).await?,
        _ => false,
    };
    if !ok {
        return Err(ConnectError::Rejected(format!("{} did not accept the password for {}.", t.host, t.user)));
    }
    Ok(handle)
}

/// One private key, offered and signed with.
async fn with_key(handle: &mut Handle<Handler>, user: &str, key: russh::keys::PrivateKey) -> Result<bool, ConnectError> {
    // Only an RSA key has a hash to choose, and asking waits on the server's
    // extension list, which some servers never send.
    let hash = if key.algorithm().is_rsa() { handle.best_supported_rsa_hash().await.ok().flatten().flatten() } else { None };
    let res = handle
        .authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
        .await
        .map_err(|e| ConnectError::Unreachable(e.to_string()))?;
    Ok(res.success())
}

/// "My keys": every key the ssh agent holds, then the default key files that
/// open without a passphrase, until one is accepted. A key with a passphrase
/// is skipped rather than asked about; that is what Key file is for.
async fn mine(handle: &mut Handle<Handler>, user: &str) -> Result<bool, ConnectError> {
    #[cfg(unix)]
    if let Ok(mut agent) = russh::keys::agent::client::AgentClient::connect_env().await
        && let Ok(ids) = agent.request_identities().await
    {
        for id in ids {
            let key = id.public_key().into_owned();
            let hash = if key.algorithm().is_rsa() { handle.best_supported_rsa_hash().await.ok().flatten().flatten() } else { None };
            // An agent that declines to sign is one key fewer, not a failure.
            if let Ok(res) = handle.authenticate_publickey_with(user, key, hash, &mut agent).await
                && res.success()
            {
                return Ok(true);
            }
        }
    }
    let Some(home) = crate::userdirs::home() else { return Ok(false) };
    for path in default_key_files(&home) {
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let Ok(key) = russh::keys::decode_secret_key(&text, None) else { continue };
        if with_key(handle, user, key).await? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The private key files `ssh` tries by default, in its order.
pub fn default_key_files(home: &std::path::Path) -> Vec<PathBuf> {
    ["id_ed25519", "id_ecdsa", "id_rsa"].iter().map(|n| home.join(".ssh").join(n)).collect()
}

/// Password sign-in, and keyboard-interactive when the server only takes the
/// password that way (a PAM setup commonly does; macOS by default).
async fn password(handle: &mut Handle<Handler>, user: &str, pw: &str) -> Result<bool, ConnectError> {
    let err = |e: russh::Error| ConnectError::Unreachable(e.to_string());
    let res = handle.authenticate_password(user, pw).await.map_err(err)?;
    let remaining = match res {
        russh::client::AuthResult::Success => return Ok(true),
        russh::client::AuthResult::Failure { remaining_methods, .. } => remaining_methods,
    };
    if !remaining.contains(&MethodKind::KeyboardInteractive) {
        if !remaining.contains(&MethodKind::Password) {
            return Err(ConnectError::Rejected(format!(
                "This machine does not take passwords over SSH. Use a key file instead (it accepts: {}).",
                method_names(&remaining)
            )));
        }
        return Ok(false);
    }
    let mut r = handle.authenticate_keyboard_interactive_start(user, None).await.map_err(err)?;
    // A server may ask more than once (an empty round is common); answer every
    // hidden prompt with the password and give up after a few rounds.
    for _ in 0..4 {
        match r {
            KeyboardInteractiveAuthResponse::Success => return Ok(true),
            KeyboardInteractiveAuthResponse::Failure { .. } => return Ok(false),
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                let answers = prompts.iter().map(|p| if p.echo { String::new() } else { pw.to_string() }).collect();
                r = handle.authenticate_keyboard_interactive_respond(answers).await.map_err(err)?;
            }
        }
    }
    Ok(false)
}

fn method_names(m: &[MethodKind]) -> String {
    let names: Vec<&str> = m.iter().map(<&str>::from).collect();
    if names.is_empty() { "nothing".into() } else { names.join(", ") }
}

fn load_key(path: &std::path::Path, passphrase: &str) -> Result<russh::keys::PrivateKey, ConnectError> {
    let text = std::fs::read_to_string(path).map_err(|e| ConnectError::BadKey(format!("Could not read {}: {e}", path.display())))?;
    let pass = (!passphrase.is_empty()).then_some(passphrase);
    match russh::keys::decode_secret_key(&text, pass) {
        Ok(k) => Ok(k),
        Err(russh::keys::Error::KeyIsEncrypted) => Err(ConnectError::BadKey("This key has a passphrase. Type it below the key.".into())),
        Err(_) if pass.is_some() && (text.contains("ENCRYPTED") || is_openssh_encrypted(&text)) => {
            Err(ConnectError::BadKey("The passphrase does not open this key.".into()))
        }
        Err(_) if text.contains("PUBLIC KEY") || text.starts_with("ssh-") => {
            Err(ConnectError::BadKey("That is a public key. Pick the private half (the file without .pub).".into()))
        }
        Err(e) => Err(ConnectError::BadKey(format!("Not a private key this app can read: {e}"))),
    }
}

/// An OpenSSH-format key whose cipher is not "none" (encrypted keys in the
/// new format carry no PEM header saying so).
fn is_openssh_encrypted(text: &str) -> bool {
    text.contains("BEGIN OPENSSH PRIVATE KEY") && !text.contains("bm9uZQAAAARub25l")
}

fn unreachable_words(host: &str, port: u16, e: &russh::Error) -> String {
    let s = e.to_string();
    let low = s.to_lowercase();
    if low.contains("refused") {
        format!("{host} refused the connection on port {port}. Is SSH turned on there?")
    } else if low.contains("failed to lookup") || low.contains("name or service") || low.contains("nodename") {
        format!("No machine called {host} could be found.")
    } else {
        format!("Could not connect to {host}:{port}: {s}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_debug_never_shows_secrets() {
        let p = format!("{:?}", Auth::Password("hunter2".into()));
        assert!(!p.contains("hunter2"));
        let k = format!("{:?}", Auth::Key { path: "/k".into(), passphrase: "s3cret".into() });
        assert!(!k.contains("s3cret"));
    }

    #[test]
    fn my_keys_are_the_ones_ssh_tries() {
        let v = default_key_files(std::path::Path::new("/h"));
        assert_eq!(v[0], PathBuf::from("/h/.ssh/id_ed25519"));
        assert_eq!(v.len(), 3);
        assert_eq!(format!("{:?}", Auth::Mine), "Mine");
    }

    #[test]
    fn a_public_key_is_named_as_one() {
        let dir = std::env::temp_dir().join(format!("kunai-ssh-pub-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("id.pub");
        std::fs::write(&p, "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIN+Wjn4+4Fcvl2JlKpggT+wCRxpSvtqqpVrQrKN1/A22 a@b\n").unwrap();
        let Err(ConnectError::BadKey(msg)) = load_key(&p, "") else { panic!("expected a key error") };
        assert!(msg.contains("public key"), "{msg}");
        let Err(ConnectError::BadKey(msg)) = load_key(&dir.join("missing"), "") else { panic!("expected a key error") };
        assert!(msg.contains("Could not read"), "{msg}");
    }
}
