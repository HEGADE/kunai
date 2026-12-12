// The X-ray screen's server calls: where an agent's tokens went over a period
// (GET /api/xray?days=N) and one session taken apart call by call
// (GET /api/xray/session/{id}). Shapes mirror internal/usagestats/xray*.go.
//
// Every dollar here is what the tokens would have cost at API rates, the same
// counterfactual the Usage report prints, never a bill.

use super::rest::Client;
use anyhow::Result;
use serde::Deserialize;

/// One ranked piece of waste: what it cost, what shows it, what to do.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Finding {
    pub kind: String,
    pub title: String,
    pub dollars: f64,
    pub evidence: String,
    pub fix: String,
    /// The session the finding is about; empty for one that spans several.
    pub session: String,
    pub project: String,
    pub call: i64,
    pub target: String,
    /// The numbers the prose was written from (newer servers only): with
    /// them the screen phrases a finding its own way, without them it shows
    /// the server's words.
    pub facts: Option<Facts>,
}

/// A finding's numbers. Which are set depends on the kind (see
/// internal/usagestats/xray.go `Facts`); a missing one is zero.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Facts {
    pub n: i64,
    pub tokens: i64,
    pub calls: i64,
    pub compactions: i64,
    pub threshold: i64,
    pub idle: i64,
    pub repeats: i64,
    pub tool: String,
    pub per_10k: f64,
    pub types: std::collections::BTreeMap<String, i64>,
}

/// A rollup row (by project, model or session kind).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Rollup {
    pub name: String,
    pub cost: f64,
    pub calls: i64,
    pub sessions: i64,
}

/// What one tool's results did: how often it ran, how often it failed, and
/// what its results cost by being re-read on every later call.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct ToolStat {
    pub name: String,
    pub calls: i64,
    pub errors: i64,
    pub result_tokens: i64,
    pub carried: f64,
}

/// A session as the summary lists it, and the head of its drill-down.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct SessionStat {
    pub id: String,
    pub title: String,
    pub project: String,
    pub kind: String,
    pub account: String,
    pub model: String,
    pub cost: f64,
    pub calls: i64,
    pub subagents: i64,
    pub max_context: i64,
    pub compactions: i64,
    pub carried: f64,
    pub last: i64,
    pub overhead: i64,
}

/// GET /api/xray?days=N.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct XrayReport {
    pub days: i64,
    pub from: i64,
    pub sessions: i64,
    pub calls: i64,
    pub spend: f64,
    pub fresh: f64,
    pub write: f64,
    pub read: f64,
    pub output: f64,
    /// The part of `read` that was re-reading earlier tool results.
    pub carried: f64,
    /// Calls on a model with no published rate: counted, not costed.
    pub unpriced: i64,
    pub subagents: f64,
    pub findings: Vec<Finding>,
    pub by_project: Vec<Rollup>,
    pub by_model: Vec<Rollup>,
    pub by_tool: Vec<ToolStat>,
    pub by_kind: Vec<Rollup>,
    pub top_sessions: Vec<SessionStat>,
    pub machine: String,
    pub scanning: bool,
    pub scanned_at: i64,
    pub scan_ms: i64,
    pub index_kb: i64,
}

/// One point of a session's timeline: `n` calls folded together.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Point {
    pub call: i64,
    pub n: i64,
    pub at: i64,
    pub context: i64,
    pub cost: f64,
    pub carried: f64,
    pub tool: String,
    /// A call in this point re-wrote most of the cache.
    pub miss: bool,
    /// A compaction happened in this point.
    pub compact: bool,
}

/// A tool result that stayed in context and was paid for again.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct CarriedItem {
    pub call: i64,
    pub tool: String,
    pub target: String,
    pub tokens: i64,
    pub later_calls: i64,
    pub carried: f64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct FileRead {
    pub path: String,
    pub reads: i64,
    pub repeats: i64,
    pub tokens: i64,
    pub repeat_cost: f64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct AgentStat {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub calls: i64,
    pub cost: f64,
    pub carried: f64,
    pub max_context: i64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Compaction {
    pub at: i64,
    pub trigger: String,
    pub pre_tokens: i64,
    pub post_tokens: i64,
    pub call: i64,
}

/// GET /api/xray/session/{id}: the whole session, not the period.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct SessionXray {
    #[serde(flatten)]
    pub head: SessionStat,
    pub turns: i64,
    pub spend_all_time: f64,
    pub timeline: Vec<Point>,
    /// Calls per timeline point.
    pub bucket: i64,
    pub carried_items: Vec<CarriedItem>,
    pub tools: Vec<ToolStat>,
    pub files: Vec<FileRead>,
    pub agents: Vec<AgentStat>,
    pub compactions: Vec<Compaction>,
    pub findings: Vec<Finding>,
    /// Calls that rebuilt the cache over the session's life; the timeline's
    /// flags mark runs of calls and so count fewer.
    pub misses: i64,
    pub took_ms: i64,
}

/// How long a drill-down may take: it reads the whole transcript, and a
/// session of a few hundred MB takes ten seconds on a warm disk.
const SESSION_SECS: u64 = 120;

impl Client {
    pub fn xray(&self, days: i64) -> Result<XrayReport> {
        self.get_json(&format!("/api/xray?days={days}"))
    }

    pub fn xray_session(&self, id: &str) -> Result<SessionXray> {
        let text = self.request_within("GET", &format!("/api/xray/session/{}", super::rest::query_escape(id)), None, SESSION_SECS)?;
        Ok(serde_json::from_str(&text)?)
    }
}

/// GET/PUT /api/xray/export: whether this machine sends its X-ray events
/// anywhere, and exactly what one looks like. The project key is write-only:
/// the server keeps it (the server is what sends) and answers with a hint.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct XrayExport {
    /// "off", "local" or "posthog".
    pub mode: String,
    pub host: String,
    pub key_set: bool,
    pub key_hint: String,
    pub project_names: bool,
    pub hash_targets: bool,
    /// One real event, as it would leave the machine; null before there is one.
    pub sample: Option<serde_json::Value>,
    pub sent: i64,
    pub pending: i64,
    pub last_sent_at: i64,
    pub last_error: String,
    pub backfill_running: bool,
}

