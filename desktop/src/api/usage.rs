// The Usage screen's server calls: what the work cost (GET /api/usage/stats,
// internal/server/usagepage.go), the fleet it is summed over (GET
// /api/machines), and each account's quota windows (GET /api/usage?cli=).
//
// Shapes mirror internal/usagestats/report.go and web/src/lib/usage.ts. The
// report is the WHOLE history, a few thousand (day, model) rows, and the
// screen slices it, so switching between 7, 30 and 90 days costs no round trip.

use super::rest::Client;
use super::wire::{Stats, Usage};
use anyhow::Result;
use serde::Deserialize;

/// What one model did on one day (or over a window), and what it would have
/// cost at API rates.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct ModelStat {
    pub model: String,
    pub agent: String,
    /// False when the server has no published rate for this model. `cost` is
    /// then 0 and must be shown as "not priced", never as free.
    pub priced: bool,
    pub cost: f64,
    pub savings: f64,
    #[serde(rename = "in")]
    pub input: f64,
    pub w5: f64,
    pub w1: f64,
    pub r: f64,
    pub out: f64,
    pub n: f64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct DayStat {
    pub day: String,
    pub models: Vec<ModelStat>,
}

/// GET /api/usage/stats.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct UsageReport {
    pub days: Vec<DayStat>,
    pub models: Vec<ModelStat>,
    pub files: i64,
    pub scanned_at: i64,
    /// The first scan of a large corpus takes seconds and never happens inside
    /// the request, so the server answers with what it has and says so.
    pub scanning: bool,
}

/// GET /api/machines: one machine of the fleet (internal/server/machines.go).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Machine {
    pub id: String,
    pub label: String,
    pub url: String,
    #[serde(rename = "self")]
    pub is_self: bool,
}

impl Client {
    pub fn usage_stats(&self) -> Result<UsageReport> {
        self.get_json("/api/usage/stats")
    }

    pub fn machines(&self) -> Result<Vec<Machine>> {
        self.get_json("/api/machines")
    }

    /// One account's quota windows; "" is the machine's default account.
    pub fn usage_for(&self, cli: &str) -> Result<Usage> {
        if cli.is_empty() { self.get_json("/api/usage") } else { self.get_json(&format!("/api/usage?cli={}", encode(cli))) }
    }

    /// The account names, sent only when a machine has a real choice.
    pub fn stats_for_usage(&self) -> Result<Stats> {
        self.get_json("/api/stats")
    }
}

/// Percent-encodes a query value (an account name may hold a space).
pub fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_report_and_the_fleet() {
        let r: UsageReport = serde_json::from_str(
            r#"{"days":[{"day":"2026-07-14","models":[{"model":"claude-opus-4-8","agent":"Claude","priced":true,
               "cost":101.2,"savings":411.8,"in":861,"w5":0,"w1":4174837,"r":91532159,"out":547319,"n":470}]}],
               "models":[],"files":12,"scanning":true}"#,
        )
        .unwrap();
        assert!(r.scanning);
        assert_eq!(r.days[0].models[0].input, 861.0);
        let m: Vec<Machine> =
            serde_json::from_str(r#"[{"id":"kunai-linux","label":"linux","url":"https://x.ts.net","self":true}]"#).unwrap();
        assert!(m[0].is_self);
    }

    #[test]
    fn encodes_account_names() {
        assert_eq!(encode("claude work"), "claude%20work");
        assert_eq!(encode("Codex"), "Codex");
    }
}
