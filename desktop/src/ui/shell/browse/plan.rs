// The folder picker's decisions, kept apart from drawing so they can be
// tested: which machine to ask and where to start, what a failure means in
// words, which folders to offer as recent, and what a typed path refers to.

/// The parent of a path ("" for a bare name).
pub fn parent(path: &str) -> String {
    let p = path.trim_end_matches('/');
    match p.rfind('/') {
        Some(0) => "/".into(),
        Some(i) => p[..i].into(),
        None => String::new(),
    }
}

/// The last segment of a path, or "/" for the root.
pub fn leaf(path: &str) -> String {
    crate::api::chat::project_name(path).unwrap_or_else(|| "/".into())
}

/// Where a picker opens and which machine it asks. Both come from the same
/// place: a session's folder is a path on the session's machine, so asking any
/// other machine to list it is asking about a folder it does not have (on a
/// Mac, a Linux session's `/home/ninja/coding` is "no such file or directory").
#[derive(Debug, PartialEq, Eq)]
pub struct Start {
    /// The fleet key of the machine to list on ("" is the hub).
    pub machine: String,
    /// The folder to open first; "" is that machine's home.
    pub path: String,
}

/// Adding a project: the open session's machine, beside its folder.
pub fn for_session(session_machine: &str, session_cwd: &str) -> Start {
    Start { machine: session_machine.to_string(), path: parent(session_cwd) }
}

/// A new session: the machine it will start on, beside the folder chosen so far.
pub fn for_new_session(target: &str, chosen: Option<&str>) -> Start {
    Start { machine: target.to_string(), path: chosen.map(parent).unwrap_or_default() }
}

/// Why a folder could not be listed, read from the server's refusal. Old
/// servers only send the operating system's sentence, so this reads that
/// rather than a status code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    Missing,
    NoAccess,
    NotFolder,
    Unreachable,
    Other(String),
}

pub fn classify(err: &str) -> Problem {
    let e = err.to_lowercase();
    if e.starts_with("could not reach") || e.contains("connection refused") || e.contains("timed out") {
        Problem::Unreachable
    } else if e.contains("no such file") || e.contains("cannot find") {
        Problem::Missing
    } else if e.contains("permission denied") || e.contains("operation not permitted") || e.contains("access is denied") {
        Problem::NoAccess
    } else if e.contains("not a directory") {
        Problem::NotFolder
    } else {
        Problem::Other(err.trim().to_string())
    }
}

/// One plain sentence for a failure. `typed` is a path somebody entered, which
/// may never have existed; otherwise it is one kunai went to on its own.
pub fn explain(p: &Problem, path: &str, machine: &str, typed: bool) -> String {
    let name = leaf(path);
    match p {
        Problem::Missing if typed => format!("There is no folder at {path} on {machine}."),
        Problem::Missing => format!("{name} isn't on {machine} any more."),
        Problem::NoAccess => format!("{machine} doesn't let kunai open {name}."),
        Problem::NotFolder => format!("{name} is a file, not a folder."),
        Problem::Unreachable => format!("{machine} isn't answering right now."),
        Problem::Other(_) => format!("{name} couldn't be opened on {machine}."),
    }
}

/// Whether a failure is worth retrying as is (as opposed to going elsewhere).
pub fn retryable(p: &Problem) -> bool {
    matches!(p, Problem::Unreachable | Problem::Other(_))
}

/// What a typed path refers to.
#[derive(Debug, PartialEq, Eq)]
pub enum Typed {
    /// Under the machine's home: the rest after `~/` ("" for home itself).
    Home(String),
    Path(String),
}

/// A typed path, relative ones taken from the folder being shown.
pub fn resolve_typed(text: &str, current: &str) -> Option<Typed> {
    // A pasted path often carries a doubled slash; it names the same folder.
    let mut collapsed = String::with_capacity(text.len());
    for c in text.trim().chars() {
        if !(c == '/' && collapsed.ends_with('/')) {
            collapsed.push(c);
        }
    }
    let t = collapsed.as_str();
    if t.is_empty() {
        return None;
    }
    if t == "~" {
        return Some(Typed::Home(String::new()));
    }
    if let Some(rest) = t.strip_prefix("~/") {
        return Some(Typed::Home(rest.trim_end_matches('/').to_string()));
    }
    if t.starts_with('/') {
        let p = t.trim_end_matches('/');
        return Some(Typed::Path(if p.is_empty() { "/".into() } else { p.into() }));
    }
    let base = current.trim_end_matches('/');
    Some(Typed::Path(format!("{base}/{}", t.trim_end_matches('/'))))
}

/// A folder offered before browsing: one the sessions on this machine
/// already worked in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recent {
    pub path: String,
    pub branch: String,
    /// Known to be a checkout: the session reported it as its repository.
    pub repo: bool,
}

