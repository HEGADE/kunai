// The install count, and nothing else: the desktop half of the server's
// internal/telemetry, sending the same two events with `source` = "desktop".
//
// kunai_installed the first time this app starts on a computer, and
// kunai_updated the first time it starts on a new version. Nothing on an
// ordinary start, nothing periodic, nothing about what the app is used for.
// The properties are a closed list (see `properties`) and that list is the
// rule: adding any field needs the owner's explicit OK.
//
// The key is baked in at build time from KUNAI_TELEMETRY_KEY, so a build
// nobody stamped sends nothing; DO_NOT_TRACK=1 or KUNAI_TELEMETRY=0 turns it
// off on one that was. The X-ray export is a different thing entirely (the
// person's own key and project) and shares nothing with this.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;

/// The public, write-only project key, from the build's environment.
const KEY: Option<&str> = option_env!("KUNAI_TELEMETRY_KEY");
const HOST: &str = "https://us.i.posthog.com";
const STATE_FILE: &str = "install.json";

/// What this build is. Only these fields ever leave the computer.
#[derive(Clone, Debug)]
pub struct Info {
    pub source: &'static str,
    pub version: String,
    pub channel: String,
    pub os: &'static str,
    pub arch: &'static str,
}

/// The file in the app's settings folder, beside config.json.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    install_id: String,
    /// The version the last ACCEPTED event named; empty until one is.
    #[serde(skip_serializing_if = "String::is_empty")]
    reported_version: String,
}

/// This build, named the way the server names itself (Go's GOOS and GOARCH),
/// so the two sources read as one list.
pub fn info() -> Info {
    Info {
        source: "desktop",
        version: crate::update::VERSION.to_string(),
        channel: crate::update::CHANNEL.to_string(),
        os: os_name(std::env::consts::OS),
        arch: arch_name(std::env::consts::ARCH),
    }
}

fn os_name(os: &'static str) -> &'static str {
    if os == "macos" { "darwin" } else { os }
}

fn arch_name(arch: &'static str) -> &'static str {
    match arch {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        a => a,
    }
}

/// Whether the environment turned the count off: the standard DO_NOT_TRACK,
/// or kunai's own KUNAI_TELEMETRY=0.
pub fn disabled(getenv: impl Fn(&str) -> Option<String>) -> bool {
    let falsy = |v: &str| matches!(v.to_ascii_lowercase().as_str(), "0" | "false" | "off" | "no");
    if let Some(v) = getenv("DO_NOT_TRACK").map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
        if !falsy(&v) {
            return true;
        }
    }
    if let Some(v) = getenv("KUNAI_TELEMETRY").map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
        if falsy(&v) {
            return true;
        }
    }
    false
}

/// The whole payload's properties. `from` only on kunai_updated.
/// `$process_person_profile` false keeps it anonymous, `$geoip_disable` skips
/// the location lookup, and `$ip` null asks that no address be stored.
pub fn properties(install_id: &str, info: &Info, from: Option<&str>) -> Value {
    let mut p = json!({
        "install_id": install_id,
        "source": info.source,
        "version": info.version,
        "channel": if info.channel == "nightly" { "nightly" } else { "stable" },
        "os": info.os,
        "arch": info.arch,
        "$process_person_profile": false,
        "$geoip_disable": true,
        "$ip": null,
    });
    if let Some(f) = from {
        p["from_version"] = json!(f);
    }
    p
}

/// The event body the capture endpoint takes.
pub fn envelope(key: &str, event: &str, install_id: &str, properties: Value) -> Value {
    json!({ "api_key": key, "event": event, "distinct_id": install_id, "properties": properties })
}

/// Sends whatever is due in the background. Never blocks the app.
pub fn start() {
    let Some(dir) = crate::userdirs::config_dir() else { return };
    std::thread::spawn(move || {
        let _ = run(KEY, &dir, &info(), |k| std::env::var(k).ok(), post);
    });
}

fn post(body: &Value) -> bool {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .user_agent(crate::api::rest::USER_AGENT)
        .http_status_as_error(false)
        .build()
        .into();
    match agent.post(&format!("{HOST}/i/v0/e/")).send_json(body) {
        Ok(res) => res.status().is_success(),
        Err(_) => false,
    }
}

/// Sends the event that is due, if any, and returns its name. `send` answers
/// whether the endpoint accepted it; only then is it recorded, so a failure
/// is tried once more at the next start and never in a loop.
fn run(
    key: Option<&str>,
    dir: &Path,
    info: &Info,
    getenv: impl Fn(&str) -> Option<String>,
    send: impl FnOnce(&Value) -> bool,
) -> Option<&'static str> {
    let key = key.filter(|k| !k.trim().is_empty())?;
    if disabled(getenv) {
        return None;
    }
    let path = dir.join(STATE_FILE);
    let mut st: State = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    if st.install_id.is_empty() {
        st.install_id = new_id();
        // Without a saved id every start would look like a new install.
        save(&path, &st).ok()?;
    }
    let (event, from) = if st.reported_version.is_empty() {
        ("kunai_installed", None)
    } else if st.reported_version != info.version {
        ("kunai_updated", Some(st.reported_version.clone()))
    } else {
        return None;
    };
    let body = envelope(key, event, &st.install_id, properties(&st.install_id, info, from.as_deref()));
    if !send(&body) {
        return None;
    }
    st.reported_version = info.version.clone();
    save(&path, &st).ok()?;
    Some(event)
}

