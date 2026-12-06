// Worktrees: a checkout of its own for a session, so an agent can work on a
// branch beside the main checkout without touching it (git's own worktree
// feature). The calls and shapes mirror the web's lib/worktrees.ts and the
// server's internal/server/worktrees_api.go; the sentences a refusal turns
// into live here too, so the screens only ever show words.
//
//   GET    /api/worktrees            every worktree kunai made, with status
//   POST   /api/worktrees            make one (returns its path)
//   DELETE /api/worktrees?path=      remove one and its branch
//   GET    /api/worktrees/repo       can this folder hold one at all
//   GET    /api/worktrees/branches   where one can be cut from
//   GET    /api/worktrees/setup      what will run in a new one, and why
//   POST   /api/worktrees/merge      land the branch on its base
//   POST   /api/worktrees/pr         push it and open a pull request

use super::Client;
use super::rest::query_escape;
use anyhow::{Result, anyhow};
use serde::Deserialize;
use serde_json::{Value, json};

/// GET /api/worktrees/branches: where a worktree can be cut from.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Branches {
    pub refs: Vec<BranchRef>,
    pub default: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct BranchRef {
    pub name: String,
    pub current: bool,
}

/// GET /api/worktrees/setup: the command a new worktree runs before the agent
/// may touch it. Shown before anything is made, because it is arbitrary shell
/// run with the server's privileges.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct SetupProposal {
    pub command: String,
    /// "project" (the repository's kunai.json, or this machine's remembered
    /// one), "suggested" (read off a lockfile) or "none".
    pub source: String,
    /// The evidence: "package-lock.json", "this machine".
    pub why: String,
}

impl SetupProposal {
    /// The line the new-session screen shows, or None when nothing will run.
    pub fn line(&self) -> Option<String> {
        if self.command.trim().is_empty() || self.source == "none" {
            return None;
        }
        Some(self.command.clone())
    }
}

/// GET /api/worktrees: a checkout kunai made for a session.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Worktree {
    pub path: String,
    pub repo: String,
    pub branch: String,
    pub base: String,
    pub setup: WorktreeSetup,
    pub shared: Vec<String>,
    pub status: Option<WorktreeStatus>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct WorktreeSetup {
    pub state: String,
    pub command: String,
    pub output: String,
    pub exit_code: i64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct WorktreeStatus {
    pub ahead: i64,
    pub behind: i64,
    pub dirty: i64,
    pub files: Option<Vec<String>>,
}

/// POST /api/worktrees/merge's answer.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct MergeResult {
    pub base: String,
    pub commits: i64,
    pub already_merged: bool,
}

/// What a new worktree is asked for with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewWorktree {
    pub repo: String,
    /// The branch to cut from; "" is the repository's default.
    pub base: String,
    /// What to call it; "" names it from the first message.
    pub name: String,
}

impl Worktree {
    /// "kunai/fix-login" -> "fix-login".
    pub fn branch_name(&self) -> &str {
        self.branch.strip_prefix("kunai/").unwrap_or(&self.branch)
    }

    /// The base without a remote: "origin/main" -> "main".
    pub fn base_name(&self) -> &str {
        self.base.strip_prefix("origin/").unwrap_or(&self.base)
    }

    pub fn setup_failed(&self) -> bool {
        matches!(self.setup.state.as_str(), "failed" | "timed_out")
    }

    pub fn setup_running(&self) -> bool {
        self.setup.state == "running"
    }

    /// The one line about where it stands, leading with whatever most needs
    /// acting on (the web's summarise). Empty when there is nothing to say:
    /// "no changes yet" is not news.
    pub fn summary(&self) -> String {
        if self.setup_running() {
            return "Preparing\u{2026}".into();
        }
        if self.setup_failed() {
            return "Setup failed".into();
        }
        let Some(st) = &self.status else { return String::new() };
        let mut parts = Vec::new();
        if st.ahead > 0 {
            parts.push(format!("{} ahead", st.ahead));
        }
        if st.behind > 0 {
            parts.push(format!("{} behind", st.behind));
        }
        if st.dirty > 0 {
            parts.push(format!("{} uncommitted", st.dirty));
        }
        parts.join(" \u{b7} ")
    }

