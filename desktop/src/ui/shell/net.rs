// The REST calls only the frame makes: renaming, pinning, closing and deleting
// sessions, sharing, accounts, machines, folders and worktrees. They live here
// rather than in api/rest.rs so the frame's endpoints stay beside the screens
// that use them; they are ordinary methods on the shared Client.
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
use std::time::Duration;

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
}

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

/// The server's own sentence for a refusal, else the status.
fn refusal(status: u16, body: &str) -> anyhow::Error {
    let said = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
        .or_else(|| {
            let t = body.trim();
            (!t.is_empty() && t.len() < 300 && !t.starts_with('<')).then(|| t.to_string())
        });
    anyhow!(said.unwrap_or_else(|| format!("HTTP {status}")))
}

impl Client {
    /// One request, answered with the body on success and the server's reason
    /// on failure.
    fn request(&self, method: &str, path: &str, body: Option<Value>) -> Result<String> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .http_status_as_error(false)
            .build()
            .into();
        let url = format!("{}{}", self.base(), path);
        let res = match (method, body) {
            ("GET", _) => agent.get(&url).call(),
            ("DELETE", _) => agent.delete(&url).call(),
            ("PATCH", Some(b)) => agent.patch(&url).send_json(b),
            ("PATCH", None) => agent.patch(&url).send_empty(),
            (_, Some(b)) => agent.post(&url).send_json(b),
            (_, None) => agent.post(&url).send_empty(),
        };
        let mut res = res.map_err(|e| anyhow!("Could not reach {}: {e}", self.base()))?;
        let status = res.status().as_u16();
        let text = res.body_mut().with_config().limit(64 << 20).read_to_string().unwrap_or_default();
        if !(200..300).contains(&status) {
            return Err(refusal(status, &text));
        }
        Ok(text)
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

    pub fn accounts(&self) -> Result<Vec<Account>> {
        self.fetch("GET", "/api/accounts", None)
    }

    /// One account's quota (the server shells `claude /usage`, cached a minute).
    pub fn usage_for(&self, cli: &str) -> Result<crate::api::wire::Usage> {
        self.fetch("GET", &format!("/api/usage?cli={}", encode(cli)), None)
    }

    pub fn machines(&self) -> Result<Vec<Machine>> {
        self.fetch("GET", "/api/machines", None)
    }

    pub fn browse(&self, path: &str) -> Result<Listing> {
        let q = if path.is_empty() { String::new() } else { format!("?path={}", encode(path)) };
        self.fetch("GET", &format!("/api/browse{q}"), None)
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

    pub fn is_repo(&self, path: &str) -> bool {
        self.fetch::<Value>("GET", &format!("/api/worktrees/repo?path={}", encode(path)), None)
            .ok()
            .and_then(|v| v.get("repo").and_then(|r| r.as_bool()))
            .unwrap_or(false)
    }

    pub fn branches(&self, repo: &str) -> Result<Branches> {
        self.fetch("GET", &format!("/api/worktrees/branches?repo={}", encode(repo)), None)
    }

    /// POST /api/worktrees: a checkout of its own; returns its path, which the
    /// new session is then created in.
    pub fn create_worktree(&self, repo: &str, base: &str, prompt: &str) -> Result<String> {
        let mut body = json!({ "repo": repo, "prompt": prompt });
        if !base.is_empty() {
            body["base"] = json!(base);
        }
        let v: Value = self.fetch("POST", "/api/worktrees", Some(body))?;
        v.get("path").and_then(|p| p.as_str()).map(str::to_string).ok_or_else(|| anyhow!("the server made no worktree"))
    }

    /// POST /api/schedule: a prompt armed for later.
    pub fn create_schedule(&self, job: Value) -> Result<()> {
        self.request("POST", "/api/schedule", Some(job)).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_say_what_the_server_said() {
        assert_eq!(refusal(409, r#"{"error":"session is running; close it first"}"#).to_string(), "session is running; close it first");
        assert_eq!(refusal(500, "").to_string(), "HTTP 500");
        assert_eq!(refusal(400, "bad tier\n").to_string(), "bad tier");
    }

    #[test]
    fn paths_are_encoded() {
        assert_eq!(encode("/home/me/a b"), "/home/me/a%20b");
        assert_eq!(encode("work & play"), "work%20%26%20play");
    }
}
