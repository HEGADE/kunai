// The Settings screen's half of the server API: accounts, providers, channels,
// schedules, the GitHub App, the tailnet device, the network PIN, the machine's
// unattended policy, the machine registry and self-update. The shapes mirror
// web/src/lib/api.ts and web/src/lib/types.ts; only the fields read are
// declared.
//
// Every write is built by a pure function into a `Req` before anything is
// sent, so the tests can pin exactly what each button asks the server for
// without a server (several of them, such as signing in or joining a tailnet,
// must never be exercised for real in a test).
//
// Blocking (ureq), like rest.rs: call it from a background thread. Settings
// reaches more than one machine (a peer is addressed at its own origin), so it
// carries its own base rather than borrowing the shell's Client.

use super::rest::{Client, refusal};
use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::BufRead;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Delete,
}

/// One request, before it is sent.
#[derive(Clone, Debug, PartialEq)]
pub struct Req {
    pub method: Method,
    pub path: String,
    pub body: Option<Value>,
}

impl Req {
    fn get(path: impl Into<String>) -> Req {
        Req { method: Method::Get, path: path.into(), body: None }
    }
    fn post(path: impl Into<String>, body: Value) -> Req {
        Req { method: Method::Post, path: path.into(), body: Some(body) }
    }
    fn delete(path: impl Into<String>) -> Req {
        Req { method: Method::Delete, path: path.into(), body: None }
    }
}

