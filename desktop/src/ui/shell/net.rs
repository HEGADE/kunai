// The REST calls only the frame makes: renaming, pinning, closing and deleting
// sessions, sharing, accounts, machines and folders (worktrees are in
// api/worktrees.rs). They live here rather than in api/rest.rs so the
// frame's endpoints stay beside the screens that use them; they are
// ordinary methods on the shared Client.
//
// Writes are sent with HTTP status checking off, so a refusal comes back with
// the server's own sentence ({"error": "..."}) instead of a bare status code:
// the server's words are what the person needs to see (a shared session cannot
// go Yolo, a running session cannot be deleted).

use crate::api::Client;
use crate::api::wire::Meta;
use anyhow::{Result, anyhow};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// GET /api/sessions/{id}/share, POST /api/shares: one share link.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Share {
    pub token: String,
    pub tier: String,
    pub expires_at: i64,
    pub url: String,
    pub reachable: bool,
    pub turns: i64,
    pub guest: Option<ShareGuest>,
    pub pending: Option<SharePending>,
    pub detail: ShareDetail,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ShareGuest {
    pub name: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct SharePending {
    pub code: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ShareDetail {
    #[serde(rename = "ToolInputs")]
    pub tool_inputs: bool,
}

/// GET /api/funnel: whether a public port can serve share links.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Funnel {
    pub free: Option<Vec<i64>>,
    pub in_use: std::collections::HashMap<String, String>,
    pub error: String,
}

/// GET /api/accounts: a Claude login on the machine.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Account {
    pub name: String,
    pub default: bool,
    pub ready: bool,
}

/// GET /api/machines: one machine of the fleet.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Machine {
    pub id: String,
    pub label: String,
    pub url: String,
    #[serde(rename = "self")]
    pub is_self: bool,
    /// What the hub knows now ("online", "offline", "unknown"; nothing from
    /// an older hub): see api/reach.rs. Only used until the machine's own
    /// poll answers.
    pub reach: String,
}

/// GET /api/browse/index: the folders under a machine's home, a few levels
/// deep, that the folder picker searches (fsbrowse/index.go has the bounds).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct FolderIndex {
    /// The machine's own home, so its paths read as "~".
    pub home: String,
    pub folders: Vec<IndexedFolder>,
    /// A walk still under way: what it has found so far.
    pub partial: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct IndexedFolder {
    pub path: String,
    pub name: String,
    pub repo: bool,
    pub branch: String,
    /// When its git state last changed (unix seconds).
    pub touched: i64,
}

/// GET /api/browse: a folder's listing.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Listing {
    pub path: String,
    pub parent: String,
    pub entries: Vec<DirEntry>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct DirEntry {
    pub name: String,
    pub path: String,
    pub dir: bool,
    /// A git checkout, and its branch (servers before the picker redesign
    /// send neither, which reads as a plain folder).
    pub repo: bool,
    pub branch: String,
}

/// GET /api/sessions/{id}/previews: a port the session's work is serving.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Preview {
    pub port: i64,
    pub command: String,
    pub local: bool,
    /// Where another device can open it, when it can.
    pub url: String,
    pub forwarding: bool,
    /// Dismissed for this session; sent so the card can say how many it holds back.
    pub hidden: bool,
}

/// What a provider session's model menu offers: the models it serves in the
/// current model's own family (a cross-family pick would rewrite the shared
/// provider mapping and send every Codex session to Grok), plus the current
/// one when the list came back without it, so the menu is never empty at the
/// moment somebody most needs to see what they are about to run.
pub fn provider_model_choices(current: &str, served: &[String]) -> Vec<String> {
    let fam: String = current.chars().take_while(|c| c.is_ascii_alphabetic()).collect::<String>().to_lowercase();
    let mut out: Vec<String> =
        served.iter().filter(|m| fam.is_empty() || m.to_lowercase().starts_with(&fam)).cloned().collect();
    if !current.is_empty() && !out.iter().any(|m| m == current) {
        out.insert(0, current.to_string());
    }
    out
}

fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

impl Client {
    /// One request, answered with the body on success and the server's reason
    /// on failure.
    fn request(&self, method: &str, path: &str, body: Option<Value>) -> Result<String> {
        self.request_within(method, path, body, 20)
    }

    fn fetch<T: DeserializeOwned>(&self, method: &str, path: &str, body: Option<Value>) -> Result<T> {
        let text = self.request(method, path, body)?;
        Ok(serde_json::from_str(&text)?)
    }

