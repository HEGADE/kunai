// The machine itself: looking (probe), and doing (Mac, the real Sys behind
// handover::run). Kept thin; what it looks at and what it does are decided in
// state.rs and handover.rs.

use super::appservice::{self, Status};
use super::handover::{self, Sys};
use super::legacy::Legacy;
use super::options::ServerOptions;
use super::plist::{self, Value};
use super::state::{self, Ours, Probe, Situation};
use super::{LABEL, OLD_LABEL, PORT, Paths, stats_url};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const LAUNCHCTL: &str = "/bin/launchctl";

/// This person's user id, for launchd's gui/<uid> domain.
pub fn uid() -> u32 {
    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn getuid() -> u32;
        }
        unsafe { getuid() }
    }
    #[cfg(not(unix))]
    {
        0
    }
}

/// A GET with a short timeout: the body when it answered 2xx.
pub fn get(url: &str) -> Option<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(2))).build().into();
    let mut res = agent.get(url).call().ok()?;
    res.body_mut().read_to_string().ok()
}

/// Whether `url` answers as the app's server within `secs`: the phone link's
/// check once kunai has moved in, read from this Mac over the same address
/// the phone uses. Read-only.
pub fn answers_as_app(url: &str, secs: u32) -> bool {
    let until = Instant::now() + Duration::from_secs(secs.into());
    loop {
        if get(url).is_some_and(|b| handover::is_app_answer(&b)) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Whether something accepts a TCP connection on `addr`. A refusal (or an
/// address this computer no longer has, a tailnet IP with Tailscale off) is
/// nothing listening; only a connection that opens counts.
pub fn listening(addr: &str) -> bool {
    let Ok(a) = addr.parse::<std::net::SocketAddr>() else { return false };
    std::net::TcpStream::connect_timeout(&a, Duration::from_millis(500)).is_ok()
}

pub fn launchctl(args: &[&str]) -> Result<(), String> {
    let out = Command::new(LAUNCHCTL).args(args).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let msg = if msg.is_empty() { String::from_utf8_lossy(&out.stdout).trim().to_string() } else { msg };
    Err(if msg.is_empty() { format!("exit {}", out.status.code().unwrap_or(-1)) } else { msg })
}

/// Whether launchd has `target` (gui/<uid>/<label>) loaded right now.
pub fn is_loaded(target: &str) -> bool {
    loaded(target)
}

fn loaded(target: &str) -> bool {
    Command::new(LAUNCHCTL).args(["print", target]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

/// A service file as XML, whichever form it is stored in.
fn read_plist(p: &Path) -> Result<String, String> {
    if let Ok(out) = Command::new("/usr/bin/plutil").args(["-convert", "xml1", "-o", "-"]).arg(p).stdin(Stdio::null()).output()
        && out.status.success()
    {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    std::fs::read_to_string(p).map_err(|e| e.to_string())
}

/// Where `claude` might be, in the order to try: the old service's own PATH
/// first (it found claude there), then where its installers put it.
pub fn claude_candidates(home: &Path, path_var: Option<&str>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = path_var.unwrap_or_default().split(':').filter(|d| !d.is_empty()).map(PathBuf::from).collect();
    for d in [".local/bin", ".claude/local", ".npm-global/bin", ".bun/bin", ".volta/bin"] {
        dirs.push(home.join(d));
    }
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    let mut out: Vec<PathBuf> = Vec::new();
    for d in dirs {
        let c = d.join("claude");
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// The `claude` this computer would run: a known place, else whatever the
/// person's login shell finds (an app opened from the Finder does not get
/// their shell's PATH, so it has to ask).
pub fn find_claude(home: &Path, path_var: Option<&str>) -> Option<String> {
    if let Some(c) = claude_candidates(home, path_var).into_iter().find(|c| c.is_file()) {
        return Some(c.display().to_string());
    }
    let shell = std::env::var("SHELL").ok().filter(|s| s.starts_with('/')).unwrap_or_else(|| "/bin/zsh".into());
    let out = run_with_timeout(Command::new(shell).args(["-l", "-c", "command -v claude"]), Duration::from_secs(5))?;
    out.lines().rev().map(str::trim).find(|l| l.starts_with('/') && l.ends_with("/claude")).map(str::to_string)
}

fn run_with_timeout(cmd: &mut Command, limit: Duration) -> Option<String> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut s = String::new();
    std::io::Read::read_to_string(child.stdout.as_mut()?, &mut s).ok()?;
    Some(s)
}

/// The app's agent as an ordinary LaunchAgent, pointing into the app: the
/// fallback for a system that will not register it the app's way.
pub fn fallback_plist(server_bin: &Path, options: &Path) -> String {
    let s = |x: &str| Value::String(x.to_string());
    let bin = server_bin.display().to_string();
    plist::write(&Value::Dict(vec![
        ("Label".into(), s(LABEL)),
        ("Program".into(), s(&bin)),
        ("ProgramArguments".into(), Value::Array(vec![s(&bin), s("-options-file"), s(&options.display().to_string())])),
        ("RunAtLoad".into(), Value::Bool(true)),
        ("KeepAlive".into(), Value::Bool(true)),
    ]))
}

/// Looks at everything once. Read-only.
pub fn probe(paths: &Paths) -> Probe {
    let body = get(&stats_url(PORT));
    let ours = match appservice::status() {
        Status::Enabled => Ours::Enabled,
        Status::RequiresApproval => Ours::RequiresApproval,
        _ if paths.fallback_plist().is_file() => Ours::Enabled,
        _ => Ours::NotRegistered,
    };
    let legacy = paths.old_plist().is_file().then(|| read_plist(&paths.old_plist()).and_then(|x| Legacy::parse(&x)));
    let legacy_path = legacy.as_ref().and_then(|l| l.as_ref().ok()).and_then(|l| l.env.get("PATH").cloned());
    Probe {
        answers: body.is_some(),
        answer_is_app: body.as_deref().is_some_and(handover::is_app_answer),
        ours,
        legacy,
        legacy_loaded: loaded(&paths.service_target(OLD_LABEL)),
        claude: find_claude(&paths.home, legacy_path.as_deref()),
    }
}

/// The options file, if there is one that reads.
pub fn existing_options(paths: &Paths) -> Option<ServerOptions> {
    serde_json::from_slice(&std::fs::read(paths.options()).ok()?).ok()
}

/// What a handover kept, when moving back to it is still possible: the kept
/// service file reads, its binary is there, and nothing has been installed
/// in their old places since (install.sh run again, say), which a move back
/// would otherwise have to replace.
pub fn kept(paths: &Paths) -> Option<handover::Kept> {
    let dir = paths.old_dir();
    let plist = handover::newest(&dir.join(format!("{OLD_LABEL}.plist")), Path::is_file)?;
    let old = Legacy::parse(&read_plist(&plist).ok()?).ok()?;
    let program = Path::new(&old.program);
    if paths.old_plist().exists() || program.exists() {
        return None;
    }
    let bin = handover::newest(&dir.join(program.file_name()?), Path::is_file)?;
    Some(handover::Kept { old, plist, bin })
}

/// The steps for a situation, or none when there is nothing to do.
pub fn plan_for(situation: &Situation, probe: &Probe, paths: &Paths) -> Vec<handover::Step> {
    match situation {
        Situation::Fresh => {
            let existing = existing_options(paths);
            handover::fresh_plan(paths, existing.as_ref(), &super::options::fresh(paths, probe.claude.as_deref()))
        }
        Situation::Handover(l) => handover::handover_plan(l, probe.legacy_loaded, paths),
        _ => Vec::new(),
    }
}

/// What the app would do here, in words, changing nothing: `--server-check`.
pub fn report(paths: &Paths) -> String {
    let p = probe(paths);
    let s = state::choose(&p, paths);
    let mut out = String::new();
    let line = |out: &mut String, k: &str, v: String| out.push_str(&format!("{k:<14} {v}\n"));
    line(&mut out, "server", paths.server_bin.as_ref().map(|b| b.display().to_string()).unwrap_or_else(|| "none (not running from kunai.app)".into()));
    line(&mut out, "port 8443", if p.answer_is_app { "the app's server answers".into() } else if p.answers { "a kunai answers".into() } else { "nothing answers".into() });
    line(&mut out, "app agent", format!("{:?} ({LABEL}; the system says {:?})", p.ours, appservice::status()));
    if let Some(b) = &paths.server_bin
        && !super::settled(b)
    {
        line(&mut out, "location", "not set up from here: move the app to Applications first".into());
    }
    line(
        &mut out,
        "install.sh",
        match &p.legacy {
            None => "no service file".into(),
            Some(Err(e)) => format!("unreadable: {e}"),
            Some(Ok(l)) => format!("{} {}, {}", l.program, l.args.join(" "), if p.legacy_loaded { "loaded" } else { "not loaded" }),
        },
    );
    line(&mut out, "claude", p.claude.clone().unwrap_or_else(|| "not found".into()));
    line(&mut out, "would", format!("{s:?}").split('(').next().unwrap_or_default().to_string());
    if let Situation::LeaveAlone(why) = &s {
        line(&mut out, "because", why.clone());
    }
    let steps = plan_for(&s, &p, paths);
    for (i, st) in steps.iter().enumerate() {
        out.push_str(&format!("  {}. {}\n", i + 1, st.describe()));
        if let handover::Step::WriteOptions { json, .. } = st {
            for l in json.lines() {
                out.push_str(&format!("       {l}\n"));
            }
        }
    }
    match kept(paths) {
        Some(k) => {
            line(&mut out, "old copy", format!("{} (Settings > App > Undo moves back to it)", paths.tilde(&paths.old_dir())));
            for (i, st) in handover::back_plan(&k, paths).iter().enumerate() {
                out.push_str(&format!("  {}. {}\n", i + 1, st.describe()));
            }
        }
        None if paths.old_dir().is_dir() => line(&mut out, "old copy", format!("{}, but nothing there to move back to", paths.tilde(&paths.old_dir()))),
        None => {}
    }
    out
}

/// The real machine, for handover::run.
pub struct Mac {
    pub paths: Paths,
}

/// What the person is told when their own switch is the reason.
pub const TURNED_OFF: &str = "kunai is switched off in System Settings > General > Login Items";

impl Sys for Mac {
    fn read(&mut self, p: &Path) -> Option<Vec<u8>> {
        std::fs::read(p).ok()
    }

    fn write(&mut self, p: &Path, body: &[u8]) -> Result<(), String> {
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, body).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, p).map_err(|e| e.to_string())
    }

    fn remove(&mut self, p: &Path) -> Result<(), String> {
        std::fs::remove_file(p).map_err(|e| e.to_string())
    }

    fn exists(&mut self, p: &Path) -> bool {
        p.exists()
    }

    fn rename(&mut self, from: &Path, to: &Path) -> Result<(), String> {
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::rename(from, to).map_err(|e| e.to_string())
    }

    fn launchctl(&mut self, args: &[&str]) -> Result<(), String> {
        launchctl(args)
    }

    fn loaded(&mut self, target: &str) -> bool {
        loaded(target)
    }

    fn register(&mut self) -> Result<(), String> {
        let target = self.paths.service_target(LABEL);
        match appservice::register() {
            Ok(()) if appservice::status() == Status::RequiresApproval => Err(TURNED_OFF.into()),
            Ok(()) => {
                // Started fresh, so it reads the options just written even
                // when it was already registered and running. A newly
                // registered agent can take a moment to reach launchd, and a
                // kickstart before then finds nothing to start, so it waits
                // for it (WaitReady starts it again if this still misses).
                let until = Instant::now() + Duration::from_secs(5);
                while !loaded(&target) && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(250));
                }
                let _ = launchctl(&["kickstart", "-k", &target]);
                Ok(())
            }
            Err(e) => {
                let Some(bin) = self.paths.server_bin.clone() else { return Err(e) };
                let plist = self.paths.fallback_plist();
                self.write_plain(&plist, fallback_plist(&bin, &self.paths.options()).as_bytes())
                    .map_err(|w| format!("{e}; and could not write {}: {w}", plist.display()))?;
                if let Err(b) = launchctl(&["bootstrap", &self.paths.domain(), &plist.display().to_string()]) {
                    let _ = std::fs::remove_file(&plist);
                    return Err(format!("{e}; and as a LaunchAgent: {b}"));
                }
                eprintln!("kunai: registered the server as a LaunchAgent ({}) because the system refused the app's way: {e}", plist.display());
                Ok(())
            }
        }
    }

    fn unregister(&mut self) -> Result<(), String> {
        let mut errs = Vec::new();
        if matches!(appservice::status(), Status::Enabled | Status::RequiresApproval)
            && let Err(e) = appservice::unregister()
        {
            errs.push(e);
        }
        let plist = self.paths.fallback_plist();
        if plist.is_file() {
            let _ = launchctl(&["bootout", &self.paths.service_target(LABEL)]);
            if let Err(e) = std::fs::remove_file(&plist) {
                errs.push(e.to_string());
            }
        }
        if errs.is_empty() { Ok(()) } else { Err(errs.join("; ")) }
    }

    fn stats(&mut self, url: &str) -> Option<String> {
        get(url)
    }

    fn listening(&mut self, addr: &str) -> bool {
        listening(addr)
    }

    fn pause(&mut self) {
        std::thread::sleep(Duration::from_millis(500));
    }
}

impl Mac {
    fn write_plain(&self, p: &Path, body: &[u8]) -> Result<(), String> {
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(p, body).map_err(|e| e.to_string())
    }
}

// Written in a Mac's paths and shell, which is the only place this runs.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn claude_is_looked_for_where_the_old_service_found_it_first() {
        let c = claude_candidates(Path::new("/Users/me"), Some("/opt/x/bin:/Users/me/.local/bin:"));
        assert_eq!(c[0], PathBuf::from("/opt/x/bin/claude"));
        assert_eq!(c[1], PathBuf::from("/Users/me/.local/bin/claude"));
        assert_eq!(c.iter().filter(|p| p.ends_with(".local/bin/claude")).count(), 1, "no repeats");
        assert!(c.contains(&PathBuf::from("/opt/homebrew/bin/claude")));
        assert!(claude_candidates(Path::new("/Users/me"), None)[0].starts_with("/Users/me/.local/bin"));
    }

    #[test]
    fn the_fallback_agent_points_into_the_app() {
        let xml = fallback_plist(Path::new("/Applications/kunai.app/Contents/MacOS/kunai-server"), Path::new("/Users/me/.kunai/server.json"));
        let v = plist::parse(&xml).unwrap();
        assert_eq!(v.get("Label").and_then(Value::as_str), Some(LABEL));
        assert_eq!(v.get("KeepAlive").and_then(Value::as_bool), Some(true));
        assert_eq!(v.get("RunAtLoad").and_then(Value::as_bool), Some(true));
        let args: Vec<&str> = v.get("ProgramArguments").and_then(Value::as_array).unwrap().iter().filter_map(Value::as_str).collect();
        assert_eq!(args, ["/Applications/kunai.app/Contents/MacOS/kunai-server", "-options-file", "/Users/me/.kunai/server.json"]);
    }

    #[test]
    fn a_slow_command_is_given_up_on() {
        let start = Instant::now();
        assert!(run_with_timeout(Command::new("/bin/sh").args(["-c", "sleep 5"]), Duration::from_millis(200)).is_none());
        assert!(start.elapsed() < Duration::from_secs(2));
        assert_eq!(run_with_timeout(Command::new("/bin/sh").args(["-c", "echo hi"]), Duration::from_secs(2)).as_deref(), Some("hi\n"));
    }
}