/// A path segment, escaped the way encodeURIComponent does (an account named
/// "work 2" must reach the server as one segment).
pub fn seg(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

// ---- the requests ------------------------------------------------------------

pub mod req {
    use super::*;

    pub fn machines() -> Req {
        Req::get("/api/machines")
    }
    pub fn add_machine(label: &str, url: &str) -> Req {
        Req::post("/api/machines", json!({ "label": label, "url": url }))
    }
    pub fn remove_machine(id: &str) -> Req {
        Req::delete(format!("/api/machines/{}", seg(id)))
    }
    pub fn discover() -> Req {
        Req::get("/api/machines/discover")
    }
    pub fn stats() -> Req {
        Req::get("/api/stats")
    }

    pub fn accounts() -> Req {
        Req::get("/api/accounts")
    }
    /// `reauth` signs into an existing account's folder instead of adding one.
    pub fn start_account_login(name: &str, reauth: bool) -> Req {
        Req::post("/api/accounts/login/start", json!({ "name": name, "reauth": reauth }))
    }
    pub fn finish_account_login(login_id: &str, code: &str) -> Req {
        Req::post("/api/accounts/login/finish", json!({ "login_id": login_id, "code": code }))
    }
    pub fn account_login_status(login_id: &str) -> Req {
        Req::post("/api/accounts/login/status", json!({ "login_id": login_id }))
    }
    pub fn cancel_account_login(login_id: &str) -> Req {
        Req::post("/api/accounts/login/cancel", json!({ "login_id": login_id }))
    }
    pub fn remove_account(name: &str) -> Req {
        Req::delete(format!("/api/accounts/{}", seg(name)))
    }
    pub fn set_failover(enabled: bool) -> Req {
        Req::post("/api/failover", json!({ "enabled": enabled }))
    }
    /// The machine's account profiles, whole, in order: the first is the one
    /// new sessions start on.
    pub fn clis() -> Req {
        Req::get("/api/clis")
    }
    /// Replaces the list. Profiles are sent back exactly as they were read
    /// (only reordered), so fields this app does not know survive.
    pub fn set_clis(list: &[Value]) -> Req {
        Req::post("/api/clis", Value::Array(list.to_vec()))
    }

    pub fn providers() -> Req {
        Req::get("/api/providers")
    }
    pub fn provider_models() -> Req {
        Req::get("/api/providers/models")
    }
    pub fn start_provider_login(provider: &str) -> Req {
        Req::post("/api/providers/login/start", json!({ "provider": provider }))
    }
    pub fn finish_provider_login(login_id: &str, code: &str) -> Req {
        Req::post("/api/providers/login/finish", json!({ "login_id": login_id, "code": code }))
    }
    pub fn provider_login_status(login_id: &str) -> Req {
        Req::post("/api/providers/login/status", json!({ "login_id": login_id }))
    }
    pub fn cancel_provider_login(login_id: &str) -> Req {
        Req::post("/api/providers/login/cancel", json!({ "login_id": login_id }))
    }
    /// A provider with a blank base_url and token points at the proxy kunai
    /// runs itself; every model slot maps to the one model picked.
    pub fn save_provider(name: &str, model: &str) -> Req {
        Req::post(
            "/api/providers",
            json!({ "name": name, "base_url": "", "token": "", "models": { "opus": model, "sonnet": model, "haiku": model } }),
        )
    }
    /// The providers set up with a pasted key (GLM), with their models and
    /// the model each slot takes unless the owner picks another.
    pub fn provider_kinds() -> Req {
        Req::get("/api/providers/kinds")
    }
    /// A provider set up with a pasted key. An empty key on an existing
    /// provider keeps the saved one (the server never sends it back, so the
    /// client has nothing to resend); the server fills in the endpoint.
    pub fn save_keyed_provider(name: &str, kind: &str, key: &str, slots: &HashMap<String, String>) -> Req {
        Req::post("/api/providers", json!({ "name": name, "kind": kind, "base_url": "", "token": key, "models": slots }))
    }
    pub fn remove_provider(name: &str) -> Req {
        Req::delete(format!("/api/providers/{}", seg(name)))
    }

    pub fn channels() -> Req {
        Req::get("/api/channels")
    }
    /// An empty token disconnects the channel.
    pub fn set_channel_token(id: &str, token: &str) -> Req {
        Req::post(format!("/api/channels/{}", seg(id)), json!({ "token": token }))
    }
    pub fn set_channel_detail(id: &str, detail: bool) -> Req {
        Req::post(format!("/api/channels/{}", seg(id)), json!({ "detail": detail }))
    }
    pub fn answer_channel_request(id: &str, code: &str, approve: bool) -> Req {
        Req::post(format!("/api/channels/{}/requests/{}", seg(id), seg(code)), json!({ "approve": approve }))
    }
    pub fn revoke_channel_person(id: &str, person: &str) -> Req {
        Req::delete(format!("/api/channels/{}/people/{}", seg(id), seg(person)))
    }

    pub fn schedules() -> Req {
        Req::get("/api/schedule")
    }
    pub fn create_schedule(job: &Job) -> Req {
        Req::post("/api/schedule", serde_json::to_value(job).unwrap_or(Value::Null))
    }
    pub fn replace_schedule(job: &Job) -> Req {
        Req {
            method: Method::Put,
            path: format!("/api/schedule/{}", seg(&job.id)),
            body: Some(serde_json::to_value(job).unwrap_or(Value::Null)),
        }
    }
    pub fn delete_schedule(id: &str) -> Req {
        Req::delete(format!("/api/schedule/{}", seg(id)))
    }
    pub fn history() -> Req {
        Req::get("/api/history?limit=60")
    }

    /// `check` asks the server to verify the App against GitHub, which costs
    /// two round trips there, so only this screen asks for it.
    pub fn github_app(check: bool) -> Req {
        Req::get(if check { "/api/github/app?check=1" } else { "/api/github/app" })
    }
    pub fn set_github_app(app_id: &str, private_key: &str) -> Req {
        Req::post("/api/github/app", json!({ "app_id": app_id, "private_key": private_key }))
    }
    pub fn clear_github_app() -> Req {
        Req::post("/api/github/app", json!({ "clear": true }))
    }
    pub fn review_config() -> Req {
        Req::get("/api/github/review-config")
    }
    pub fn set_review_config(cli: &str, model: &str) -> Req {
        Req::post("/api/github/review-config", json!({ "cli": cli, "model": model }))
    }

    pub fn tailnet_node() -> Req {
        Req::get("/api/tailnet-node")
    }
    pub fn set_tailnet_node(enabled: bool) -> Req {
        Req::post("/api/tailnet-node", json!({ "enabled": enabled }))
    }
    pub fn restart() -> Req {
        Req { method: Method::Post, path: "/api/restart".into(), body: None }
    }
    /// Who may use the machine over the tailnet (tailnetaccess.go).
    pub fn tailnet_access() -> Req {
        Req::get("/api/tailnet-access")
    }
    pub fn set_tailnet_access(owner: &str, allowed: &[String]) -> Req {
        Req::post("/api/tailnet-access", json!({ "owner": owner, "allowed": allowed }))
    }
    /// kunai's own device joins as tag:kunai (tailnettag.go).
    pub fn set_tailnet_tag(tagged: bool) -> Req {
        Req::post("/api/tailnet-node/tag", json!({ "tagged": tagged }))
    }

    pub fn lan_pin() -> Req {
        Req::get("/api/lan/pin")
    }
    pub fn set_lan_pin(pin: &str) -> Req {
        Req::post("/api/lan/pin", json!({ "pin": pin }))
    }
    pub fn clear_lan_pin() -> Req {
        Req::delete("/api/lan/pin")
    }
    pub fn lan_devices() -> Req {
        Req::get("/api/lan/devices")
    }
    pub fn forget_lan_devices() -> Req {
        Req::delete("/api/lan/devices")
    }

    pub fn set_keep_awake(enabled: bool) -> Req {
        Req::post("/api/awake", json!({ "enabled": enabled }))
    }
    pub fn set_lid(enabled: bool) -> Req {
        Req::post("/api/lid", json!({ "enabled": enabled }))
    }
    pub fn set_thermal(cfg: &ThermalConfig) -> Req {
        Req::post("/api/thermal", serde_json::to_value(cfg).unwrap_or(Value::Null))
    }

    pub fn update() -> Req {
        Req { method: Method::Post, path: "/api/update".into(), body: None }
    }

    /// GET /api/power: the battery, its alert settings, and on the hub the
    /// fleet's last readings and the alerts it sent.
    pub fn power() -> Req {
        Req::get("/api/power")
    }
    /// PUT /api/power: the whole policy, as the page has it.
    pub fn set_power(s: &super::super::wire::PowerSettings) -> Req {
        Req { method: Method::Put, path: "/api/power".into(), body: Some(serde_json::to_value(s).unwrap_or(Value::Null)) }
    }
}

// ---- the shapes --------------------------------------------------------------

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct MachineInfo {
    pub id: String,
    pub label: String,
    pub url: String,
    #[serde(rename = "self")]
    pub is_self: bool,
    /// What the hub knows now (see api/reach.rs).
    pub reach: String,
}

/// What Settings reads out of /api/stats.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct MachineStats {
    pub hostname: String,
    pub os: String,
    pub arch: String,
    pub claude_version: String,
    pub kunai_version: String,
    pub channel: String,
    /// "app" when the Mac app keeps this server current and it will not
    /// update itself: a newer version is a newer app, not an Update button.
    pub updated_by: String,
    pub keep_awake: bool,
    pub keep_awake_supported: bool,
    pub cpu_temp_c: f64,
    pub thermal_pressure: String,
    pub failover: bool,
    pub thermal_guard: bool,
    pub thermal_soft_c: f64,
    pub thermal_max_hours: f64,
    pub thermal_hard_c: f64,
    pub thermal_action: String,
    pub thermal_privileged: bool,
    pub keep_lid: bool,
    pub keep_lid_supported: bool,
    pub rate_resets: HashMap<String, i64>,
    pub clis: Vec<String>,
    pub provider_models: HashMap<String, String>,
    pub provider_context_windows: HashMap<String, super::wire::ProviderContextWindow>,
    pub model_versions: HashMap<String, String>,
    /// The battery; None on a machine without one, which has no Power page.
    pub power: Option<super::wire::Power>,
    pub power_alerts: Option<super::wire::PowerSettings>,
}

