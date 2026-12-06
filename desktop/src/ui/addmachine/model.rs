// What "Add a machine" knows, with no drawing and no I/O in it, so every rule
// the sheet follows (how an address is read, what the installer's words
// mean, which rows the checklist shows and which one is current) is pinned
// by a test here rather than by a machine to install on.

pub use super::run::Run;
#[cfg(test)]
use crate::remote::Event;
#[cfg(test)]
use crate::remote::plan::{Phase, Said};

/// Where the machine is, as typed in "Where is it".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    /// None when only a host was typed: the local user is meant.
    pub user: Option<String>,
    pub host: String,
    /// None when no port was typed: the options' port, else 22.
    pub port: Option<u16>,
}

/// Reads `user@host`, `user@host:port`, a bare host, or an IPv6 address
/// (bare, or in brackets when a port follows: `[fe80::1]:2222`). A leading
/// `ssh ` is dropped, since the hint says to type it as you would after ssh.
pub fn parse_address(input: &str) -> Result<Address, String> {
    let s = input.trim();
    let s = s.strip_prefix("ssh ").map(str::trim).unwrap_or(s);
    if s.is_empty() {
        return Err("Type where the machine is: its name or address, as you would after ssh.".into());
    }
    if s.contains(char::is_whitespace) {
        return Err("Just the address goes here, like you@studio.local. A port goes after a colon; anything else is under Sign-in options.".into());
    }
    let (user, rest) = match s.rsplit_once('@') {
        Some((u, r)) if !u.is_empty() => (Some(u.to_string()), r),
        Some(_) => return Err("There is nothing before the @. Type the user, or leave the @ out to sign in as yourself.".into()),
        None => (None, s),
    };
    let port_of = |p: &str| -> Result<u16, String> {
        p.parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(|| "The port after the colon is a number from 1 to 65535.".to_string())
    };
    let (host, port) = if let Some(inner) = rest.strip_prefix('[') {
        let (h, after) = inner.split_once(']').ok_or("An address in brackets needs its closing ].")?;
        match after {
            "" => (h.to_string(), None),
            a => match a.strip_prefix(':') {
                Some(p) => (h.to_string(), Some(port_of(p)?)),
                None => return Err("After the ], only a colon and a port may follow.".into()),
            },
        }
    } else {
        match rest.matches(':').count() {
            0 => (rest.to_string(), None),
            1 => {
                let (h, p) = rest.split_once(':').unwrap_or((rest, ""));
                (h.to_string(), Some(port_of(p)?))
            }
            // More than one colon and no brackets: an IPv6 address on its own.
            _ => (rest.to_string(), None),
        }
    };
    if host.is_empty() {
        return Err("Type the machine's name or address after the @.".into());
    }
    Ok(Address { user, host, port })
}

/// The first label of a host, for a heading ("studio" for studio.local). An
/// address is kept whole, since its first number names nothing.
pub fn short_host(host: &str) -> String {
    if host.parse::<std::net::IpAddr>().is_ok() || host.contains(':') {
        return host.to_string();
    }
    host.split('.').next().unwrap_or(host).to_string()
}

/// The machine in a short phrase for the lede ("A Mac with Apple silicon").
pub fn system_phrase(os: &str, arch: &str) -> String {
    let arm = matches!(arch, "arm64" | "aarch64");
    match os {
        "Darwin" if arm => "A Mac with Apple silicon".into(),
        "Darwin" => "An Intel Mac".into(),
        "Linux" if arm => "A Linux machine on ARM".into(),
        "Linux" => "A Linux machine".into(),
        "" => "This machine".into(),
        o => format!("A {o} machine"),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    Waiting,
    Doing,
    /// Paused on a question only the person can answer.
    Ask,
    Done,
    Failed,
}

/// Claude Code on the new machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClaudeCode {
    /// Not looked at yet.
    Unknown,
    /// Already there (its version); the row is not shown.
    Present,
    /// Missing: install it, or skip.
    Missing,
    Installing,
    Installed(String),
    Failed { why: String, tail: Vec<String> },
    /// Skipped. kunai's installer refuses without it, so the run stops here.
    Skipped,
}

