// The reference fleet Settings draws under --fixture, so its screens can be
// built and screenshot without a server: this MacBook, a linux box online
// and an ubuntu box offline, two Claude accounts (one signed out), Codex
// added, and somebody waiting to be let in on Telegram. Nothing here is ever
// sent anywhere: `fixture` stops every request at the door (mod.rs `call`).

use super::{Machine, SettingsView};
use crate::api::settings::{AccountInfo, Api, ChannelInfo, MachineInfo, MachineStats, PowerAlert, PowerInfo, PowerPeer, Provider, ProviderKind};
use crate::api::wire::{Power, PowerSettings};
use serde_json::json;

fn parse<T: for<'de> serde::Deserialize<'de>>(v: serde_json::Value) -> T {
    serde_json::from_value(v).expect("fixture")
}

impl SettingsView {
    /// Swaps whatever was read for the reference fleet, for good.
    pub fn use_fixture(&mut self) {
        self.fixture = true;
        let stats: MachineStats = parse(json!({
            "hostname": "subrahmanyas-MacBook-Pro", "os": "darwin", "arch": "arm64",
            "kunai_version": "nightly-02ec6a7", "channel": "nightly", "claude_version": "2.1.330",
            "clis": ["Claude", "work", "Codex"], "provider_models": {"Codex": "gpt-5.5"},
        }));
        let machine = |id: &str, label: &str, url: &str, is_self: bool, online: bool| Machine {
            info: MachineInfo { id: id.into(), label: label.into(), url: url.into(), is_self, reach: String::new() },
            api: Api::new(url),
            reach: crate::api::reach::Reach::from_answer(online),
            last: crate::api::reach::Reach::from_answer(online),
            stats: online.then(|| stats.clone()),
            answered: true,
        };
        // Offline one listed before an online one, as a hub can: the tree
        // must still put it last.
        self.machines = vec![
            // A long host name, as a real Mac reports one: the tree must
            // still call it "This Mac" and keep the name for the tooltip.
            machine("macbook", "subrahmanyas-MacBook-Pro", "https://macbook.example.ts.net:8443", true, true),
            machine("ubuntu", "ubuntu", "https://ubuntu.example.ts.net:8443", false, false),
            machine("linux", "linux", "https://linux.example.ts.net:8443", false, true),
        ];
        // Batteries, as the Power design draws them: this Mac charging at
        // 86%, linux on battery at 18% under its 20% alert, held to 80%.
        // KUNAI_FIXTURE_POWER=offline is linux after it went quiet at 12%.
        let gone = std::env::var("KUNAI_FIXTURE_POWER").is_ok_and(|v| v == "offline");
        for m in &mut self.machines {
            let Some(st) = m.stats.as_mut() else { continue };
            match m.info.id.as_str() {
                "macbook" => st.power = Some(fixture_mac_power()),
                "linux" => {
                    st.power = Some(fixture_linux_power());
                    st.power_alerts = Some(Default::default());
                }
                _ => {}
            }
        }
        if gone {
            if let Some(m) = self.machines.iter_mut().find(|m| m.info.id == "linux") {
                m.reach = crate::api::reach::Reach::Offline;
                m.last = crate::api::reach::Reach::Offline;
            }
        }
        self.pw.hub = Some(fixture_hub(gone));
        self.machines_loaded = true;
        self.picked = super::fleet::opened_on(&self.machines, &self.view, self.hub.base());
        self.seed_fixture_state();
    }

    /// What every fixture machine's pages show (each machine shows the same).
    pub(super) fn seed_fixture_state(&mut self) {
        let mine = self.sel().and_then(|m| m.stats.as_ref()).and_then(|s| s.power.clone()).map(|status| PowerInfo {
            battery: true,
            status: Some(status),
            settings: PowerSettings { replugged: self.sel_id() == "linux", stop_at_critical: self.sel_id() == "linux", ..Default::default() },
            ..Default::default()
        });
        self.pw.mine = mine;
        self.seed_accounts(vec![
            AccountInfo { name: "Claude".into(), default: true, ready: true },
            AccountInfo { name: "work".into(), default: false, ready: false },
        ]);
        self.seed_providers(
            vec![parse::<Provider>(json!({"name": "Codex", "kind": "codex", "models": {"opus": "gpt-5.5", "sonnet": "gpt-5.5"}, "has_token": true}))],
            vec![parse::<ProviderKind>(json!({"id": "glm", "name": "GLM"}))],
        );
        self.seed_channels(vec![parse::<ChannelInfo>(json!({
            "id": "telegram", "name": "Telegram", "available": true, "connected": true, "has_secret": true,
            "waiting": [{"code": "K7QX", "name": "Asha", "username": "asha"}],
        }))]);
    }
}

fn fixture_mac_power() -> Power {
    Power { level: 86, source: "ac".into(), charging: true, minutes_to_full: 38, capacity: 91, cycles: 412, adapter_w: 96, condition: "Normal".into(), ..Default::default() }
}

fn fixture_linux_power() -> Power {
    Power { level: 18, source: "battery".into(), minutes_left: 30, capacity: 94, cycles: 183, limit: 80, ..Default::default() }
}

/// Today at a local wall time, as unix seconds.
fn today_at(h: i64, m: i64) -> i64 {
    let off = super::clock::local_offset();
    let now = super::clock::now_secs();
    let day = (now + off).div_euclid(86400) * 86400;
    day + h * 3600 + m * 60 - off
}

/// The hub's record: two phones' worth of delivery, the low alert sent at
/// 16:29, and (gone) linux last seen at 16:42 on 12%, its offline alert at 16:44.
fn fixture_hub(gone: bool) -> PowerInfo {
    let all = || vec!["phone".to_string(), "telegram".to_string(), "desktop".to_string()];
    let mut linux = fixture_linux_power();
    let mut alerts = vec![PowerAlert {
        id: 1, machine: "linux".into(), name: "linux".into(), kind: "low".into(), level: 20,
        title: "linux battery at 20%".into(), body: String::new(), at: today_at(16, 29), sent_to: all(), desktop: true,
    }];
    if gone {
        linux.level = 12;
        alerts.push(PowerAlert {
            id: 2, machine: "linux".into(), name: "linux".into(), kind: "offline".into(), level: 12,
            title: "linux went offline".into(), body: String::new(), at: today_at(16, 44), sent_to: all(), desktop: true,
        });
    }
    PowerInfo {
        hub: true,
        phones: 1,
        chats: 1,
        telegram_bot: true,
        peers: vec![PowerPeer {
            id: "linux".into(),
            name: "linux".into(),
            last_seen: super::clock::format_rfc3339(today_at(16, 42)),
            status: Some(linux),
            settings: Default::default(),
            online: !gone,
            offline_sent: gone,
        }],
        alerts,
        ..Default::default()
    }
}
