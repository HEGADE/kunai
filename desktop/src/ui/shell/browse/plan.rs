// The folder picker's decisions, kept apart from drawing so they can be
// tested: what a failure means in words, and which folders to offer as
// recent. What a query matches and what a typed path refers to is search.rs.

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

/// A folder offered before anything is typed: one the sessions on this
/// machine already worked in.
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

    #[test]
    fn failures_are_read_and_said_plainly() {
        let missing = classify("open /home/ninja/coding: no such file or directory");
        assert_eq!(missing, Problem::Missing);
        assert_eq!(explain(&missing, "/home/ninja/coding", "linux", false), "coding isn't on linux any more.");
        assert_eq!(explain(&missing, "/srv/x", "linux", true), "There is no folder at /srv/x on linux.");
        assert_eq!(classify("open /root: permission denied"), Problem::NoAccess);
        assert_eq!(classify("readdirent /etc/hosts: not a directory"), Problem::NotFolder);
        assert_eq!(classify("Could not reach http://x:8443: connection refused"), Problem::Unreachable);
        assert!(matches!(classify("HTTP 500"), Problem::Other(_)));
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