/// kunai itself on the new machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kunai {
    Waiting,
    /// Already running there, at this version: use it or install over it.
    Existing(String),
    Installing,
    /// The one that was there, kept.
    Kept,
}

/// Signing the new machine in to Claude.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignIn {
    /// Not known yet whether it needs one.
    Unknown,
    /// Reading its accounts.
    Checking,
    /// An account there is signed in already; the row is not shown.
    Unneeded,
    /// Ready to start, with the name editable.
    Ready,
    /// Asking the machine for the sign-in link.
    Starting,
    /// The link is open in the browser; a pasted code also finishes it.
    Waiting,
    /// Sending a pasted code.
    Finishing,
    Done,
    Later,
    Failed(String),
}

/// Registering the machine with this app's hub ("Link it here").
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    Waiting,
    Doing,
    Done,
    Failed(String),
}

/// Lingering on Linux: whether kunai keeps running after logout.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Linger {
    Unneeded,
    Off,
    Working,
    On,
    Failed(String),
}

/// Which row of the checklist.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    SignedIn,
    System,
    Claude,
    Kunai,
    Account,
    Link,
}

/// One row as the checklist draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub key: Key,
    pub mark: Mark,
    pub title: String,
    /// The quieter line under the title, on the current row only.
    pub detail: Option<String>,
    /// Mono lines under the detail: what a failed command printed last.
    pub tail: Vec<String>,
    /// A percentage at the right, while a step reports one.
    pub pct: Option<u8>,
}

impl Row {
    fn new(key: Key, mark: Mark, title: impl Into<String>) -> Row {
        Row { key, mark, title: title.into(), detail: None, tail: vec![], pct: None }
    }
    fn detail(mut self, d: impl Into<String>) -> Row {
        self.detail = Some(d.into());
        self
    }
}

/// Everything the checklist is drawn from.
pub struct Facts<'a> {
    pub host: &'a str,
    /// "Signed in with your key" or the like, once connected.
    pub signed_in: &'a str,
    pub system: &'a str,
    /// Why this machine cannot take kunai, if it cannot.
    pub unsupported: Option<&'a str>,
    pub claude: &'a ClaudeCode,
    pub kunai: &'a Kunai,
    pub run: Option<&'a Run>,
    /// The address kunai answers on there, once known.
    pub link: Option<&'a str>,
    pub account: &'a SignIn,
    pub account_name: &'a str,
    pub register: &'a Link,
}

/// Why kunai is up with no address for other devices.
pub fn no_link_words(run: Option<&Run>, host: &str) -> String {
    match run {
        Some(r) if r.local_only => "Its HTTPS certificate could not be minted, so it answers on that machine only. Turn on HTTPS Certificates in the Tailscale admin console (DNS tab), then try again.".into(),
        Some(r) if r.sign_in.is_some() => format!("It was not signed in to your tailnet while this waited. Sign it in from Settings > Network on {host}, then check again."),
        Some(r) => match &r.no_phone {
            Some(n) => format!("The installer did not report an address ({n})."),
            None => "The installer did not report an address.".into(),
        },
        None => "It is installed, but has no address other devices can reach. Install it again so it joins your tailnet.".into(),
    }
}

