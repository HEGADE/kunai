// The REST half of the server client. Blocking (ureq): every call is made off
// the UI thread, from a background thread or GPUI's background executor.

use super::wire::{
    Attachment, Checkpoint, CreateSession, Elsewhere, HistoryEntry, Meta, OlderTurns, RevertPreview, RevertResult, Stats, Usage,
};
use anyhow::{Context as _, Result};
use serde::de::DeserializeOwned;
use std::time::Duration;

#[derive(Clone)]
pub struct Client {
    base: String,
    agent: ureq::Agent,
}

/// How this app names itself to a kunai server, so the server's log can say
/// which app asked for something (an account switch nobody remembers making,
/// say). Never anything about the person.
pub(crate) const USER_AGENT: &str = concat!("kunai-desktop/", env!("CARGO_PKG_VERSION"));

impl Client {
    /// `base` is the server's origin, e.g. `http://127.0.0.1:8443`.
    pub fn new(base: &str) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(15)))
            .user_agent(USER_AGENT)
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
        // Through `call`, so a refusal reads as the server's sentence ("Claude
        // Code is not installed...") rather than "http status: 409".
        self.post_json("/api/sessions", Some(&serde_json::to_value(body)?))
    }

    /// POST /api/sessions/{id}/elsewhere/dismiss: carry on here although the
    /// conversation is also open elsewhere; what the session held runs now.
    pub fn dismiss_elsewhere(&self, id: &str) -> Result<()> {
        self.call::<serde_json::Value>("POST", &format!("/api/sessions/{id}/elsewhere/dismiss"), None).map(|_| ())
    }

    /// POST /api/sessions/{id}/fork: continue the session as a copy under a
    /// NEW id (the returned Meta's); the old one closes, and what it held
    /// moves to the copy.
    pub fn fork_session(&self, id: &str) -> Result<Meta> {
        self.post_json(&format!("/api/sessions/{id}/fork"), None)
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
        if is_older_server(status.as_u16(), &text) {
            return Err(anyhow::Error::new(OlderServer { path: path.split('?').next().unwrap_or(path).to_string() }));
        }
        if !status.is_success() {
            // A resume refused because the conversation is open in another
            // process carries what is needed to offer the choice, so it is
            // handed back typed rather than flattened to its sentence.
            if let Some(e) = open_elsewhere(status.as_u16(), &text) {
                return Err(anyhow::Error::new(e));
            }
            anyhow::bail!("{}", refusal(status.as_u16(), &text));
        }
        let text = if text.trim().is_empty() { "null" } else { text.as_str() };
        serde_json::from_str(text).with_context(|| format!("decode {url}"))
    }

    /// GET /api/sessions/{id}/history?before=N: the turns just older than a
    /// transcript offset, and the next older offset (0 at the start).
    pub fn older_turns(&self, id: &str, before: i64) -> Result<OlderTurns> {
        self.get(&format!("/api/sessions/{id}/history?before={before}"))
    }

    /// GET /api/sessions/{id}/checkpoints: the turns that can be reverted.
    pub fn checkpoints(&self, id: &str) -> Result<Vec<Checkpoint>> {
        self.get(&format!("/api/sessions/{id}/checkpoints"))
    }

    /// GET /api/sessions/{id}/revert?seq=N: what reverting would change.
    pub fn revert_preview(&self, id: &str, seq: u64) -> Result<RevertPreview, String> {
        let url = format!("{}/api/sessions/{id}/revert?seq={seq}", self.base);
        let res = self.agent.get(&url).config().http_status_as_error(false).build().call();
        answer(res)
    }

    /// POST /api/sessions/{id}/revert: restore the repository to before turn
    /// `seq`, or, with `undo`, to the safety ref a revert handed back.
    pub fn revert(&self, id: &str, seq: u64, undo: Option<&str>) -> Result<RevertResult, String> {
        let url = format!("{}/api/sessions/{id}/revert", self.base);
        let body = match undo {
            Some(r) => serde_json::json!({ "ref": r }),
            None => serde_json::json!({ "seq": seq }),
        };
        let res = self.agent.post(&url).config().http_status_as_error(false).build().send_json(body);
        answer(res)
    }

    /// POST /api/upload (multipart, field `file`). An image the model cannot
    /// read is refused here with a sentence naming why, which is returned as
    /// the error so it can be shown.
    pub fn upload(&self, name: &str, media_type: &str, bytes: &[u8]) -> Result<Attachment, String> {
        let url = format!("{}/api/upload", self.base);
        let boundary = format!("kunai-{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        let safe = name.replace(['"', '\r', '\n'], "_");
        let mut body = Vec::with_capacity(bytes.len() + 256);
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{safe}\"\r\nContent-Type: {media_type}\r\n\r\n").as_bytes(),
        );
        body.extend_from_slice(bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let res = self
            .agent
            .post(&url)
            .config()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(120)))
            .build()
            .header("Content-Type", format!("multipart/form-data; boundary={boundary}"))
            .send(&body[..]);
        answer(res)
    }

    /// GET /api/sessions/{id}/file?path=: an image the agent made or read,
    /// confined by the server to the session's folders.
    pub fn session_file(&self, id: &str, path: &str) -> Result<Vec<u8>, String> {
        let url = format!("{}/api/sessions/{id}/file?path={}", self.base, query_escape(path));
        let mut res = self
            .agent
            .get(&url)
            .config()
            .http_status_as_error(false)
            .build()
            .call()
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(error_text(res.status().as_u16(), res.body_mut().read_to_string().unwrap_or_default()));
        }
        res.body_mut().with_config().limit(64 << 20).read_to_vec().map_err(|e| e.to_string())
    }
}