fn save(path: &Path, st: &State) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(st).map_err(std::io::Error::other)?)?;
    std::fs::rename(tmp, path)
}

/// A random version-4 UUID. The randomness is std's own: RandomState is keyed
/// from the operating system's random source, and SipHash under a secret key
/// is unpredictable, so no crate is needed for one id made once.
fn new_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let rs = std::collections::hash_map::RandomState::new();
    let word = |n: u8| {
        let mut h = rs.build_hasher();
        h.write_u8(n);
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        h.write_u32(std::process::id());
        h.finish()
    };
    let mut b = [0u8; 16];
    b[..8].copy_from_slice(&word(0).to_le_bytes());
    b[8..].copy_from_slice(&word(1).to_le_bytes());
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn info(version: &str) -> Info {
        Info { source: "desktop", version: version.into(), channel: "nightly".into(), os: "darwin", arch: "arm64" }
    }

    fn keys(v: &Value) -> Vec<String> {
        let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
        k.sort();
        k
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("kunai-telemetry-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn the_payload_is_exactly_the_allowed_keys() {
        let p = properties("id", &info("v1.0.0"), None);
        assert_eq!(
            keys(&p),
            ["$geoip_disable", "$ip", "$process_person_profile", "arch", "channel", "install_id", "os", "source", "version"]
        );
        let p = properties("id", &info("v1.1.0"), Some("v1.0.0"));
        assert_eq!(
            keys(&p),
            ["$geoip_disable", "$ip", "$process_person_profile", "arch", "channel", "from_version", "install_id", "os", "source", "version"]
        );
        assert_eq!(p["$process_person_profile"], json!(false));
        assert_eq!(p["$geoip_disable"], json!(true));
        assert!(p["$ip"].is_null());
        assert_eq!(p["source"], json!("desktop"));
        let e = envelope("k", "kunai_installed", "id", p);
        assert_eq!(keys(&e), ["api_key", "distinct_id", "event", "properties"]);
    }

    #[test]
    fn installed_once_then_updated_once_per_version() {
        let dir = tmp("once");
        let sent = RefCell::new(Vec::<Value>::new());
        let send = |b: &Value| {
            sent.borrow_mut().push(b.clone());
            true
        };
        assert_eq!(run(Some("k"), &dir, &info("v1"), |_| None, send), Some("kunai_installed"));
        assert_eq!(run(Some("k"), &dir, &info("v1"), |_| None, send), None);
        assert_eq!(run(Some("k"), &dir, &info("v2"), |_| None, send), Some("kunai_updated"));
        let s = sent.borrow();
        assert_eq!(s.len(), 2);
        assert_eq!(s[1]["properties"]["from_version"], json!("v1"));
        assert_eq!(s[0]["distinct_id"], s[1]["distinct_id"]);
        assert_eq!(s[0]["distinct_id"], s[0]["properties"]["install_id"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_refusal_is_tried_again_at_the_next_start() {
        let dir = tmp("retry");
        assert_eq!(run(Some("k"), &dir, &info("v1"), |_| None, |_| false), None);
        assert_eq!(run(Some("k"), &dir, &info("v1"), |_| None, |_| true), Some("kunai_installed"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_key_or_an_off_switch_sends_and_writes_nothing() {
        let dir = tmp("off");
        let never = |_: &Value| -> bool { panic!("sent while off") };
        assert_eq!(run(None, &dir, &info("v1"), |_| None, never), None);
        assert_eq!(run(Some(""), &dir, &info("v1"), |_| None, never), None);
        for (k, v) in [("DO_NOT_TRACK", "1"), ("DO_NOT_TRACK", "true"), ("KUNAI_TELEMETRY", "0"), ("KUNAI_TELEMETRY", "false")] {
            let env = |name: &str| (name == k).then(|| v.to_string());
            assert!(disabled(env), "{k}={v} should turn it off");
            assert_eq!(run(Some("k"), &dir, &info("v1"), env, never), None);
        }
        assert!(!dir.join(STATE_FILE).exists(), "wrote an install id while off");
        assert!(!disabled(|k| (k == "DO_NOT_TRACK").then(|| "0".to_string())));
        assert!(!disabled(|k| (k == "KUNAI_TELEMETRY").then(|| "1".to_string())));
    }

    #[test]
    fn ids_are_v4_uuids_and_differ() {
        let a = new_id();
        let b = new_id();
        assert_ne!(a, b);
        assert_eq!(a.len(), 36);
        assert_eq!(&a[14..15], "4");
        assert!(matches!(&a[19..20], "8" | "9" | "a" | "b"));
    }

    #[test]
    fn platform_names_match_the_server() {
        assert_eq!(os_name("macos"), "darwin");
        assert_eq!(os_name("windows"), "windows");
        assert_eq!(arch_name("x86_64"), "amd64");
        assert_eq!(arch_name("aarch64"), "arm64");
    }
}