/// One session as the recent list reads it: its machine, where it worked
/// (repo, project, cwd: the most specific claim first), and its branch.
pub struct Worked<'a> {
    pub machine: &'a str,
    pub paths: [&'a str; 3],
    pub branch: &'a str,
}

/// The codebases sessions on `machine` worked in, newest first (the input is
/// in that order: live sessions, then the past ones newest first), without
/// the folders in `skip` and at most `limit`. A session on another machine is
/// never offered: its folder is a path over there.
pub fn recent<'a>(sessions: impl IntoIterator<Item = Worked<'a>>, machine: &str, skip: &[&str], limit: usize) -> Vec<Recent> {
    let mut out: Vec<Recent> = Vec::new();
    for s in sessions {
        if s.machine != machine {
            continue;
        }
        let Some((i, path)) = s.paths.into_iter().enumerate().find(|(_, p)| !p.is_empty()) else { continue };
        let path = path.trim_end_matches('/');
        if path.is_empty() || skip.iter().any(|k| k.trim_end_matches('/') == path) || out.iter().any(|r| r.path == path) {
            continue;
        }
        out.push(Recent { path: path.to_string(), branch: s.branch.to_string(), repo: i == 0 || !s.branch.is_empty() });
        if out.len() >= limit {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        assert_eq!(parent("/home/me/kunai/"), "/home/me");
        assert_eq!(parent("/home"), "/");
        assert_eq!(leaf("/home/me/kunai"), "kunai");
        assert_eq!(leaf("/"), "/");
    }

    // The bug: the open session lives on linux while the app's own machine is
    // a Mac. The listing must be asked of linux, beside the session's folder,
    // never of the machine new sessions happen to start on.
    #[test]
    fn a_session_is_browsed_on_its_own_machine() {
        let s = for_session("linux", "/home/ninja/coding/kunai");
        assert_eq!(s, Start { machine: "linux".into(), path: "/home/ninja/coding".into() });
        // A session that has not said where it is yet opens at that machine's home.
        assert_eq!(for_session("linux", ""), Start { machine: "linux".into(), path: String::new() });
        assert_eq!(for_new_session("", Some("/Users/me/code/app")).path, "/Users/me/code");
        assert_eq!(for_new_session("mac", None), Start { machine: "mac".into(), path: String::new() });
    }

    #[test]
    fn failures_are_read_and_said_plainly() {
        let missing = classify("open /home/ninja/coding: no such file or directory");
        assert_eq!(missing, Problem::Missing);
        assert_eq!(explain(&missing, "/home/ninja/coding", "linux", false), "coding isn't on linux any more.");
        assert_eq!(explain(&missing, "/srv/x", "linux", true), "There is no folder at /srv/x on linux.");
        assert_eq!(classify("open /root: permission denied"), Problem::NoAccess);
        assert_eq!(classify("readdirent /etc/hosts: not a directory"), Problem::NotFolder);
        assert_eq!(classify("Could not reach http://x:8443: connection refused"), Problem::Unreachable);
        assert!(retryable(&Problem::Unreachable));
        assert!(!retryable(&Problem::Missing));
        assert!(matches!(classify("HTTP 500"), Problem::Other(_)));
    }

    #[test]
    fn typed_paths() {
        assert_eq!(resolve_typed("  ", "/a"), None);
        assert_eq!(resolve_typed("~", "/a"), Some(Typed::Home(String::new())));
        assert_eq!(resolve_typed("~/code/", "/a"), Some(Typed::Home("code".into())));
        assert_eq!(resolve_typed("/srv/app/", "/a"), Some(Typed::Path("/srv/app".into())));
        assert_eq!(resolve_typed("/", "/a"), Some(Typed::Path("/".into())));
        assert_eq!(resolve_typed("//srv//app", "/a"), Some(Typed::Path("/srv/app".into())));
        assert_eq!(resolve_typed("kunai", "/home/me/"), Some(Typed::Path("/home/me/kunai".into())));
    }

    #[test]
    fn recent_stays_on_the_machine_and_skips_what_is_in_play() {
        let w = |machine, repo, cwd, branch| Worked { machine, paths: [repo, "", cwd], branch };
        let sessions = vec![
            w("linux", "/home/me/kunai", "/home/me/kunai/web", "main"),
            w("mac", "/Users/me/app", "/Users/me/app", "dev"),
            w("linux", "", "/home/me/notes", ""),
            w("linux", "/home/me/kunai", "/home/me/kunai", "main"),
            w("linux", "", "/home/me/site/", "live"),
            w("linux", "", "", ""),
        ];
        let got = recent(sessions, "linux", &["/home/me/notes"], 5);
        let paths: Vec<_> = got.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(paths, ["/home/me/kunai", "/home/me/site"]);
        assert_eq!(got[0].branch, "main");
        assert!(got[0].repo);
        assert!(got[1].repo, "a branch means a checkout");
    }
}