    /// Whether there is anything to merge or open a pull request for.
    pub fn can_land(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.ahead > 0)
    }

    /// Nothing would be lost by removing it: no unmerged commits and nothing
    /// uncommitted.
    pub fn clean(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.ahead == 0 && s.dirty == 0)
    }

    /// Uncommitted changes a merge would leave behind: a merge lands commits,
    /// so work the agent never committed stays in the worktree.
    pub fn left_behind(&self) -> Option<String> {
        let st = self.status.as_ref()?;
        (st.dirty > 0 && st.ahead > 0).then(|| {
            format!(
                "{} uncommitted change{} will stay behind; ask the agent to commit {} first.",
                st.dirty,
                plural(st.dirty),
                if st.dirty == 1 { "it" } else { "them" }
            )
        })
    }

    /// What removing it would throw away, named, because "are you sure" is
    /// not a question anyone can answer.
    pub fn loss(&self) -> String {
        let Some(st) = &self.status else { return String::new() };
        let mut parts = Vec::new();
        if st.ahead > 0 {
            parts.push(format!("{} unmerged commit{}", st.ahead, plural(st.ahead)));
        }
        if st.dirty > 0 {
            parts.push(format!("{} uncommitted change{}", st.dirty, plural(st.dirty)));
        }
        if parts.is_empty() { String::new() } else { format!(", losing {}", parts.join(" and ")) }
    }
}