/// GET /api/power (internal/server/power.go powerInfo).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct PowerInfo {
    pub machine: String,
    pub name: String,
    pub battery: bool,
    pub status: Option<super::wire::Power>,
    pub settings: super::wire::PowerSettings,
    /// This server sends the alerts (it has no -hub-url).
    pub hub: bool,
    /// Subscribed phones and paired Telegram chats, as the hub counts them.
    pub phones: i64,
    pub chats: i64,
    pub telegram_bot: bool,
    /// The hub's record of every other machine's battery.
    pub peers: Vec<PowerPeer>,
    /// The alerts the hub sent, oldest first.
    pub alerts: Vec<PowerAlert>,
}

/// What the hub last knew of one machine (internal/power Peer).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct PowerPeer {
    pub id: String,
    pub name: String,
    pub last_seen: String,
    pub status: Option<super::wire::Power>,
    pub settings: super::wire::PowerSettings,
    pub online: bool,
    pub offline_sent: bool,
}

impl PowerPeer {
    pub fn last_seen_secs(&self) -> Option<i64> {
        crate::ui::settings::clock::parse_rfc3339(&self.last_seen)
    }
}

/// One alert the hub sent (internal/server/power.go powerAlert).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct PowerAlert {
    pub id: i64,
    pub machine: String,
    pub name: String,
    pub kind: String,
    pub level: i64,
    pub title: String,
    pub body: String,
    /// Unix seconds.
    pub at: i64,
    /// "phone", "telegram", "desktop".
    pub sent_to: Vec<String>,
    /// Whether its machine asked for the desktop app to show it.
    pub desktop: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct AccountInfo {
    pub name: String,
    pub default: bool,
    pub ready: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct LoginStart {
    pub login_id: String,
    pub url: String,
    /// The code the provider's page asks for (a Grok sign-in).
    pub code: String,
    /// Finished on the provider's own page: there is nothing to paste back.
    pub approve: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct LoginStatus {
    pub done: bool,
    pub error: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Provider {
    pub name: String,
    pub models: HashMap<String, String>,
    /// "glm", "codex", "grok", "kimi", or "" when the server cannot tell.
    pub kind: String,
    /// Whether a key is saved; the key itself is never sent back.
    pub has_token: bool,
}

/// GET /api/providers/kinds: a provider set up with a pasted key.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ProviderKind {
    pub id: String,
    pub name: String,
    pub hint: String,
    pub key_url: String,
    pub models: Vec<String>,
    pub defaults: HashMap<String, String>,
}

impl Provider {
    /// The model it runs: every slot maps to the same one when added here.
    pub fn model(&self) -> String {
        self.models.get("opus").or_else(|| self.models.values().next()).cloned().unwrap_or_default()
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ChannelPerson {
    pub id: String,
    pub name: String,
    pub username: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ChannelRequest {
    pub code: String,
    pub name: String,
    pub username: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ChannelInfo {
    pub id: String,
    pub name: String,
    pub available: bool,
    pub connected: bool,
    pub has_secret: bool,
    pub people: Vec<ChannelPerson>,
    pub waiting: Vec<ChannelRequest>,
    pub detail: bool,
    pub help: String,
}

/// The name a person is shown by: their name, else @username, else the id.
pub fn who(name: &str, username: &str, id: &str) -> String {
    if !name.is_empty() {
        name.to_string()
    } else if !username.is_empty() {
        format!("@{username}")
    } else if !id.is_empty() {
        id.to_string()
    } else {
        "Someone".into()
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Trigger {
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub at: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub window: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub offset_sec: i64,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Target {
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cwd: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub model: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub effort: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mode: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub session_id: String,
}

/// One scheduled prompt. Only the fields a client may change are sent back
/// (the server's Replace copies exactly these); the rest are read-only.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Job {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub enabled: bool,
    pub trigger: Trigger,
    pub rearm: bool,
    pub target: Target,
    pub prompt: String,
    #[serde(skip_serializing)]
    pub last_run: String,
    #[serde(skip_serializing)]
    pub last_status: String,
    #[serde(skip_serializing)]
    pub next_fire: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct HistoryEntry {
    pub id: String,
    pub title: String,
    pub cwd: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct GitHubCheck {
    pub name: String,
    pub install_url: String,
    pub orgs: Vec<String>,
    pub partial: bool,
    pub warning: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct GitHubAppState {
    pub configured: bool,
    pub app_id: String,
    pub check: Option<GitHubCheck>,
    pub error: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ReviewConfig {
    pub cli: String,
    pub model: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct TailnetNode {
    pub enabled: bool,
    pub hostname: String,
    pub state: String,
    pub auth_url: String,
    pub url: String,
    pub serving: bool,
    pub key_expiry: String,
    pub error: String,
    pub restart_needed: bool,
    pub running_sessions: i64,
    pub cert_ready: bool,
}

/// Who the tailnet gate lets in, and the tag:kunai option for the device.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct TailnetAccess {
    pub owner: String,
    pub allowed: Vec<String>,
    pub last_owner: String,
    /// Who the gate treats as the owner right now; `any_user` means nobody is
    /// known, so every person's device is let in.
    pub owners: Vec<String>,
    pub any_user: bool,
    pub tag_device: bool,
    pub tag: String,
    pub tag_active: bool,
    /// The access policy to paste into the tailnet before tagging.
    pub snippet: String,
}

impl TailnetNode {
    /// Nothing left that changes on a timescale worth polling.
    pub fn settled(&self) -> bool {
        !self.restart_needed && (!self.enabled || (self.state == "running" && self.serving && self.cert_ready))
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Firewall {
    pub tool: String,
    pub command: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct LanPin {
    pub set: bool,
    pub enabled: bool,
    pub urls: Vec<String>,
    pub min_len: usize,
    pub max_len: usize,
    pub firewall: Option<Firewall>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct LanDevice {
    pub label: String,
    pub created: i64,
    pub seen: i64,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct ThermalConfig {
    pub enabled: bool,
    pub soft_c: f64,
    pub max_hours: f64,
    pub hard_c: f64,
    pub action: String,
}

impl ThermalConfig {
    /// The machine's current policy, as /api/stats reports it.
    pub fn of(s: &MachineStats) -> ThermalConfig {
        ThermalConfig {
            enabled: s.thermal_guard,
            soft_c: if s.thermal_soft_c > 0. { s.thermal_soft_c } else { 90. },
            max_hours: s.thermal_max_hours,
            hard_c: s.thermal_hard_c,
            action: if s.thermal_action == "poweroff" { "poweroff".into() } else { "sleep".into() },
        }
    }
}

// ---- the client --------------------------------------------------------------

#[derive(Clone)]
pub struct Api {
    /// GET, POST and DELETE go through the shell's own REST client, so a
    /// refusal reads the same everywhere.
    client: Client,
    /// PUT (replacing a schedule) is the one verb that client does not speak.
    agent: ureq::Agent,
    /// No overall deadline: a self-update streams a download that can take a
    /// minute or more on a slow link, and a sign-in waits on the CLI.
    long: ureq::Agent,
}

/// How long a machine has to accept a connection before it reads as offline.
pub const PROBE_CONNECT: Duration = Duration::from_secs(3);

fn agent(global: Option<Duration>) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(global)
        .timeout_connect(Some(Duration::from_secs(8)))
        .user_agent(super::rest::USER_AGENT)
        // The server explains a refusal in the body ({"error": "..."}); a
        // status-as-error would throw the sentence away.
        .http_status_as_error(false)
        .build()
        .into()
}

impl Api {
    /// `base` is the machine's origin, e.g. `http://127.0.0.1:8443`.
    pub fn new(base: &str) -> Api {
        Api { client: Client::new(base), agent: agent(Some(Duration::from_secs(30))), long: agent(None) }
    }

    pub fn base(&self) -> &str {
        self.client.base()
    }

    /// Sends a request and returns its JSON body (Null when there is none).
    pub fn send(&self, r: &Req) -> Result<Value> {
        // `{:#}` keeps the cause ("connection refused") after the URL, which
        // plain Display would drop; a refusal is the server's sentence alone.
        if r.path.contains("/login/") {
            // A sign-in waits on the CLI: up to 30s for its link, 90s for it
            // to finish after the code. The shared client gives up at 15.
            return self.raw(r, &self.long);
        }
        let sent = match r.method {
            Method::Get => self.client.get_json::<Value>(&r.path),
            Method::Post => self.client.post_json::<Value>(&r.path, r.body.as_ref()),
            Method::Delete => self.client.delete(&r.path).map(|_| Value::Null),
            Method::Put => return self.raw(r, &self.agent),
        };
        // An older server stays typed, so a caller can say "update it".
        sent.map_err(|e| if super::rest::is_older(&e) { e } else { anyhow!("{e:#}") })
    }

    /// Sends on an agent of this module's own: a PUT, or a request that may
    /// take longer than the shared client allows.
    fn raw(&self, r: &Req, agent: &ureq::Agent) -> Result<Value> {
        let url = format!("{}{}", self.base(), r.path);
        let sent = match (r.method, &r.body) {
            (Method::Get, _) => agent.get(&url).call(),
            (Method::Delete, _) => agent.delete(&url).call(),
            (Method::Post, Some(b)) => agent.post(&url).send_json(b),
            (Method::Post, None) => agent.post(&url).send_empty(),
            (Method::Put, Some(b)) => agent.put(&url).send_json(b),
            (Method::Put, None) => agent.put(&url).send_empty(),
        };
        let mut res = sent.map_err(|e| anyhow!("could not reach {}: {e}", self.base()))?;
        let status = res.status().as_u16();
        let body = res.body_mut().with_config().limit(16 << 20).read_to_string().unwrap_or_default();
        if !(200..300).contains(&status) {
            return Err(anyhow!(refusal(status, &body)));
        }
        if body.trim().is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&body).map_err(|e| anyhow!("unexpected answer from {}: {e}", r.path))
    }

    /// GET /api/stats with a short connect deadline, for finding out whether
    /// a machine is there at all. An offline tailnet peer does not refuse a
    /// connection, it never answers one, so the ordinary deadline kept its
    /// row reading "online" for the full 15s before saying otherwise. A
    /// tailnet connection is made in well under a second when the peer is
    /// up (even relayed); only the handshake is cut short, never a slow
    /// answer from a busy machine.
    pub fn probe_stats(&self) -> Result<MachineStats> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(15)))
            .timeout_connect(Some(PROBE_CONNECT))
            .user_agent(super::rest::USER_AGENT)
            .http_status_as_error(false)
            .build()
            .into();
        self.fetch_with(&req::stats(), &agent)
    }

    fn fetch_with<T: for<'de> Deserialize<'de>>(&self, r: &Req, agent: &ureq::Agent) -> Result<T> {
        let v = self.raw(r, agent)?;
        serde_json::from_value(v).map_err(|e| anyhow!("unexpected answer from {}: {e}", r.path))
    }

    /// Sends a request and decodes the answer.
    pub fn fetch<T: for<'de> Deserialize<'de>>(&self, r: &Req) -> Result<T> {
        let v = self.send(r)?;
        serde_json::from_value(v).map_err(|e| anyhow!("unexpected answer from {}: {e}", r.path))
    }

    /// POST /api/update: the machine downloads the latest release, swaps it in
    /// and restarts. The body streams NDJSON progress; the connection dropping
    /// once the download is done is the restart, not a failure.
    pub fn update(&self, mut progress: impl FnMut(f32)) -> Result<()> {
        let url = format!("{}/api/update", self.base());
        let mut res = self.long.post(&url).send_empty().map_err(|e| anyhow!("could not reach {}: {e}", self.base()))?;
        let status = res.status().as_u16();
        if !(200..300).contains(&status) {
            let body = res.body_mut().read_to_string().unwrap_or_default();
            return Err(anyhow!(refusal(status, &body)));
        }
        let reader = std::io::BufReader::new(res.body_mut().with_config().limit(1 << 20).reader());
        for line in reader.lines() {
            // A read error is the server exiting mid-stream to restart.
            let Ok(line) = line else { break };
            match parse_update_line(&line) {
                UpdateLine::Progress(p) => progress(p),
                UpdateLine::Failed(e) => return Err(anyhow!(e)),
                UpdateLine::Other => {}
            }
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq)]
pub enum UpdateLine {
    /// Fraction downloaded; negative when the size is unknown.
    Progress(f32),
    Failed(String),
    Other,
}

pub fn parse_update_line(line: &str) -> UpdateLine {
    let Ok(v) = serde_json::from_str::<Value>(line.trim()) else { return UpdateLine::Other };
    if let Some(e) = v.get("error").and_then(|e| e.as_str()) {
        return UpdateLine::Failed(e.to_string());
    }
    match (v.get("done").and_then(|d| d.as_f64()), v.get("total").and_then(|t| t.as_f64())) {
        (Some(done), Some(total)) if total > 0. => UpdateLine::Progress((done / total) as f32),
        (Some(_), _) => UpdateLine::Progress(-1.),
        _ => UpdateLine::Other,
    }
}

// ---- the newest release, for the update nudge --------------------------------

const LATEST_URL: &str = "https://api.github.com/repos/HEGADE/kunai/releases/latest";
const NIGHTLY_URL: &str = "https://api.github.com/repos/HEGADE/kunai/releases/tags/nightly";

/// The newest version on a channel: the latest release tag on stable, the
/// nightly pre-release's build id (its name) on nightly. Err says why there is
/// no answer, because no answer looks exactly like "up to date".
pub fn latest_version(channel: &str) -> Result<String> {
    let url = if channel == "nightly" { NIGHTLY_URL } else { LATEST_URL };
    let a = agent(Some(Duration::from_secs(15)));
    let mut res = a
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "kunai-desktop")
        .call()
        .map_err(|_| anyhow!("could not reach GitHub to check for updates"))?;
    let status = res.status().as_u16();
    if status == 403 || status == 429 {
        return Err(anyhow!("GitHub is rate limiting update checks from this network; it clears within the hour"));
    }
    if !(200..300).contains(&status) {
        return Err(anyhow!("could not reach GitHub to check for updates"));
    }
    let v: Value = res.body_mut().read_json().map_err(|_| anyhow!("could not reach GitHub to check for updates"))?;
    let tag = v.get("tag_name").and_then(|t| t.as_str()).unwrap_or("");
    let name = v.get("name").and_then(|t| t.as_str()).unwrap_or("");
    let pick = if channel == "nightly" && !name.is_empty() { name } else { tag };
    if pick.is_empty() { Err(anyhow!("could not reach GitHub to check for updates")) } else { Ok(pick.to_string()) }
}

/// "v0.2.0", "0.2.0" or "v0.1.0-5-gabc123" -> its X.Y.Z core; None for a dev
/// build or a bare sha, which cannot be compared.
fn semver(v: &str) -> Option<[u64; 3]> {
    let core = v.trim_start_matches('v').split('-').next()?;
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() < 2 {
        return None;
    }
    let mut out = [0u64; 3];
    for (i, p) in parts.iter().take(3).enumerate() {
        out[i] = p.parse().ok()?;
    }
    Some(out)
}

/// Whether `current` is confidently behind `latest`. On nightly any difference
/// is a newer build; on stable both must parse and compare, so an uncertain
/// comparison never nags.
pub fn update_available(current: &str, latest: &str, channel: &str) -> bool {
    if current.is_empty() || latest.is_empty() {
        return false;
    }
    if channel == "nightly" {
        return current != latest;
    }
    match (semver(current), semver(latest)) {
        (Some(c), Some(l)) => c < l,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_are_escaped() {
        assert_eq!(seg("work 2"), "work%202");
        assert_eq!(seg("a/b"), "a%2Fb");
        assert_eq!(seg("Claude"), "Claude");
    }

    #[test]
    fn account_login_requests() {
        let r = req::start_account_login("Work", false);
        assert_eq!(r.method, Method::Post);
        assert_eq!(r.path, "/api/accounts/login/start");
        assert_eq!(r.body, Some(json!({ "name": "Work", "reauth": false })));
        assert_eq!(req::start_account_login("work", true).body, Some(json!({ "name": "work", "reauth": true })));
        let f = req::finish_account_login("abc", "code#state");
        assert_eq!(f.path, "/api/accounts/login/finish");
        assert_eq!(f.body, Some(json!({ "login_id": "abc", "code": "code#state" })));
        assert_eq!(req::account_login_status("abc").body, Some(json!({ "login_id": "abc" })));
        assert_eq!(req::cancel_account_login("abc").path, "/api/accounts/login/cancel");
        let rm = req::remove_account("work 2");
        assert_eq!((rm.method, rm.path.as_str()), (Method::Delete, "/api/accounts/work%202"));
    }

    #[test]
    fn provider_requests() {
        assert_eq!(req::start_provider_login("xai").body, Some(json!({ "provider": "xai" })));
        assert_eq!(req::finish_provider_login("l1", "http://localhost:1455/cb?code=x").path, "/api/providers/login/finish");
        let s = req::save_provider("Codex 2", "gpt-5.4");
        assert_eq!(
            s.body,
            Some(json!({ "name": "Codex 2", "base_url": "", "token": "", "models": { "opus": "gpt-5.4", "sonnet": "gpt-5.4", "haiku": "gpt-5.4" } }))
        );
        assert_eq!(req::remove_provider("Grok").path, "/api/providers/Grok");
        let slots: HashMap<String, String> = [("opus", "glm-5.4[1m]"), ("haiku", "glm-5.3-flash[1m]")]
            .into_iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
        let k = req::save_keyed_provider("GLM", "glm", "zk", &slots);
        assert_eq!(
            k.body,
            Some(json!({ "name": "GLM", "kind": "glm", "base_url": "", "token": "zk", "models": { "opus": "glm-5.4[1m]", "haiku": "glm-5.3-flash[1m]" } }))
        );
        assert_eq!(req::provider_kinds().path, "/api/providers/kinds");
    }

    // The key is never sent back: a provider reads only whether one is set.
    #[test]
    fn a_provider_says_only_that_a_key_is_set() {
        let p: Provider = serde_json::from_str(r#"{"name":"GLM","kind":"glm","has_token":true,"models":{"opus":"glm-5.4"}}"#).unwrap();
        assert!(p.has_token);
        assert_eq!((p.kind.as_str(), p.model()), ("glm", "glm-5.4".to_string()));
    }

    #[test]
    fn channel_requests() {
        let t = req::set_channel_token("telegram", "123:abc");
        assert_eq!((t.path.as_str(), t.body), ("/api/channels/telegram", Some(json!({ "token": "123:abc" }))));
        assert_eq!(req::set_channel_token("telegram", "").body, Some(json!({ "token": "" })));
        assert_eq!(req::set_channel_detail("telegram", true).body, Some(json!({ "detail": true })));
        let a = req::answer_channel_request("telegram", "K7QX", true);
        assert_eq!((a.path.as_str(), a.body), ("/api/channels/telegram/requests/K7QX", Some(json!({ "approve": true }))));
        let r = req::revoke_channel_person("telegram", "1470");
        assert_eq!((r.method, r.path.as_str()), (Method::Delete, "/api/channels/telegram/people/1470"));
    }

    #[test]
    fn network_and_machine_requests() {
        assert_eq!(req::set_tailnet_node(true).body, Some(json!({ "enabled": true })));
        assert_eq!(req::set_tailnet_node(false).path, "/api/tailnet-node");
        assert_eq!(req::set_tailnet_tag(true).body, Some(json!({ "tagged": true })));
        assert_eq!(req::set_tailnet_tag(true).path, "/api/tailnet-node/tag");
        assert_eq!(
            req::set_tailnet_access("me@x.com", &["a@x.com".to_string()]).body,
            Some(json!({ "owner": "me@x.com", "allowed": ["a@x.com"] }))
        );
        let a: TailnetAccess = serde_json::from_str(r#"{"owner":"","allowed":[],"owners":[],"any_user":true,"tag":"tag:kunai","snippet":"x"}"#).unwrap();
        assert!(a.any_user && a.tag == "tag:kunai" && !a.tag_device);
        let r = req::restart();
        assert_eq!((r.method, r.path.as_str(), r.body), (Method::Post, "/api/restart", None));
        assert_eq!(req::set_lan_pin("482915").body, Some(json!({ "pin": "482915" })));
        assert_eq!(req::clear_lan_pin().method, Method::Delete);
        assert_eq!(req::forget_lan_devices().path, "/api/lan/devices");
        assert_eq!(req::set_keep_awake(true).body, Some(json!({ "enabled": true })));
        assert_eq!(req::set_lid(false).path, "/api/lid");
        assert_eq!(req::set_failover(true).body, Some(json!({ "enabled": true })));
        let list = vec![json!({ "name": "work", "bin": "claude", "dir": "/x" }), json!({ "name": "Claude", "bin": "claude" })];
        let r = req::set_clis(&list);
        assert_eq!((r.method, r.path.as_str()), (Method::Post, "/api/clis"));
        assert_eq!(r.body, Some(json!([{ "name": "work", "bin": "claude", "dir": "/x" }, { "name": "Claude", "bin": "claude" }])));
        let cfg = ThermalConfig { enabled: true, soft_c: 85., max_hours: 6., hard_c: 0., action: "sleep".into() };
        assert_eq!(
            req::set_thermal(&cfg).body,
            Some(json!({ "enabled": true, "soft_c": 85.0, "max_hours": 6.0, "hard_c": 0.0, "action": "sleep" }))
        );
        assert_eq!(req::update().path, "/api/update");
        assert_eq!(req::add_machine("Studio", "https://h.ts.net:8443").body, Some(json!({ "label": "Studio", "url": "https://h.ts.net:8443" })));
        assert_eq!(req::remove_machine("studio").path, "/api/machines/studio");
    }

    #[test]
    fn github_requests() {
        assert_eq!(req::github_app(true).path, "/api/github/app?check=1");
        let s = req::set_github_app("4426586", "-----BEGIN RSA PRIVATE KEY-----\nx\n");
        assert_eq!(s.body, Some(json!({ "app_id": "4426586", "private_key": "-----BEGIN RSA PRIVATE KEY-----\nx\n" })));
        assert_eq!(req::clear_github_app().body, Some(json!({ "clear": true })));
        assert_eq!(req::set_review_config("work", "").body, Some(json!({ "cli": "work", "model": "" })));
    }

    #[test]
    fn schedule_requests_send_only_what_may_change() {
        let job = Job {
            id: "j1".into(),
            name: "tidy".into(),
            enabled: false,
            trigger: Trigger { kind: "reset".into(), window: "five_hour".into(), offset_sec: 60, ..Default::default() },
            rearm: true,
            target: Target { kind: "new".into(), cwd: "/tmp/x".into(), model: "haiku".into(), mode: "acceptEdits".into(), ..Default::default() },
            prompt: "tidy up".into(),
            last_status: "fired".into(),
            next_fire: "2026-12-05T10:00:00Z".into(),
            ..Default::default()
        };
        let r = req::replace_schedule(&job);
        assert_eq!((r.method, r.path.as_str()), (Method::Put, "/api/schedule/j1"));
        assert_eq!(
            r.body,
            Some(json!({
                "id": "j1", "name": "tidy", "enabled": false, "rearm": true, "prompt": "tidy up",
                "trigger": { "kind": "reset", "window": "five_hour", "offset_sec": 60 },
                "target": { "kind": "new", "cwd": "/tmp/x", "model": "haiku", "mode": "acceptEdits" }
            }))
        );
        let at = Job {
            trigger: Trigger { kind: "at".into(), at: "2026-12-06T03:30:00Z".into(), ..Default::default() },
            target: Target { kind: "resume".into(), session_id: "s1".into(), cwd: "/tmp/y".into(), mode: "auto".into(), ..Default::default() },
            prompt: "go".into(),
            ..Default::default()
        };
        let c = req::create_schedule(&at);
        assert_eq!(c.path, "/api/schedule");
        assert_eq!(c.body.as_ref().unwrap()["trigger"], json!({ "kind": "at", "at": "2026-12-06T03:30:00Z" }));
        assert!(c.body.as_ref().unwrap().get("id").is_none());
        assert_eq!(req::delete_schedule("j1").method, Method::Delete);
    }

    #[test]
    fn errors_keep_the_servers_sentence() {
        assert_eq!(refusal(400, r#"{"error":"that PIN is too easy to guess"}"#), "that PIN is too easy to guess");
        assert_eq!(refusal(502, "<html>"), "HTTP 502");
    }

    #[test]
    fn update_stream_lines() {
        assert_eq!(parse_update_line(r#"{"done":50,"total":200}"#), UpdateLine::Progress(0.25));
        assert_eq!(parse_update_line(r#"{"done":50,"total":-1}"#), UpdateLine::Progress(-1.));
        assert_eq!(parse_update_line(r#"{"error":"no write access"}"#), UpdateLine::Failed("no write access".into()));
        assert_eq!(parse_update_line(r#"{"status":"updated"}"#), UpdateLine::Other);
    }

    #[test]
    fn versions_compare_like_the_web() {
        assert!(update_available("v1.16.1", "v1.16.2", ""));
        assert!(!update_available("v1.16.2", "v1.16.2", ""));
        assert!(!update_available("2be1fe4", "v1.16.2", ""));
        assert!(update_available("nightly-ab12", "nightly-cd34", "nightly"));
        assert!(!update_available("", "v1.0.0", ""));
    }

    #[test]
    fn decodes_real_answers() {
        let s: MachineStats = serde_json::from_str(r#"{"hostname":"linux","clis":["Claude","work"],"failover":true,"thermal_soft_c":90,"rate_resets":{"five_hour":1796420400}}"#).unwrap();
        assert!(s.failover);
        assert_eq!(s.rate_resets["five_hour"], 1796420400);
        let m: Vec<MachineInfo> = serde_json::from_str(r#"[{"id":"kunai-linux","label":"linux","url":"https://x","self":true}]"#).unwrap();
        assert!(m[0].is_self);
        let n: TailnetNode = serde_json::from_str(r#"{"enabled":true,"state":"running","serving":true,"cert_ready":true}"#).unwrap();
        assert!(n.settled());
        let p: LanPin = serde_json::from_str(r#"{"enabled":false,"firewall":null,"max_len":12,"min_len":6,"set":false,"urls":[]}"#).unwrap();
        assert_eq!((p.min_len, p.max_len), (6, 12));
    }
}