    /// PATCH /api/sessions/{id}: rename (an empty name clears it), pin,
    /// workspace, snooze. Works for a live session and a past one alike.
    pub fn patch_session(&self, id: &str, patch: Value) -> Result<()> {
        self.request("PATCH", &format!("/api/sessions/{id}"), Some(patch)).map(|_| ())
    }

    /// DELETE /api/sessions/{id}: ends the process, keeps the transcript.
    pub fn close_session(&self, id: &str) -> Result<()> {
        self.request("DELETE", &format!("/api/sessions/{id}"), None).map(|_| ())
    }

    /// DELETE /api/history/{id}: removes a past session for good.
    pub fn delete_history(&self, id: &str) -> Result<()> {
        self.request("DELETE", &format!("/api/history/{id}"), None).map(|_| ()).map_err(|e| {
            if e.to_string().contains("running") { anyhow!("Close the session before deleting it.") } else { e }
        })
    }

    /// Every past session, not just the newest few the sidebar polls.
    pub fn all_history(&self) -> Result<Vec<crate::api::wire::HistoryEntry>> {
        self.fetch("GET", "/api/history", None)
    }

    /// POST /api/sessions/{id}/account: moves the session to another account
    /// (the server copies the transcript and resumes under the same id).
    pub fn set_account(&self, id: &str, name: &str) -> Result<Meta> {
        self.fetch("POST", &format!("/api/sessions/{id}/account"), Some(json!({ "name": name })))
    }

    /// The same move with the model to run once there, in one respawn: a
    /// provider's model is saved onto the provider, a Claude tier is spawned.
    pub fn set_account_model(&self, id: &str, name: &str, model: &str) -> Result<Meta> {
        self.fetch("POST", &format!("/api/sessions/{id}/account"), Some(json!({ "name": name, "model": model })))
    }

    /// POST /api/sessions/{id}/provider-model: which upstream model a
    /// provider session runs on. The server respawns the session (same id, the
    /// conversation resumes) and saves the provider's new model.
    pub fn set_provider_model(&self, id: &str, model: &str) -> Result<Meta> {
        self.fetch("POST", &format!("/api/sessions/{id}/provider-model"), Some(json!({ "model": model })))
    }

    /// GET /api/providers/models?cli=: the model ids a provider can serve now.
    pub fn provider_models(&self, cli: &str) -> Result<Vec<String>> {
        Ok(self.fetch::<Option<Vec<String>>>("GET", &format!("/api/providers/models?cli={}", encode(cli)), None)?.unwrap_or_default())
    }

    pub fn accounts(&self) -> Result<Vec<Account>> {
        self.fetch("GET", "/api/accounts", None)
    }

    /// One account's quota (the server shells `claude /usage`, cached a minute).
    ///
    /// Given the server's whole budget: it allows the CLI 30 seconds, and an
    /// answer with no numbers then asks the CLI who is signed in (up to 15
    /// more). The usual 20 gave up first on a loaded machine, where `/usage`
    /// was measured at 18 seconds, and the card said "No answer" about an
    /// account whose numbers were on their way.
    pub fn usage_for(&self, cli: &str) -> Result<crate::api::wire::Usage> {
        let text = self.request_within("GET", &format!("/api/usage?cli={}", encode(cli)), None, 50)?;
        Ok(serde_json::from_str(&text)?)
    }

    pub fn machines(&self) -> Result<Vec<Machine>> {
        self.fetch("GET", "/api/machines", None)
    }

    pub fn browse(&self, path: &str) -> Result<Listing> {
        let q = if path.is_empty() { String::new() } else { format!("?path={}", encode(path)) };
        self.fetch("GET", &format!("/api/browse{q}"), None)
    }

    /// The folder index. A walk still under way is asked again a few times,
    /// briefly, before what it has found is taken as the answer.
    pub fn browse_index(&self) -> Result<FolderIndex> {
        let mut ix: FolderIndex = self.fetch("GET", "/api/browse/index", None)?;
        for _ in 0..6 {
            if !ix.partial {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(600));
            ix = self.fetch("GET", "/api/browse/index", None)?;
        }
        Ok(ix)
    }

