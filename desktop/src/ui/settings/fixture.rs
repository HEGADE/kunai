// The reference fleet Settings draws under --fixture, so its screens can be
// built and screenshot without a server: this MacBook, a linux box online
// and an ubuntu box offline, two Claude accounts (one signed out), Codex
// added, and somebody waiting to be let in on Telegram. Nothing here is ever
// sent anywhere: `fixture` stops every request at the door (mod.rs `call`).

use super::{Machine, SettingsView};
use crate::api::settings::{AccountInfo, Api, ChannelInfo, MachineInfo, MachineStats, Provider, ProviderKind};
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
        self.machines_loaded = true;
        self.picked = super::fleet::opened_on(&self.machines, &self.view, self.hub.base());
        self.seed_fixture_state();
    }

    /// What every fixture machine's pages show (each machine shows the same).
    pub(super) fn seed_fixture_state(&mut self) {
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
