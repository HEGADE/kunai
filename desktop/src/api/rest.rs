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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socket_url_follows_the_scheme() {
        assert_eq!(Client::new("http://127.0.0.1:8443/").socket_url("x", 3), "ws://127.0.0.1:8443/ws/app/x?since=3");
        assert_eq!(Client::new("https://h.ts.net:8443").socket_url("x", 0), "wss://h.ts.net:8443/ws/app/x?since=0");
    }
}
