// The approved sidebar's "busy" sample (kunai-notes/designs/sidebar-astra,
// sb-busy.png) as the lists the servers would send, for `--fixture`
// screenshots: five machines (this Mac, two more answering, one still being
// asked, one offline), work waiting and running on three of them, a Claude
// session handing part of its work to a Codex child on a worktree branch,
// one unread result, a pinned workspace, and history that starts folded.
// Built from wire types so the sidebar draws it through the real rules.

use super::reach::Reach;
use super::wire::{DelegateTag, HistoryEntry, Meta};

/// One machine of the sample: (key, label, url, is this machine, reach).
pub struct FixtureMachine {
    pub key: &'static str,
    pub label: &'static str,
    pub url: &'static str,
    pub is_self: bool,
    pub reach: Reach,
}

pub const MACHINES: [FixtureMachine; 5] = [
    // In the order a hub might list them; every list re-sorts them.
    FixtureMachine { key: "ubuntu", label: "ubuntu", url: "https://ubuntu.example.ts.net:8443", is_self: false, reach: Reach::Offline },
    FixtureMachine { key: "", label: "subrahmanyas-MacBook", url: "", is_self: true, reach: Reach::Online },
    FixtureMachine { key: "linux", label: "linux", url: "https://linux.example.ts.net:8443", is_self: false, reach: Reach::Online },
    FixtureMachine { key: "gpu-box", label: "gpu-box", url: "https://gpu-box.example.ts.net:8443", is_self: false, reach: Reach::Online },
    FixtureMachine { key: "home-server", label: "home-server", url: "https://home-server.example.ts.net:8443", is_self: false, reach: Reach::Unknown },
];

/// The session the sample shows as unread (finished, not yet opened).
pub const UNREAD: &str = "kanji-order";

const MIN: i64 = 60_000;
const DAY: i64 = 86_400_000;

fn at(now_ms: i64, ago: i64) -> String {
    jiff::Timestamp::from_millisecond(now_ms - ago).map(|t| t.to_string()).unwrap_or_default()
}

#[allow(clippy::too_many_arguments)]
fn live(machine: &str, id: &str, title: &str, repo: &str, branch: &str, state: &str, started_ago: i64, cli: &str) -> Meta {
    Meta {
        machine: machine.into(),
        id: id.into(),
        title: title.into(),
        cwd: repo.into(),
        repo: repo.into(),
        project: repo.into(),
        branch: branch.into(),
        state: state.into(),
        cli: cli.into(),
        turn_started_at: if started_ago > 0 { now_placeholder() - started_ago } else { 0 },
        ..Default::default()
    }
}

/// Replaced by the real now in `sample` (kept apart so `live` stays short).
fn now_placeholder() -> i64 {
    0
}

fn past(machine: &str, id: &str, title: &str, repo: &str, now_ms: i64, ago: i64) -> HistoryEntry {
    HistoryEntry {
        machine: machine.into(),
        id: id.into(),
        title: title.into(),
        cwd: repo.into(),
        repo: repo.into(),
        project: repo.into(),
        mtime: at(now_ms, ago),
        ..Default::default()
    }
}

/// The live sessions and the history, every one tagged with its machine.
pub fn sample(now_ms: i64) -> (Vec<Meta>, Vec<HistoryEntry>) {
    let kunai = "/Users/me/coding/kunai";
    let kanji = "/Users/me/coding/kanji";
    let pattaya = "/Users/me/coding/pattaya";
    let whisper_linux = "/home/me/coding/whisper-master";
    let whisper_gpu = "/home/me/whisper-master";
    let mut live = vec![
        live("", "kunai-review", "Review file changes", kunai, "feat/sidebar", "awaiting_permission", 0, ""),
        live("", "kunai-keys", "Keyboard navigation", kunai, "feat/sidebar", "running", 8 * MIN + 42_000, ""),
        Meta {
            parent: "kunai-keys".into(),
            delegate: Some(DelegateTag { account: "Codex".into(), kind: "codex".into(), branch: "feat/sidebar".into(), state: "running".into(), ..Default::default() }),
            ..live("", "kunai-focus", "Add focus tests", kunai, "feat/sidebar", "running", 76_000, "Codex")
        },
        Meta { turn_ended_at: now_ms - 5 * MIN, ..live("", UNREAD, "Fix reading order", kanji, "", "idle", 0, "") },
        live("linux", "wm-model", "Choose audio model", whisper_linux, "", "awaiting_permission", 0, ""),
        live("linux", "wm-align", "Align timestamps", whisper_linux, "", "running", 12 * MIN + 5_000, ""),
        live("gpu-box", "gpu-bench", "Benchmark large-v3", whisper_gpu, "", "running", 26 * MIN + 38_000, ""),
        // The workspace pinned above the tree: three agents at work across
        // pattaya and kunai after its turn ended.
        Meta {
            pinned: true,
            workspace: "kunai_development".into(),
            running_agents: 3,
            projects: 2,
            ..live("", "kunai-dev", "Set up the dev environment", pattaya, "", "idle", 0, "")
        },
    ];
    for m in &mut live {
        if m.turn_started_at < 0 {
            m.turn_started_at += now_ms;
        }
    }
    let mut history = vec![
        past("", "pa-1", "Booking flow copy", pattaya, now_ms, 12 * DAY),
        past("", "pa-2", "Hotel page SEO", pattaya, now_ms, 13 * DAY),
        past("home-server", "hs-1", "Backups to the NAS", "/home/me/coding/nas-tools", now_ms, 3 * DAY),
        past("home-server", "hs-2", "Caddy config", "/home/me/coding/caddy", now_ms, 6 * DAY),
        // A probe whose folder is gone: never shown.
        HistoryEntry { cwd_gone: true, ..past("", "gone", "probe", "/Users/me/coding/probe-123", now_ms, DAY / 2) },
    ];
    history.sort_by(|a, b| b.mtime.cmp(&a.mtime));
    (live, history)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sample_is_the_busy_board() {
        let now = 1_800_000_000_000;
        let (live, history) = sample(now);
        let waiting = live.iter().filter(|m| m.state == "awaiting_permission").count();
        let working = live.iter().filter(|m| m.state == "running").count();
        assert_eq!((waiting, working), (2, 4), "two waiting and four working");
        let keys = live.iter().find(|m| m.id == "kunai-keys").unwrap();
        assert_eq!(now - keys.turn_started_at, 8 * MIN + 42_000, "the 8:42 clock");
        assert!(live.iter().any(|m| m.parent == "kunai-keys" && m.cli == "Codex"), "a Codex child under the Claude parent");
        assert!(live.iter().any(|m| m.pinned && m.running_agents == 3));
        assert_eq!(MACHINES.iter().filter(|m| m.is_self).count(), 1);
    }
}
