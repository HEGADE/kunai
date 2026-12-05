// What "Add a machine" runs on the other machine, and how it reads the
// answers. All of it is plain text in and plain values out, so every command
// and every reading is pinned by a test here instead of by a live machine.
//
// The installer is kunai's own install.sh, carried inside this app and copied
// over: one installer, so a machine added from here is installed exactly the
// way `./install.sh` would install it by hand. It is run with no terminal,
// which is how it already knows to ask nothing (its questions decline when
// nobody is there); the one question we want answered yes, joining the
// tailnet as a device of its own, has its unattended yes in KUNAI_TSNET=1.

/// kunai's installer, from the repository this app is built in.
pub const INSTALL_SH: &str = include_str!("../../../install.sh");

/// Where the installer is staged on the other machine. Emptied first on every
/// run: install.sh prefers a binary sitting next to it, so anything left
/// behind from an earlier run would be installed instead of the current one.
pub const STAGE: &str = "$HOME/.cache/kunai-install";

/// The platforms a prebuilt kunai is published for (the Makefile's PLATFORMS).
pub const PLATFORMS: [&str; 4] = ["linux-amd64", "linux-arm64", "darwin-amd64", "darwin-arm64"];

/// The official Claude Code installer.
pub const CLAUDE_INSTALL_URL: &str = "https://claude.ai/install.sh";

/// Read-only look at the machine. Every line is `key=value`; a key that does
/// not apply is printed empty or not at all.
pub const PROBE: &str = r#"PATH="$HOME/.local/bin:$PATH:/usr/local/bin:/opt/homebrew/bin:/usr/sbin:/sbin"
say() { printf '%s=%s\n' "$1" "$2"; }
get() { if command -v curl >/dev/null 2>&1; then curl -s -m 3 "$1"; elif command -v wget >/dev/null 2>&1; then wget -qO- -T 3 "$1"; fi; }
say os "$(uname -s)"
say arch "$(uname -m)"
say host "$(hostname 2>/dev/null || uname -n)"
say user "$(id -un)"
c="$(command -v claude 2>/dev/null || true)"
[ -z "$c" ] && [ -x "$HOME/.local/bin/claude" ] && c="$HOME/.local/bin/claude"
say claude "$c"
[ -n "$c" ] && say claude_version "$("$c" --version 2>/dev/null | head -1)"
ts=""
for p in "$(command -v tailscale 2>/dev/null)" /Applications/Tailscale.app/Contents/MacOS/Tailscale /usr/local/bin/tailscale /opt/homebrew/bin/tailscale /usr/bin/tailscale; do
  if [ -n "$p" ] && [ -x "$p" ]; then ts="$p"; break; fi