impl Client {
    /// One request with its own deadline, answered with the body on success
    /// and the server's own sentence on failure. Status checking is off so a
    /// refusal ({"error": "..."}) reaches the person instead of "HTTP 409":
    /// the server's words are what they need (a running session cannot be
    /// deleted, a merge stopped on a conflict).
    pub(crate) fn request_within(&self, method: &str, path: &str, body: Option<serde_json::Value>, secs: u64) -> Result<String> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(secs)))
            .user_agent(USER_AGENT)
            .http_status_as_error(false)
            .build()
            .into();
        let url = format!("{}{}", self.base, path);
        let res = match (method, body) {
            ("GET", _) => agent.get(&url).call(),
            ("DELETE", _) => agent.delete(&url).call(),
            ("PATCH", Some(b)) => agent.patch(&url).send_json(b),
            ("PATCH", None) => agent.patch(&url).send_empty(),
            (_, Some(b)) => agent.post(&url).send_json(b),
            (_, None) => agent.post(&url).send_empty(),
        };
        let mut res = res.map_err(|e| anyhow::anyhow!("Could not reach {}: {e}", self.base))?;
        let status = res.status().as_u16();
        let text = res.body_mut().with_config().limit(64 << 20).read_to_string().unwrap_or_default();
        if !(200..300).contains(&status) {
            return Err(refused(status, &text));
        }
        Ok(text)
    }
}

/// A refusal as an error: the server's `error` field, else a short plain-text
/// body, else the status.
pub(crate) fn refused(status: u16, body: &str) -> anyhow::Error {
    let said = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
        .or_else(|| {
            let t = body.trim();
            (!t.is_empty() && t.len() < 300 && !t.starts_with('<')).then(|| t.to_string())
        });
    anyhow::anyhow!(said.unwrap_or_else(|| format!("HTTP {status}")))
}

/// The sentence a failed request reports: the server's `error` field when it
/// sent one, else the status.
pub fn refusal(status: u16, body: &str) -> String {
    error_text(status, body.to_string())
}


/// A machine whose kunai predates the route asked for. An older server answers
/// an /api path it does not know with the web app's page (its catch-all route
/// serves the PWA), or with a bare 404; a route that exists answers JSON, even
/// when it refuses. Reporting that as "did not answer" sends somebody looking
/// for a network problem on a machine that answered at once and only needs
/// updating, so it is a kind of its own.
#[derive(Debug, Clone, PartialEq)]
pub struct OlderServer {
    pub path: String,
}

impl std::fmt::Display for OlderServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "This kunai is older than the app and has no {}. Update it in Settings.", self.path)
    }
}

impl std::error::Error for OlderServer {}

/// Whether an answer is an older server not knowing the route: a page where
/// JSON was asked for, or a 404 that is not a JSON refusal.
pub fn is_older_server(status: u16, body: &str) -> bool {
    let t = body.trim_start();
    if t.starts_with('<') {
        return true;
    }
    status == 404 && serde_json::from_str::<serde_json::Value>(t).map(|v| v.get("error").is_none()).unwrap_or(true)
}