fn plural(n: i64) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// What the server will call the branch, shown while a name is typed (the
/// web's slugPreview). Only a preview: the server slugs it and resolves
/// collisions.
pub fn slug_preview(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// A failed worktree action as a title and what to do about it. The server's
/// sentence is specific but written for one situation at a time; here it is
/// turned into the step that gets you unstuck, naming the folder to do it in.
pub fn explain(action: &str, err: &str, wt: Option<&Worktree>) -> (String, String) {
    let lower = err.to_lowercase();
    let main = wt.map(|w| w.repo.as_str()).filter(|r| !r.is_empty()).unwrap_or("the main checkout");
    let base = wt.map(|w| w.base_name().to_string()).filter(|b| !b.is_empty()).unwrap_or_else(|| "its base".into());
    let title = match action {
        "merge" => "Could not merge",
        "pr" => "Could not open a pull request",
        "create" => "Could not make the worktree",
        _ => "Could not remove the worktree",
    };
    let detail = if lower.contains("conflict") {
        // git's first line is often "Auto-merging x", which names a file
        // without saying it is the one in conflict; only a named conflict is
        // worth repeating.
        let what = err
            .split("Merge conflict in ")
            .nth(1)
            .map(|f| f.split([' ', '(', '\n']).next().unwrap_or("").trim().to_string())
            .filter(|f| !f.is_empty())
            .map(|f| format!("{f} changed on both sides. "))
            .unwrap_or_default();
        return (
            "The merge stopped on a conflict".into(),
            format!("{what}It is left in {main} for you: resolve it and commit there, or run git merge --abort to undo it."),
        );
    } else if lower.contains("uncommitted changes") {
        format!("{main} has uncommitted changes. Commit or stash them there, then try again. Nothing was changed.")
    } else if lower.contains("switch it to") || lower.contains("not on the base") {
        // "it is on \"feature\", switch it to \"main\" to merge"
        let on = err.split('"').nth(1).unwrap_or("another branch");
        format!("{main} is on {on}. Switch it to {base} there, then merge again. Nothing was changed.")
    } else if lower.contains("close the session") {
        "A session is still working in it. Close that session first, then remove the worktree.".into()
    } else if lower.contains("modified or untracked") {
        "It has changes git would lose. Use Discard to throw them away, or ask the agent to commit them.".into()
    } else if lower.contains("gh is not installed") {
        "The machine needs the GitHub CLI (gh), signed in, to open a pull request. Merge works without it.".into()
    } else if lower.contains("push failed") {
        format!("{err}. Check the machine can push to the repository's remote.")
    } else if lower.contains("not a git repository") {
        "That folder is not a git repository, so it cannot hold a worktree. Start in this checkout instead.".into()
    } else {
        err.to_string()
    };
    (title.into(), detail)
}

impl Client {
    fn wt_fetch<T: serde::de::DeserializeOwned>(&self, method: &str, path: &str, body: Option<Value>, secs: u64) -> Result<T> {
        let text = self.request_within(method, path, body, secs)?;
        let text = if text.trim().is_empty() { "null" } else { text.as_str() };
        Ok(serde_json::from_str(text)?)
    }

    /// Whether a folder can hold a worktree (a single git rev-parse).
    pub fn is_repo(&self, path: &str) -> bool {
        self.wt_fetch::<Value>("GET", &format!("/api/worktrees/repo?path={}", query_escape(path)), None, 20)
            .ok()
            .and_then(|v| v.get("repo").and_then(|r| r.as_bool()))
            .unwrap_or(false)
    }

    pub fn branches(&self, repo: &str) -> Result<Branches> {
        self.wt_fetch("GET", &format!("/api/worktrees/branches?repo={}", query_escape(repo)), None, 20)
    }

    pub fn worktree_setup(&self, repo: &str) -> Result<SetupProposal> {
        self.wt_fetch("GET", &format!("/api/worktrees/setup?repo={}", query_escape(repo)), None, 20)
    }

    /// POST /api/worktrees: a checkout of its own; returns its path, which the
    /// new session is then created in. The setup is left to the repository
    /// (what /setup showed), so nothing unseen is remembered on its behalf.
    pub fn create_worktree(&self, new: &NewWorktree, prompt: &str) -> Result<String> {
        let mut body = json!({ "repo": new.repo, "prompt": prompt });
        if !new.base.is_empty() {
            body["base"] = json!(new.base);
        }
        if !new.name.trim().is_empty() {
            body["name"] = json!(new.name.trim());
        }
        let v: Value = self.wt_fetch("POST", "/api/worktrees", Some(body), 30)?;
        v.get("path").and_then(|p| p.as_str()).map(str::to_string).ok_or_else(|| anyhow!("the server made no worktree"))
    }

    /// GET /api/worktrees, narrowed to the one a session works in.
    pub fn worktree_at(&self, cwd: &str) -> Result<Option<Worktree>> {
        let all: Option<Vec<Worktree>> = self.wt_fetch("GET", "/api/worktrees", None, 20)?;
        Ok(all.unwrap_or_default().into_iter().find(|w| w.path == cwd))
    }

    /// POST /api/worktrees/merge: the branch into the base it was cut from.
    pub fn merge_worktree(&self, path: &str) -> Result<MergeResult> {
        self.wt_fetch("POST", "/api/worktrees/merge", Some(json!({ "path": path })), 120)
    }

    /// POST /api/worktrees/pr: the server pushes the branch and opens a pull
    /// request with the machine's own gh; returns its URL. Pushing and gh can
    /// take a while, hence the longer wait.
    pub fn pull_request_worktree(&self, path: &str) -> Result<String> {
        let v: Value = self.wt_fetch("POST", "/api/worktrees/pr", Some(json!({ "path": path })), 180)?;
        Ok(v.get("url").and_then(|u| u.as_str()).unwrap_or_default().to_string())
    }

    /// DELETE /api/worktrees: removes the checkout and its branch. `force`
    /// throws away unmerged commits and uncommitted changes.
    pub fn delete_worktree(&self, path: &str, force: bool) -> Result<()> {
        let q = if force { "&force=1" } else { "" };
        self.request_within("DELETE", &format!("/api/worktrees?path={}{q}", query_escape(path)), None, 30).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-request server on a free loopback port: answers `reply` and
    /// hands back the request it read.
    fn serve_once(status: u16, reply: &'static str) -> (String, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = s.read(&mut chunk).unwrap();
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(end) = text.find("\r\n\r\n") {
                    let len = text[..end]
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                        .unwrap_or(0);
                    if buf.len() >= end + 4 + len || n == 0 {
                        break;
                    }
                }
            }
            let resp = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len());
            s.write_all(resp.as_bytes()).unwrap();
            String::from_utf8_lossy(&buf).to_string()
        });
        (base, h)
    }

    fn body_of(req: &str) -> Value {
        serde_json::from_str(&req[req.find("\r\n\r\n").unwrap() + 4..]).unwrap()
    }

    #[test]
    fn a_pull_request_is_asked_for_by_worktree_path() {
        let (base, h) = serve_once(200, r#"{"url":"https://github.com/o/r/pull/7"}"#);
        let url = Client::new(&base).pull_request_worktree("/tmp/agent-rest/wt/fix one").unwrap();
        assert_eq!(url, "https://github.com/o/r/pull/7");
        let req = h.join().unwrap();
        assert!(req.starts_with("POST /api/worktrees/pr HTTP/1.1\r\n"), "{req}");
        assert_eq!(body_of(&req), json!({ "path": "/tmp/agent-rest/wt/fix one" }));
    }

    #[test]
    fn a_refused_pull_request_says_why() {
        let (base, h) = serve_once(412, r#"{"error":"gh is not installed on this machine"}"#);
        let err = Client::new(&base).pull_request_worktree("/x").unwrap_err();
        assert_eq!(err.to_string(), "gh is not installed on this machine");
        h.join().unwrap();
    }

    // A name is sent only when one was typed; otherwise the server names the
    // branch from the first message.
    #[test]
    fn a_new_worktree_sends_its_name_and_base() {
        let (base, h) = serve_once(200, r#"{"path":"/r/.wt/fix-login"}"#);
        let new = NewWorktree { repo: "/r".into(), base: "dev".into(), name: " Fix login ".into() };
        assert_eq!(Client::new(&base).create_worktree(&new, "fix the login").unwrap(), "/r/.wt/fix-login");
        let req = h.join().unwrap();
        assert!(req.starts_with("POST /api/worktrees HTTP/1.1\r\n"), "{req}");
        assert_eq!(body_of(&req), json!({ "repo": "/r", "base": "dev", "name": "Fix login", "prompt": "fix the login" }));

        let (base, h) = serve_once(200, r#"{"path":"/r/.wt/x"}"#);
        Client::new(&base).create_worktree(&NewWorktree { repo: "/r".into(), ..Default::default() }, "").unwrap();
        assert_eq!(body_of(&h.join().unwrap()), json!({ "repo": "/r", "prompt": "" }));
    }

    #[test]
    fn worktree_lines() {
        let mut w = Worktree { branch: "kunai/fix-login".into(), ..Default::default() };
        assert_eq!(w.branch_name(), "fix-login");
        assert_eq!(w.summary(), "");
        w.status = Some(WorktreeStatus { ahead: 1, dirty: 2, ..Default::default() });
        assert_eq!(w.summary(), "1 ahead \u{b7} 2 uncommitted");
        assert_eq!(w.loss(), ", losing 1 unmerged commit and 2 uncommitted changes");
        assert_eq!(w.left_behind().unwrap(), "2 uncommitted changes will stay behind; ask the agent to commit them first.");
        assert!(w.can_land() && !w.clean());
        w.setup.state = "failed".into();
        assert_eq!(w.summary(), "Setup failed");
        // Merged, with only uncommitted work left: still a sentence.
        w.status = Some(WorktreeStatus { dirty: 1, ..Default::default() });
        assert_eq!(w.loss(), ", losing 1 uncommitted change");
    }

    #[test]
    fn slugs_preview_what_the_server_will_call_it() {
        assert_eq!(slug_preview("  Fix the Login page! "), "fix-the-login-page");
        assert_eq!(slug_preview("--"), "");
    }

    #[test]
    fn setup_lines_only_name_something_that_will_run() {
        let p = SetupProposal { command: "npm ci".into(), source: "suggested".into(), why: "package-lock.json".into() };
        assert_eq!(p.line().as_deref(), Some("npm ci"));
        assert_eq!(SetupProposal { source: "none".into(), ..Default::default() }.line(), None);
    }

    // Each refusal becomes the step that gets you unstuck, in the folder it
    // has to be taken in.
    #[test]
    fn refusals_say_what_to_do() {
        let wt = Worktree { repo: "/home/me/app".into(), base: "origin/main".into(), ..Default::default() };
        let (t, d) = explain("merge", "the main checkout has uncommitted changes; commit or stash them first", Some(&wt));
        assert_eq!(t, "Could not merge");
        assert_eq!(d, "/home/me/app has uncommitted changes. Commit or stash them there, then try again. Nothing was changed.");

        let (t, d) = explain("merge", "merge stopped on a conflict: CONFLICT (content): Merge conflict in a.txt", Some(&wt));
        assert_eq!(t, "The merge stopped on a conflict");
        assert!(d.starts_with("a.txt changed on both sides. It is left in /home/me/app"), "{d}");
        assert!(d.contains("git merge --abort"), "{d}");
        // git's own first line, when it names no conflict, is not repeated.
        let (_, d) = explain("merge", "merge stopped on a conflict: Auto-merging login.txt (+2 more)", Some(&wt));
        assert!(d.starts_with("It is left in /home/me/app for you"), "{d}");

        let (_, d) = explain("merge", "the main checkout is not on the base branch: it is on \"feature\", switch it to \"main\" to merge", Some(&wt));
        assert_eq!(d, "/home/me/app is on feature. Switch it to main there, then merge again. Nothing was changed.");

        let (t, d) = explain("remove", "something odd", None);
        assert_eq!((t.as_str(), d.as_str()), ("Could not remove the worktree", "something odd"));
    }
}