/// The export settings' requests, built before anything is sent so a test can
/// pin exactly what each control asks for.
pub mod export_req {
    use super::super::settings::{Method, Req};
    use serde_json::json;

    pub fn get() -> Req {
        Req { method: Method::Get, path: "/api/xray/export".into(), body: None }
    }

    /// An empty `key` keeps the stored one, so it is left out of the body.
    pub fn put(mode: &str, host: &str, key: &str, project_names: bool, hash_targets: bool) -> Req {
        let mut body = json!({ "mode": mode, "host": host, "project_names": project_names, "hash_targets": hash_targets });
        if !key.is_empty() {
            body["key"] = json!(key);
        }
        Req { method: Method::Put, path: "/api/xray/export".into(), body: Some(body) }
    }

    pub fn backfill() -> Req {
        Req { method: Method::Post, path: "/api/xray/export/backfill".into(), body: Some(json!({})) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_export_save_keeps_the_stored_key_unless_one_is_typed() {
        let r = export_req::put("posthog", "https://us.i.posthog.com", "", false, true);
        let b = r.body.unwrap();
        assert!(b.get("key").is_none());
        assert_eq!(b["mode"], "posthog");
        assert_eq!(b["hash_targets"], true);
        let r = export_req::put("local", "", "phc_x", true, false);
        assert_eq!(r.body.unwrap()["key"], "phc_x");
        assert_eq!(export_req::backfill().path, "/api/xray/export/backfill");
    }

    #[test]
    fn parses_an_export_state() {
        let s: XrayExport = serde_json::from_str(
            r#"{"mode":"posthog","host":"https://us.i.posthog.com","key_set":true,"key_hint":"phc_...abcd","project_names":false,
               "hash_targets":true,"sample":{"event":"xray_call","properties":{"tool":"Read"}},"sent":3,"pending":1,"last_error":""}"#,
        )
        .unwrap();
        assert!(s.key_set && s.hash_targets && !s.project_names);
        assert_eq!(s.sample.unwrap()["properties"]["tool"], "Read");
        let s: XrayExport = serde_json::from_str(r#"{"mode":"off","sample":null}"#).unwrap();
        assert!(s.sample.is_none());
    }

    #[test]
    fn parses_a_summary() {
        let r: XrayReport = serde_json::from_str(
            r#"{"days":30,"spend":1626.7,"fresh":6.06,"write":406.7,"read":1110.5,"output":96.1,"carried":239.1,
               "findings":[{"kind":"long_context","title":"t","dollars":739.45,"evidence":"e","fix":"f","session":"s1","project":"kunai","call":-1,"target":""}],
               "by_tool":[{"name":"Read","calls":2413,"errors":21,"result_tokens":3220912,"carried":404.9}],
               "top_sessions":[{"id":"s1","cost":1577.5,"max_context":976395}],"scanning":false}"#,
        )
        .unwrap();
        assert_eq!(r.findings[0].session, "s1");
        assert_eq!(r.by_tool[0].errors, 21);
        assert_eq!(r.top_sessions[0].max_context, 976395);
    }

    #[test]
    fn parses_a_session_with_its_head_inline() {
        let s: SessionXray = serde_json::from_str(
            r#"{"id":"s1","title":"Understand","calls":19765,"turns":1634,"bucket":17,
               "timeline":[{"call":0,"n":17,"context":80268,"cost":1.51,"tool":"Bash","miss":true}],
               "agents":[{"id":"agent-a","type":"general-purpose","calls":101,"cost":16.6}]}"#,
        )
        .unwrap();
        assert_eq!(s.head.id, "s1");
        assert_eq!(s.head.calls, 19765);
        assert!(s.timeline[0].miss && !s.timeline[0].compact);
        assert_eq!(s.agents[0].kind, "general-purpose");
    }
}