/// Whether a failed request failed because the machine runs an older kunai.
pub fn is_older(e: &anyhow::Error) -> bool {
    e.downcast_ref::<OlderServer>().is_some()
}

/// A resume the server refused because the conversation is open in another
/// `claude` process right now. Nothing was started; the caller offers a copy,
/// "open anyway", or cancel.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenElsewhere {
    /// The server's sentence, for anywhere that shows only the error.
    pub message: String,
    pub elsewhere: Elsewhere,
}

impl std::fmt::Display for OpenElsewhere {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for OpenElsewhere {}

/// Reads a 409 whose body names an `elsewhere`; any other refusal is None and
/// keeps its ordinary path.
pub fn open_elsewhere(status: u16, body: &str) -> Option<OpenElsewhere> {
    if status != 409 {
        return None;
    }
    #[derive(serde::Deserialize)]
    struct Body {
        #[serde(default)]
        error: String,
        elsewhere: Option<Elsewhere>,
    }
    let b: Body = serde_json::from_str(body).ok()?;
    Some(OpenElsewhere { message: b.error, elsewhere: b.elsewhere? })
}

/// A JSON answer, or the server's own sentence for why not.
fn answer<T: DeserializeOwned>(res: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<T, String> {
    let mut res = res.map_err(|e| format!("could not reach kunai: {e}"))?;
    let status = res.status().as_u16();
    let text = res.body_mut().with_config().limit(64 << 20).read_to_string().map_err(|e| e.to_string())?;
    if !(200..300).contains(&status) {
        return Err(error_text(status, text));
    }
    serde_json::from_str(&text).map_err(|e| format!("unexpected answer: {e}"))
}

/// The `{"error": "..."}` the server writes, else the status.
fn error_text(status: u16, body: String) -> String {
    serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
        .filter(|e| !e.is_empty())
        .unwrap_or_else(|| format!("HTTP {status}"))
}

/// Percent-encodes a query value (everything but unreserved characters).
pub fn query_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_server_is_told_apart_from_a_refusal() {
        // The catch-all page an older kunai serves for an /api path it lacks.
        assert!(is_older_server(200, "<!doctype html><html>..."));
        assert!(is_older_server(200, "\n  <html>"));
        assert!(is_older_server(404, "404 page not found\n"));
        // A route that exists and refuses keeps its own sentence.
        assert!(!is_older_server(404, r#"{"error":"session not found"}"#));
        assert!(!is_older_server(200, r#"{"days":[]}"#));
        assert!(!is_older_server(500, "boom"));
    }

    #[test]
    fn an_older_server_reaches_the_caller_typed() {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let _h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let _ = s.read(&mut [0u8; 4096]);
            let page = "<!doctype html><title>kunai</title>";
            let resp = format!("HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}", page.len());
            s.write_all(resp.as_bytes()).unwrap();
        });
        let e = Client::new(&base).get_json::<serde_json::Value>("/api/xray?days=7").unwrap_err();
        assert!(is_older(&e), "{e:#}");
        assert_eq!(e.to_string(), "This kunai is older than the app and has no /api/xray. Update it in Settings.");
    }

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

    #[test]
    fn a_resume_refused_as_open_elsewhere_is_typed() {
        let e = open_elsewhere(409, r#"{"error":"This conversation is open in a terminal. Close it there, or open a copy.","elsewhere":{"terminal":true,"pid":4242,"ago_ms":12000}}"#).unwrap();
        assert_eq!(e.elsewhere, Elsewhere { terminal: true, pid: 4242, ago_ms: 12000 });
        assert!(e.to_string().contains("open in a terminal"));
        // Fields are optional on the wire.
        assert_eq!(open_elsewhere(409, r#"{"error":"x","elsewhere":{}}"#).unwrap().elsewhere, Elsewhere::default());
        // Any other refusal keeps the ordinary path.
        assert!(open_elsewhere(409, r#"{"error":"Claude Code is not installed"}"#).is_none());
        assert!(open_elsewhere(400, r#"{"error":"x","elsewhere":{}}"#).is_none());
        assert!(open_elsewhere(409, "<html>").is_none());
    }

    #[test]
    fn refusals_say_what_the_server_said() {
        assert_eq!(refused(409, r#"{"error":"session is running; close it first"}"#).to_string(), "session is running; close it first");
        assert_eq!(refused(500, "").to_string(), "HTTP 500");
        assert_eq!(refused(400, "bad tier\n").to_string(), "bad tier");
    }
}
