// The REST half of the server client. Blocking (ureq): every call is made off
// the UI thread, from a background thread or GPUI's background executor.

use super::wire::{CreateSession, HistoryEntry, Meta, Stats, Usage};
use anyhow::{Context as _, Result};
use serde::de::DeserializeOwned;
use std::time::Duration;

#[derive(Clone)]
pub struct Client {
    base: String,
    agent: ureq::Agent,
}

impl Client {
    /// `base` is the server's origin, e.g. `http://127.0.0.1:8443`.
    pub fn new(base: &str) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(15)))
            .build()
            .into();
        Client { base: base.trim_end_matches('/').to_string(), agent }
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    /// The session socket's URL, `ws(s)://host/ws/app/{id}?since=N`.
    pub fn socket_url(&self, id: &str, since: u64) -> String {
        let ws = if let Some(rest) = self.base.strip_prefix("https://") {
            format!("wss://{rest}")
        } else if let Some(rest) = self.base.strip_prefix("http://") {
            format!("ws://{rest}")
        } else {
            format!("ws://{}", self.base)
        };
        format!("{ws}/ws/app/{id}?since={since}")
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = format!("{}{}", self.base, path);
        let mut res = self.agent.get(&url).call().with_context(|| format!("GET {url}"))?;
        res.body_mut()
            .with_config()
            .limit(64 << 20)
            .read_json()
            .with_context(|| format!("decode {url}"))
    }

    pub fn sessions(&self) -> Result<Vec<Meta>> {
        self.get("/api/sessions")
    }

    pub fn history(&self, limit: usize) -> Result<Vec<HistoryEntry>> {
        self.get(&format!("/api/history?limit={limit}"))
    }

    pub fn stats(&self) -> Result<Stats> {
        self.get("/api/stats")
    }

    pub fn usage(&self) -> Result<Usage> {
        self.get("/api/usage")
    }

    /// POST /api/sessions/{id}/effort: the server restarts the session at the
    /// new effort under the same id, so the open socket reconnects to it.
    pub fn set_effort(&self, id: &str, effort: &str) -> Result<()> {
        let url = format!("{}/api/sessions/{id}/effort", self.base);
        self.agent.post(&url).send_json(serde_json::json!({ "effort": effort })).with_context(|| format!("POST {url}"))?;
        Ok(())
    }

    /// POST /api/sessions. Returns at once with the session `starting`; the
    /// CLI boots on the server in the background.
    pub fn create_session(&self, body: &CreateSession) -> Result<Meta> {
        let url = format!("{}/api/sessions", self.base);
        let mut res = self.agent.post(&url).send_json(body).with_context(|| format!("POST {url}"))?;
        res.body_mut().read_json().context("decode created session")
    }

    /// GET a JSON answer. A refusal comes back as the server's own sentence
    /// (`{"error": "..."}`), which is what a screen should show rather than
    /// "HTTP 400".
    pub fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.call("GET", path, None)
    }

    /// POST `body` (or nothing) and read a JSON answer, failing with the
    /// server's own sentence.
    pub fn post_json<T: DeserializeOwned>(&self, path: &str, body: Option<&serde_json::Value>) -> Result<T> {
        self.call("POST", path, body)
    }

    /// DELETE, failing with the server's own sentence.
    pub fn delete(&self, path: &str) -> Result<()> {
        self.call::<serde_json::Value>("DELETE", path, None).map(|_| ())
    }

    fn call<T: DeserializeOwned>(&self, method: &str, path: &str, body: Option<&serde_json::Value>) -> Result<T> {
        let url = format!("{}{}", self.base, path);
        let sent = match method {
            "POST" => {
                let req = self.agent.post(&url).config().http_status_as_error(false).build();
                match body {
                    Some(b) => req.send_json(b),
                    None => req.send_empty(),
                }
            }
            "DELETE" => self.agent.delete(&url).config().http_status_as_error(false).build().call(),
            _ => self.agent.get(&url).config().http_status_as_error(false).build().call(),
        };
        let mut res = sent.with_context(|| format!("{method} {url}"))?;
        let status = res.status();
        let text = res.body_mut().with_config().limit(64 << 20).read_to_string().with_context(|| format!("read {url}"))?;
        if !status.is_success() {
            anyhow::bail!("{}", refusal(status.as_u16(), &text));
        }
        let text = if text.trim().is_empty() { "null" } else { text.as_str() };
        serde_json::from_str(text).with_context(|| format!("decode {url}"))
    }
}

/// The sentence a failed request reports: the server's `error` field when it
/// sent one, else the status.
pub fn refusal(status: u16, body: &str) -> String {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("HTTP {status}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socket_url_follows_the_scheme() {
        assert_eq!(Client::new("http://127.0.0.1:8443/").socket_url("x", 3), "ws://127.0.0.1:8443/ws/app/x?since=3");
        assert_eq!(Client::new("https://h.ts.net:8443").socket_url("x", 0), "wss://h.ts.net:8443/ws/app/x?since=0");
    }

    #[test]
    fn a_refusal_reads_the_servers_sentence() {
        assert_eq!(refusal(409, r#"{"error":"this review has already been posted"}"#), "this review has already been posted");
        assert_eq!(refusal(502, "<html>"), "HTTP 502");
    }
}