/// The checklist, top to bottom.
pub fn rows(f: &Facts) -> Vec<Row> {
    let mut v = vec![Row::new(Key::SignedIn, Mark::Done, f.signed_in)];
    v.push(match f.unsupported {
        Some(why) => Row::new(Key::System, Mark::Failed, f.system).detail(why),
        None => Row::new(Key::System, Mark::Done, f.system),
    });
    if f.unsupported.is_some() {
        return v;
    }
    let claude_row = match f.claude {
        ClaudeCode::Unknown | ClaudeCode::Present => None,
        ClaudeCode::Missing => Some(Row::new(Key::Claude, Mark::Ask, format!("Claude Code is not on {}", f.host)).detail("Anthropic's installer, no admin needed")),
        ClaudeCode::Installing => Some(Row::new(Key::Claude, Mark::Doing, "Installing Claude Code").detail(format!("Anthropic's installer, running on {}", f.host))),
        ClaudeCode::Installed(_) => Some(Row::new(Key::Claude, Mark::Done, "Claude Code installed")),
        ClaudeCode::Failed { why, tail } => {
            let mut r = Row::new(Key::Claude, Mark::Failed, "Claude Code did not install").detail(why.clone());
            r.tail = tail.clone();
            Some(r)
        }
        ClaudeCode::Skipped => Some(
            Row::new(Key::Claude, Mark::Failed, format!("Claude Code is not on {}", f.host))
                .detail("kunai runs its sessions with it, so it cannot be installed without it."),
        ),
    };
    let claude_blocks = !matches!(f.claude, ClaudeCode::Present | ClaudeCode::Installed(_));
    v.extend(claude_row);

    let kunai_row = match (f.kunai, f.run) {
        (Kunai::Existing(ver), _) => {
            Row::new(Key::Kunai, Mark::Ask, format!("kunai {ver} is already there")).detail("Keep it as it is, or install the latest over it.")
        }
        (Kunai::Kept, _) => Row::new(Key::Kunai, Mark::Done, "kunai is running"),
        (Kunai::Installing, Some(r)) => {
            if let Some(why) = &r.failed {
                let mut row = Row::new(Key::Kunai, Mark::Failed, "kunai did not install").detail(why.clone());
                row.tail = r.fail_context.clone();
                row
            } else if f.link.is_some() && r.live() {
                Row::new(Key::Kunai, Mark::Done, "kunai installed")
            } else if r.finished {
                Row::new(Key::Kunai, Mark::Failed, "kunai is running, with no link yet").detail(no_link_words(Some(r), f.host))
            } else if r.sign_in.is_some() && r.phone.is_none() {
                let status = if r.certifying {
                    "Signed in. Getting its certificate, first time only."
                } else if r.signed_in {
                    "Signed in. Restarting it once to take its address."
                } else {
                    "It joins your tailnet as a device of its own. Sign it in."
                };
                Row::new(Key::Kunai, Mark::Doing, "Installing kunai").detail(status)
            } else {
                let mut row = Row::new(Key::Kunai, Mark::Doing, "Installing kunai");
                row.pct = Some(r.percent());
                row
            }
        }
        _ => Row::new(Key::Kunai, Mark::Waiting, "Install kunai"),
    };
    v.push(kunai_row);

    let account = match f.account {
        SignIn::Unneeded => None,
        // Only drawn ahead of time when it is certain to be needed: a fresh
        // Claude Code has never been signed in.
        SignIn::Unknown | SignIn::Checking if !claude_blocks && !matches!(f.claude, ClaudeCode::Installed(_)) => None,
        SignIn::Unknown => Some(Row::new(Key::Account, Mark::Waiting, "Sign in to Claude")),
        SignIn::Checking => Some(Row::new(Key::Account, Mark::Doing, "Sign in to Claude").detail("Seeing whether it is signed in already")),
        SignIn::Ready => Some(Row::new(Key::Account, Mark::Ask, "Sign in to Claude").detail(format!("Signs in as {}.", f.account_name))),
        SignIn::Starting => Some(Row::new(Key::Account, Mark::Doing, "Opening your browser").detail(format!("Signs in as {}.", f.account_name))),
        SignIn::Waiting | SignIn::Finishing => {
            Some(Row::new(Key::Account, Mark::Doing, "Waiting for your browser").detail(format!("Signs in as {}.", f.account_name)))
        }
        SignIn::Done => Some(Row::new(Key::Account, Mark::Done, format!("Signed in to Claude as {}", f.account_name))),
        SignIn::Later => Some(Row::new(Key::Account, Mark::Waiting, "Sign in to Claude later").detail(format!("From Settings > Accounts, with {} picked.", f.host))),
        SignIn::Failed(e) => Some(Row::new(Key::Account, Mark::Failed, "The sign-in did not finish").detail(e.clone())),
    };
    v.extend(account);

    v.push(match f.register {
        Link::Waiting => Row::new(Key::Link, Mark::Waiting, "Link it here"),
        Link::Doing => Row::new(Key::Link, Mark::Doing, "Linking it here"),
        Link::Done => Row::new(Key::Link, Mark::Done, "Linked"),
        Link::Failed(e) => Row::new(Key::Link, Mark::Failed, "Could not link it here").detail(e.clone()),
    });
    v
}