    /// None when the session is not shared (a 404 is the ordinary answer).
    pub fn get_share(&self, id: &str) -> Result<Option<Share>> {
        match self.fetch::<Share>("GET", &format!("/api/sessions/{id}/share"), None) {
            Ok(s) if !s.token.is_empty() => Ok(Some(s)),
            Ok(_) => Ok(None),
            Err(e) if e.to_string().contains("404") || e.to_string().contains("not shared") => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn create_share(&self, spec: Value) -> Result<Share> {
        self.fetch("POST", "/api/shares", Some(spec))
    }

    pub fn approve_share(&self, token: &str, code: &str) -> Result<Share> {
        self.fetch("POST", &format!("/api/shares/{token}/approve/{}", encode(code)), None)
    }

    pub fn deny_share(&self, token: &str, unpair: bool) -> Result<Share> {
        let q = if unpair { "?unpair=1" } else { "" };
        self.fetch("POST", &format!("/api/shares/{token}/deny{q}"), None)
    }

    pub fn revoke_share(&self, token: &str) -> Result<()> {
        self.request("DELETE", &format!("/api/shares/{token}"), None).map(|_| ())
    }

    pub fn funnel(&self) -> Result<Funnel> {
        self.fetch("GET", "/api/funnel", None)
    }

    pub fn open_funnel(&self, port: i64) -> Result<Funnel> {
        self.fetch("POST", "/api/funnel", Some(json!({ "port": port })))
    }

    /// GET /api/sessions/{id}/previews: what the session is serving.
    pub fn previews(&self, id: &str) -> Result<Vec<Preview>> {
        Ok(self.fetch::<Option<Vec<Preview>>>("GET", &format!("/api/sessions/{id}/previews"), None)?.unwrap_or_default())
    }

    /// Share (POST) or stop sharing (DELETE) a port on the tailnet.
    pub fn forward_preview(&self, id: &str, port: i64, on: bool) -> Result<()> {
        self.request(if on { "POST" } else { "DELETE" }, &format!("/api/sessions/{id}/previews/{port}"), None).map(|_| ())
    }

    /// Dismisses a port from the card, or brings it back. Hiding a shared one
    /// stops the sharing first, server-side.
    pub fn hide_preview(&self, id: &str, port: i64, hidden: bool) -> Result<()> {
        self.request("PATCH", &format!("/api/sessions/{id}/previews/{port}"), Some(json!({ "hidden": hidden }))).map(|_| ())
    }

    /// POST /api/schedule: a prompt armed for later.
    pub fn create_schedule(&self, job: Value) -> Result<()> {
        self.request("POST", "/api/schedule", Some(job)).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-request server on a free loopback port: answers `reply` as JSON
    /// and hands back the request it read (request line, headers, body).
    pub(crate) fn serve_once(status: u16, reply: &'static str) -> (String, std::thread::JoinHandle<String>) {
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

    #[test]
    fn a_provider_model_switch_names_the_session_and_the_model() {
        let (base, h) = serve_once(200, r#"{"id":"s1","cli":"Codex","state":"starting"}"#);
        let meta = Client::new(&base).set_provider_model("s1", "gpt-5.4-mini").unwrap();
        assert_eq!((meta.id.as_str(), meta.cli.as_str()), ("s1", "Codex"));
        let req = h.join().unwrap();
        assert!(req.starts_with("POST /api/sessions/s1/provider-model HTTP/1.1\r\n"), "{req}");
        let body = &req[req.find("\r\n\r\n").unwrap() + 4..];
        assert_eq!(serde_json::from_str::<Value>(body).unwrap(), json!({ "model": "gpt-5.4-mini" }));
    }

    // A pick in another provider's group is one request naming both.
    #[test]
    fn a_move_with_a_model_is_one_request() {
        let (base, h) = serve_once(200, r#"{"id":"s1","cli":"GLM","state":"starting"}"#);
        let meta = Client::new(&base).set_account_model("s1", "GLM", "glm-5.4").unwrap();
        assert_eq!(meta.cli, "GLM");
        let req = h.join().unwrap();
        assert!(req.starts_with("POST /api/sessions/s1/account HTTP/1.1\r\n"), "{req}");
        let body = &req[req.find("\r\n\r\n").unwrap() + 4..];
        assert_eq!(serde_json::from_str::<Value>(body).unwrap(), json!({ "name": "GLM", "model": "glm-5.4" }));
    }

    #[test]
    fn provider_model_choices_keep_the_family_and_the_current_one() {
        let served = ["gpt-5.5", "gpt-5.4-mini", "grok-4.5"].map(String::from).to_vec();
        assert_eq!(provider_model_choices("gpt-5.5", &served), ["gpt-5.5", "gpt-5.4-mini"]);
        // A list that came back without the current model still offers it.
        assert_eq!(provider_model_choices("gpt-6", &[]), ["gpt-6"]);
    }

    #[test]
    fn paths_are_encoded() {
        assert_eq!(encode("/home/me/a b"), "/home/me/a%20b");
        assert_eq!(encode("work & play"), "work%20%26%20play");
    }
}