done
say tailscale "$ts"
if [ -n "$ts" ]; then
  say ts_ip "$("$ts" ip -4 2>/dev/null | head -1)"
  say ts_dns "$("$ts" status --json 2>/dev/null | sed -n 's/.*"DNSName": *"\([^"]*\)".*/\1/p' | head -1 | sed 's/\.$//')"
fi
name=kunai; port="${KUNAI_PORT:-8443}"
if [ "${KUNAI_CHANNEL:-}" = nightly ]; then name=kunai-nightly; port="${KUNAI_PORT:-8444}"; fi
[ -x "$HOME/.local/bin/$name" ] && say kunai_bin "$HOME/.local/bin/$name"
say kunai_version "$(get "http://127.0.0.1:$port/api/stats" | sed -n 's/.*"kunai_version":"\([^"]*\)".*/\1/p')"
say kunai_url "$(get "http://127.0.0.1:$port/api/machines" | sed -n 's/.*"url":"\([^"]*\)","self":true.*/\1/p')"
node="$(get "http://127.0.0.1:$port/api/tailnet-node")"
say node_state "$(printf '%s' "$node" | sed -n 's/.*"state":"\([^"]*\)".*/\1/p')"
say node_url "$(printf '%s' "$node" | sed -n 's/.*"url":"\([^"]*\)".*/\1/p')"
say node_auth "$(printf '%s' "$node" | sed -n 's/.*"auth_url":"\([^"]*\)".*/\1/p')"
if command -v curl >/dev/null 2>&1 || command -v wget >/dev/null 2>&1; then say fetch yes; fi
command -v bash >/dev/null 2>&1 && say bash yes
if [ "$(uname -s)" = Linux ]; then
  command -v systemctl >/dev/null 2>&1 && say systemd yes
  say linger "$(loginctl show-user "$(id -un)" -p Linger --value 2>/dev/null)"
fi
"#;

/// What the probe found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Probe {
    pub os: String,
    pub arch: String,
    pub host: String,
    pub user: String,
    pub claude: String,
    pub claude_version: String,
    pub tailscale: String,
    pub ts_ip: String,
    pub ts_dns: String,
    pub kunai_bin: String,
    pub kunai_version: String,
    pub kunai_url: String,
    pub node_state: String,
    pub node_url: String,
    pub node_auth: String,
    pub fetch: bool,
    pub bash: bool,
    pub systemd: bool,
    /// "yes", "no", or "" when it does not apply or could not be read.
    pub linger: String,
}

impl Probe {
    pub fn parse(text: &str) -> Probe {
        let mut p = Probe::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim().to_string();
            match k.trim() {
                "os" => p.os = v,
                "arch" => p.arch = v,
                "host" => p.host = v,
                "user" => p.user = v,
                "claude" => p.claude = v,
                "claude_version" => p.claude_version = v,
                "tailscale" => p.tailscale = v,
                "ts_ip" => p.ts_ip = v,
                "ts_dns" => p.ts_dns = v,
                "kunai_bin" => p.kunai_bin = v,
                "kunai_version" => p.kunai_version = v,
                "kunai_url" => p.kunai_url = v,
                "node_state" => p.node_state = v,
                "node_url" => p.node_url = v,
                "node_auth" => p.node_auth = v,
                "fetch" => p.fetch = v == "yes",
                "bash" => p.bash = v == "yes",
                "systemd" => p.systemd = v == "yes",
                "linger" => p.linger = v,
                _ => {}
            }
        }
        p
    }

    /// The release name of this machine's platform, as install.sh spells it.
    pub fn platform(&self) -> String {
        let os = self.os.to_lowercase();
        let arch = match self.arch.as_str() {
            "x86_64" | "amd64" => "amd64",
            "aarch64" | "arm64" => "arm64",
            a => a,
        };
        format!("{os}-{arch}")
    }

    pub fn supported(&self) -> bool {
        PLATFORMS.contains(&self.platform().as_str())
    }

    /// "Linux on x86_64" in words people use.
    pub fn system_words(&self) -> String {
        let os = match self.os.as_str() {
            "Darwin" => "macOS",
            "" => "Unknown system",
            o => o,
        };
        let arch = match self.arch.as_str() {
            "x86_64" | "amd64" => "Intel/AMD 64-bit",
            "aarch64" | "arm64" if self.os == "Darwin" => "Apple silicon",
            "aarch64" | "arm64" => "ARM 64-bit",
            a => a,
        };
        format!("{os}, {arch}")
    }

    pub fn has_claude(&self) -> bool {
        !self.claude.is_empty()
    }

    /// Tailscale is up with a name, so the installer takes the tailnet path.
    pub fn tailnet_ready(&self) -> bool {
        !self.ts_ip.is_empty() && !self.ts_dns.is_empty()
    }

    /// kunai is on the machine (installed, or answering).
    pub fn has_kunai(&self) -> bool {
        !self.kunai_bin.is_empty() || !self.kunai_version.is_empty()
    }

    /// The address a running kunai gives for itself: its own tailnet origin,
    /// else its device's once that is signed in.
    pub fn link(&self) -> Option<String> {
        [&self.kunai_url, &self.node_url].into_iter().find(|u| u.starts_with("https://")).cloned()
    }

    /// Linux, with lingering known to be off: the service stops at logout.
    pub fn needs_linger(&self) -> bool {
        self.os == "Linux" && self.systemd && self.linger == "no"
    }
}

/// Single-quotes a value for a POSIX shell.
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Extra `KEY=value` words for every remote command, from
/// KUNAI_DESKTOP_REMOTE_ENV. It exists for testing against a stand-in machine
/// (a port that does not collide with a kunai already running there); a
/// person adding a real machine never needs it.
pub fn extra_env() -> Vec<(String, String)> {
    parse_env(&std::env::var("KUNAI_DESKTOP_REMOTE_ENV").unwrap_or_default())
}

pub fn parse_env(s: &str) -> Vec<(String, String)> {
    s.split_whitespace()
        .filter_map(|w| w.split_once('='))
        .filter(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// `env K='v' ...` (or nothing).
fn env_words(vars: &[(String, String)]) -> String {
    if vars.is_empty() {
        return String::new();
    }
    let words: Vec<String> = vars.iter().map(|(k, v)| format!("{k}={}", sh_quote(v))).collect();
    format!("env {} ", words.join(" "))
}

/// What the install run is told.
#[derive(Clone, Debug, Default)]
pub struct InstallOptions {
    /// The hub's channel: a nightly hub gets a nightly peer.
    pub nightly: bool,
    /// The hub's tailnet origin, when it has one, so this machine forwards
    /// its push wake-ups there (KUNAI_HUB_URL).
    pub hub_url: Option<String>,
    /// A local kunai binary to copy over instead of downloading one.
    pub upload_binary: bool,
    pub extra: Vec<(String, String)>,
}

impl InstallOptions {
    pub fn env(&self) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = vec![
            ("NO_COLOR".into(), "1".into()),
            // The unattended yes to "reach kunai from your phone too?". It is
            // read only when the machine has no usable Tailscale, so it does
            // nothing on a machine that has one.
            ("KUNAI_TSNET".into(), "1".into()),
        ];
        if self.nightly {
            v.push(("KUNAI_CHANNEL".into(), "nightly".into()));
        }
        if let Some(h) = self.hub_url.as_ref().filter(|h| h.starts_with("https://")) {
            v.push(("KUNAI_HUB_URL".into(), h.clone()));
        }
        v.extend(self.extra.iter().cloned());
        v
    }
}

/// The probe, run with the same environment as the install, so it looks at
/// the port and channel the install will use.
pub fn probe_command(extra: &[(String, String)]) -> String {
    format!("{}sh -s", env_words(extra))
}

/// Empties the staging folder and writes the installer into it (stdin).
pub fn stage_command() -> String {
    format!("rm -rf \"{STAGE}\" && mkdir -p \"{STAGE}\" && cat > \"{STAGE}/install.sh\"")
}

/// Writes a kunai binary for `platform` next to the installer (stdin), where
/// install.sh picks it up instead of downloading.
pub fn upload_command(platform: &str) -> String {
    format!("cat > \"{STAGE}/kunai-{platform}\" && chmod +x \"{STAGE}/kunai-{platform}\"")
}

/// Runs the installer, with no terminal and nothing on stdin.
pub fn install_command(opts: &InstallOptions) -> String {
    format!("cd \"{STAGE}\" && {}bash ./install.sh </dev/null 2>&1", env_words(&opts.env()))
}

/// Installs Claude Code with its official installer.
pub fn claude_install_command() -> String {
    format!(
        "{{ if command -v curl >/dev/null 2>&1; then curl -fsSL {u}; else wget -qO- {u}; fi; }} | bash 2>&1",
        u = CLAUDE_INSTALL_URL
    )
}

/// Turns lingering on without sudo (allowed for your own user on many
/// systems), and reports whether it is on afterwards.
pub fn linger_command() -> String {
    "loginctl enable-linger \"$(id -un)\" >/dev/null 2>&1; loginctl show-user \"$(id -un)\" -p Linger --value 2>/dev/null".into()
}

/// The same with sudo, reading the password from stdin (never from the
/// command line, where any process listing would show it).
pub fn linger_sudo_command() -> String {
    "sudo -S -p '' loginctl enable-linger \"$(id -un)\" 2>&1 && loginctl show-user \"$(id -un)\" -p Linger --value 2>/dev/null".into()
}

/// What a person runs by hand when we have no password to give sudo.
pub fn linger_hint(user: &str) -> String {
    format!("sudo loginctl enable-linger {user}")
}

/// The installer's own stages, in the order it reports them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Prerequisites,
    Binary,
    Certificate,
    Service,
    Live,
}

impl Phase {
    pub fn all(tailnet: bool) -> Vec<Phase> {
        let mut v = vec![Phase::Prerequisites, Phase::Binary];
        if tailnet {
            v.push(Phase::Certificate);
        }
        v.extend([Phase::Service, Phase::Live]);
        v
    }

    fn from_word(w: &str) -> Option<Phase> {
        match w {
            "prerequisites" => Some(Phase::Prerequisites),
            "binary" => Some(Phase::Binary),
            "certificate" => Some(Phase::Certificate),
            "service" => Some(Phase::Service),
            "live" => Some(Phase::Live),
            _ => None,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Phase::Prerequisites => "Checking what it needs",
            Phase::Binary => "Getting kunai",
            Phase::Certificate => "Getting its HTTPS certificate",
            Phase::Service => "Starting kunai as a service",
            Phase::Live => "Waiting for it to answer",
        }
    }
}

/// One thing the installer said that the sheet acts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// A stage finished.
    Done(Phase),
    /// Downloading or building: what "Getting kunai" is doing right now.
    Fetching(String),
    /// The device's sign-in link.
    SignIn(String),
    /// Signed in; the installer restarts kunai once.
    SignedIn,
    /// The device is getting its certificate.
    Certifying,
    /// The link for every other device.
    Phone(String),
    /// No link for other devices, and why.
    NoPhone(String),
    /// Lingering could not be turned on.
    NoLinger,
    /// The installer gave up, with its reason.
    Failed(String),
    /// The installer dropped to local mode (a certificate would not mint).
    LocalOnly,
}

/// Reads one line of installer output.
pub fn read_line(line: &str) -> Option<Said> {
    let l = strip_ansi(line);
    let t = l.trim();
    if let Some(rest) = t.strip_prefix("\u{25b8} ") {
        let word = rest.split_whitespace().next().unwrap_or("");
        return Phase::from_word(word).map(Said::Done);
    }
    if let Some(e) = t.strip_prefix("error:") {
        return Some(Said::Failed(e.trim().to_string()));
    }
    if let Some(rest) = t.strip_prefix("Sign it in") {
        let url = rest.trim();
        return url.starts_with("http").then(|| Said::SignIn(url.to_string()));
    }
    if let Some(rest) = t.strip_prefix("From your phone") {
        let rest = rest.trim();
        return Some(if rest.starts_with("http") { Said::Phone(rest.to_string()) } else { Said::NoPhone(rest.to_string()) });
    }
    if t.starts_with("signed in; restarting") {
        return Some(Said::SignedIn);
    }
    if t.starts_with("getting its HTTPS certificate") {
        return Some(Said::Certifying);
    }
    if t.starts_with("note: could not enable lingering") {
        return Some(Said::NoLinger);
    }
    if t.starts_with("continuing for this machine only") {
        return Some(Said::LocalOnly);
    }
    if t.starts_with("building kunai") {
        return Some(Said::Fetching("Building it from source".into()));
    }
    if t.starts_with("downloading prebuilt kunai") {
        return Some(Said::Fetching("Downloading the latest release".into()));
    }
    None
}

/// Drops terminal colour codes, in case a machine's shell forces them on.
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for d in chars.by_ref() {
                    if d.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// Splits a stream of bytes into lines, holding a partial line until it ends.
#[derive(Default)]
pub struct Lines {
    buf: Vec<u8>,
}

impl Lines {
    pub fn push(&mut self, data: &[u8]) -> Vec<String> {
        self.buf.extend_from_slice(data);
        let mut out = Vec::new();
        while let Some(i) = self.buf.iter().position(|&b| b == b'\n' || b == b'\r') {
            let line: Vec<u8> = self.buf.drain(..=i).collect();
            let s = String::from_utf8_lossy(&line[..line.len() - 1]).into_owned();
            if !s.trim().is_empty() {
                out.push(s);
            }
        }
        out
    }

    pub fn finish(&mut self) -> Option<String> {
        let s = String::from_utf8_lossy(&std::mem::take(&mut self.buf)).into_owned();
        (!s.trim().is_empty()).then_some(s)
    }
}

/// The machine's name for the registry: the hostname's first label.
pub fn machine_label(p: &Probe, host: &str) -> String {
    let h = if p.host.is_empty() { host } else { &p.host };
    h.split('.').next().unwrap_or(h).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROBE_OUT: &str = "os=Linux\narch=x86_64\nhost=studio.lan\nuser=me\nclaude=/home/me/.local/bin/claude\nclaude_version=2.1.300 (Claude Code)\ntailscale=/usr/bin/tailscale\nts_ip=100.64.0.9\nts_dns=studio.tail1234.ts.net\nkunai_version=\nkunai_url=\nnode_state=\nnode_url=\nnode_auth=\nfetch=yes\nbash=yes\nsystemd=yes\nlinger=no\n";

    #[test]
    fn probe_reads_back() {
        let p = Probe::parse(PROBE_OUT);
        assert_eq!(p.platform(), "linux-amd64");
        assert!(p.supported());
        assert!(p.has_claude());
        assert_eq!(p.claude_version, "2.1.300 (Claude Code)");
        assert!(p.tailnet_ready());
        assert!(!p.has_kunai());
        assert!(p.needs_linger());
        assert_eq!(p.system_words(), "Linux, Intel/AMD 64-bit");
        assert_eq!(machine_label(&p, "10.0.0.5"), "studio");
    }

    #[test]
    fn probe_platforms() {
        let mac = Probe::parse("os=Darwin\narch=arm64\n");
        assert_eq!(mac.platform(), "darwin-arm64");
        assert_eq!(mac.system_words(), "macOS, Apple silicon");
        assert!(!mac.needs_linger());
        let pi = Probe::parse("os=Linux\narch=armv7l\n");
        assert!(!pi.supported());
        let bsd = Probe::parse("os=FreeBSD\narch=amd64\n");
        assert!(!bsd.supported());
    }

    #[test]
    fn link_prefers_a_real_https_origin() {
        let local = Probe::parse("kunai_version=v1.2\nkunai_url=http://localhost:8443\n");
        assert!(local.has_kunai());
        assert_eq!(local.link(), None);
        let dev = Probe::parse("kunai_url=http://localhost:8443\nnode_url=https://kunai-box.t.ts.net\n");
        assert_eq!(dev.link().as_deref(), Some("https://kunai-box.t.ts.net"));
        let ts = Probe::parse("kunai_url=https://box.t.ts.net:8443\n");
        assert_eq!(ts.link().as_deref(), Some("https://box.t.ts.net:8443"));
    }

    #[test]
    fn install_env_is_unattended() {
        let o = InstallOptions { nightly: true, hub_url: Some("https://hub.t.ts.net:8443".into()), ..Default::default() };
        let cmd = install_command(&o);
        assert!(cmd.contains("KUNAI_TSNET='1'"), "{cmd}");
        assert!(cmd.contains("KUNAI_CHANNEL='nightly'"), "{cmd}");
        assert!(cmd.contains("KUNAI_HUB_URL='https://hub.t.ts.net:8443'"), "{cmd}");
        assert!(cmd.contains("NO_COLOR='1'"));
        assert!(cmd.ends_with("bash ./install.sh </dev/null 2>&1"), "{cmd}");
        // A hub only reachable on its own machine is no use to a peer.
        let local = InstallOptions { hub_url: Some("http://127.0.0.1:8443".into()), ..Default::default() };
        assert!(!install_command(&local).contains("KUNAI_HUB_URL"));
        assert!(!install_command(&local).contains("KUNAI_CHANNEL"));
    }

    #[test]
    fn staging_starts_empty() {
        // install.sh installs a binary found next to it ahead of downloading,
        // so a stale one must never be left there.
        assert!(stage_command().starts_with("rm -rf \"$HOME/.cache/kunai-install\""));
        assert_eq!(upload_command("linux-amd64"), "cat > \"$HOME/.cache/kunai-install/kunai-linux-amd64\" && chmod +x \"$HOME/.cache/kunai-install/kunai-linux-amd64\"");
    }

    #[test]
    fn linger_commands_keep_the_password_off_the_command_line() {
        assert!(linger_sudo_command().starts_with("sudo -S -p ''"));
        assert_eq!(linger_hint("me"), "sudo loginctl enable-linger me");
        assert!(linger_command().contains("enable-linger"));
    }

    #[test]
    fn the_carried_installer_is_the_one_this_reads() {
        // The lines read_line looks for must still be in install.sh, or the
        // sheet would sit on a step for ever after an installer change.
        for needle in [
            "phase \"prerequisites\"",
            "phase \"binary\"",
            "phase \"certificate\"",
            "phase \"service\"",
            "phase \"live\"",
            "Sign it in",
            "From your phone",
            "signed in; restarting kunai",
            "getting its HTTPS certificate",
            "note: could not enable lingering",
            "continuing for this machine only",
            "KUNAI_TSNET",
            "KUNAI_HUB_URL",
            "\"$HERE/kunai-$PLAT\"",
        ] {
            assert!(INSTALL_SH.contains(needle), "install.sh no longer says {needle:?}");
        }
    }

    #[test]
    fn installer_lines() {
        assert_eq!(read_line("  \u{25b8} prerequisites ━━━━━······  20%"), Some(Said::Done(Phase::Prerequisites)));
        assert_eq!(read_line("  \u{25b8} live          ━━━━━━━━━━ 100%"), Some(Said::Done(Phase::Live)));
        assert_eq!(read_line("error: service failed to start (see log above)"), Some(Said::Failed("service failed to start (see log above)".into())));
        assert_eq!(
            read_line("  Sign it in        https://login.tailscale.com/a/abc123"),
            Some(Said::SignIn("https://login.tailscale.com/a/abc123".into()))
        );
        assert_eq!(read_line("  From your phone   https://box.t.ts.net:8443"), Some(Said::Phone("https://box.t.ts.net:8443".into())));
        assert_eq!(read_line("  From your phone   off for now"), Some(Said::NoPhone("off for now".into())));
        assert_eq!(read_line("note: could not enable lingering; the service stops when you log out (sudo loginctl enable-linger me)"), Some(Said::NoLinger));
        assert_eq!(read_line("\u{1b}[1merror:\u{1b}[0m boom"), Some(Said::Failed("boom".into())));
        assert_eq!(read_line("  ✓ Claude Code  /usr/bin/claude"), None);
    }

    #[test]
    fn lines_split_across_chunks() {
        let mut l = Lines::default();
        assert!(l.push(b"one\ntw").len() == 1);
        assert_eq!(l.push(b"o\r\nthree"), vec!["two".to_string()]);
        assert_eq!(l.finish().as_deref(), Some("three"));
    }

    #[test]
    fn env_and_quoting() {
        assert_eq!(parse_env("KUNAI_PORT=18897 bad-key=1 X=a=b"), vec![("KUNAI_PORT".into(), "18897".into()), ("X".into(), "a=b".into())]);
        assert_eq!(sh_quote("it's"), "'it'\\''s'");
        assert_eq!(probe_command(&[]), "sh -s");
        assert_eq!(probe_command(&[("KUNAI_PORT".into(), "1".into())]), "env KUNAI_PORT='1' sh -s");
    }
}