/// The row the person is looking at: the first one not done (a later row
/// can only be waiting behind it).
pub fn current(rows: &[Row]) -> Option<usize> {
    rows.iter().position(|r| r.mark != Mark::Done && r.mark != Mark::Waiting).or_else(|| rows.iter().position(|r| r.mark == Mark::Waiting))
}

/// Whether the account name typed means the account already listed there
/// (sign it in again) or a new one.
pub fn is_existing_account(name: &str, existing: &[String]) -> bool {
    existing.iter().any(|e| e.eq_ignore_ascii_case(name.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(s: &str) -> Address {
        parse_address(s).unwrap()
    }

    #[test]
    fn an_address_is_read_as_ssh_reads_it() {
        assert_eq!(addr("ninja@studio.local"), Address { user: Some("ninja".into()), host: "studio.local".into(), port: None });
        assert_eq!(addr("ninja@studio.local:2222").port, Some(2222));
        assert_eq!(addr("studio"), Address { user: None, host: "studio".into(), port: None });
        assert_eq!(addr("  ssh me@10.0.0.5:22 ").host, "10.0.0.5");
        assert_eq!(addr("10.0.0.5:2200").port, Some(2200));
    }

    #[test]
    fn ipv6_is_read_bare_or_in_brackets() {
        assert_eq!(addr("fe80::1"), Address { user: None, host: "fe80::1".into(), port: None });
        assert_eq!(addr("me@[fe80::1]:2222"), Address { user: Some("me".into()), host: "fe80::1".into(), port: Some(2222) });
        assert_eq!(addr("[::1]").host, "::1");
        assert!(parse_address("[::1").is_err());
        assert!(parse_address("[::1]x").is_err());
    }

    #[test]
    fn a_bad_address_says_what_is_wrong() {
        assert!(parse_address("").unwrap_err().contains("Type where"));
        assert!(parse_address("me@host:abc").unwrap_err().contains("port"));
        assert!(parse_address("me@host:0").unwrap_err().contains("port"));
        assert!(parse_address("me@host:70000").unwrap_err().contains("port"));
        assert!(parse_address("@host").unwrap_err().contains("before the @"));
        assert!(parse_address("me@").is_err());
        assert!(parse_address("me@host -p 22").is_err());
    }

    #[test]
    fn a_host_is_named_by_its_first_label() {
        assert_eq!(short_host("studio.local"), "studio");
        assert_eq!(short_host("10.0.0.5"), "10.0.0.5");
        assert_eq!(short_host("fe80::1"), "fe80::1");
        assert_eq!(system_phrase("Darwin", "arm64"), "A Mac with Apple silicon");
        assert_eq!(system_phrase("Linux", "x86_64"), "A Linux machine");
    }

    fn facts<'a>(claude: &'a ClaudeCode, kunai: &'a Kunai, run: Option<&'a Run>, account: &'a SignIn, register: &'a Link) -> Facts<'a> {
        Facts {
            host: "studio",
            signed_in: "Signed in with your key",
            system: "macOS, Apple silicon",
            unsupported: None,
            claude,
            kunai,
            run,
            link: run.and_then(|r| r.phone.as_deref()),
            account,
            account_name: "Claude",
            register,
        }
    }

    #[test]
    fn a_missing_claude_code_pauses_on_its_own_row() {
        let r = rows(&facts(&ClaudeCode::Missing, &Kunai::Waiting, None, &SignIn::Unknown, &Link::Waiting));
        let keys: Vec<Key> = r.iter().map(|r| r.key).collect();
        assert_eq!(keys, vec![Key::SignedIn, Key::System, Key::Claude, Key::Kunai, Key::Account, Key::Link]);
        assert_eq!(r[current(&r).unwrap()].key, Key::Claude);
        assert_eq!(r[2].mark, Mark::Ask);
        assert_eq!(r[2].title, "Claude Code is not on studio");
    }

    #[test]
    fn claude_code_already_there_draws_no_rows_for_it() {
        let mut run = Run::new(false);
        run.apply(Event::KunaiStarted);
        run.apply(Event::Said(Said::Done(Phase::Prerequisites)));
        let r = rows(&facts(&ClaudeCode::Present, &Kunai::Installing, Some(&run), &SignIn::Unknown, &Link::Waiting));
        let keys: Vec<Key> = r.iter().map(|r| r.key).collect();
        assert_eq!(keys, vec![Key::SignedIn, Key::System, Key::Kunai, Key::Link]);
        assert_eq!(r[2].pct, Some(25));
        assert_eq!(r[current(&r).unwrap()].key, Key::Kunai);
    }

    #[test]
    fn the_sign_in_row_follows_its_state() {
        let mut run = Run::new(false);
        run.apply(Event::KunaiStarted);
        for p in [Phase::Prerequisites, Phase::Binary, Phase::Service, Phase::Live] {
            run.apply(Event::Said(Said::Done(p)));
        }
        run.apply(Event::Said(Said::Phone("https://studio.t.ts.net".into())));
        let claude = ClaudeCode::Installed("2.1.300".into());
        let r = rows(&facts(&claude, &Kunai::Installing, Some(&run), &SignIn::Waiting, &Link::Waiting));
        let now = &r[current(&r).unwrap()];
        assert_eq!(now.key, Key::Account);
        assert_eq!(now.title, "Waiting for your browser");
        let r = rows(&facts(&claude, &Kunai::Installing, Some(&run), &SignIn::Unneeded, &Link::Done));
        assert!(r.iter().all(|r| r.mark == Mark::Done), "{r:?}");
        assert!(!r.iter().any(|r| r.key == Key::Account));
    }

    #[test]
    fn a_failed_install_carries_its_last_lines() {
        let mut run = Run::new(true);
        run.apply(Event::KunaiStarted);
        for p in [Phase::Prerequisites, Phase::Binary, Phase::Certificate] {
            run.apply(Event::Said(Said::Done(p)));
        }
        run.apply(Event::Line("kunai: bind: address already in use".into()));
        run.apply(Event::Said(Said::Failed("service failed to start (see log above)".into())));
        run.apply(Event::Finished(Ok(Some(1))));
        assert_eq!(run.failed.as_deref(), Some("service failed to start"));
        assert!(run.phases.iter().any(|(p, m)| *p == Phase::Service && *m == Mark::Failed));
        let r = rows(&facts(&ClaudeCode::Present, &Kunai::Installing, Some(&run), &SignIn::Unknown, &Link::Waiting));
        let k = r.iter().find(|r| r.key == Key::Kunai).unwrap();
        assert_eq!(k.mark, Mark::Failed);
        assert_eq!(k.tail, vec!["kunai: bind: address already in use".to_string()]);
    }

    #[test]
    fn a_silent_nonzero_exit_still_says_something() {
        let mut r = Run::new(false);
        r.apply(Event::KunaiStarted);
        r.apply(Event::Line("curl: (6) Could not resolve host".into()));
        r.apply(Event::Finished(Ok(Some(2))));
        assert!(r.failed.as_deref().unwrap().contains("exit 2"));
        assert_eq!(r.fail_context, vec!["curl: (6) Could not resolve host".to_string()]);
    }

    #[test]
    fn a_certificate_that_would_not_mint_drops_its_step() {
        let mut r = Run::new(true);
        r.apply(Event::KunaiStarted);
        r.apply(Event::Said(Said::LocalOnly));
        assert!(!r.phases.iter().any(|(p, _)| *p == Phase::Certificate));
        assert!(no_link_words(Some(&r), "studio").contains("HTTPS"));
    }

    #[test]
    fn an_unsupported_machine_stops_at_the_system_row() {
        let mut f = facts(&ClaudeCode::Missing, &Kunai::Waiting, None, &SignIn::Unknown, &Link::Waiting);
        f.unsupported = Some("kunai is published for Linux and macOS.");
        let r = rows(&f);
        assert_eq!(r.len(), 2);
        assert_eq!(r[current(&r).unwrap()].mark, Mark::Failed);
    }

    #[test]
    fn a_name_already_listed_is_signed_in_again() {
        let list = vec!["Claude".to_string()];
        assert!(is_existing_account(" claude ", &list));
        assert!(!is_existing_account("work", &list));
    }
}
