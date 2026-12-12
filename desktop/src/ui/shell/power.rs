// The battery a machine's sidebar row carries (internal/server/power.go):
// only while that machine runs on battery, or, offline, the level it was last
// seen at on battery and when.

use super::Shell;
use crate::api::battery::{self as bat, Glyph};
use crate::api::settings::PowerInfo;

/// What this app keeps of the hub's power.
#[derive(Default)]
pub(super) struct PowerWatch {
    /// The hub's last answer: every machine's last reading.
    pub hub: Option<PowerInfo>,
}

impl Shell {
    /// Whether a machine reports a battery (it is a laptop, whatever its name).
    pub(super) fn machine_has_battery(&self, key: &str) -> bool {
        self.lists.get(key).and_then(|l| l.stats.as_ref()).is_some_and(|s| s.power.is_some())
    }

    /// The battery a machine's sidebar row carries: only while it runs on
    /// one, or, offline, the level it was last seen at on battery and when.
    pub(super) fn machine_glyph(&self, key: &str) -> Option<Glyph> {
        let offset = crate::ui::settings::clock::local_offset();
        let l = self.lists.get(key);
        let stats = l.and_then(|l| l.stats.as_ref());
        if !self.machine_reach(key).is_offline() {
            return bat::glyph(stats.and_then(|s| s.power.as_ref()), stats.and_then(|s| s.power_alerts.as_ref()), false, None, offset);
        }
        // Offline: what this run heard last, else the hub's record of it (an
        // app started after the machine went quiet has heard nothing).
        let heard = l.map(|l| l.heard_at).filter(|t| *t > 0).map(|t| t / 1000);
        if let (Some(p), Some(at)) = (stats.and_then(|s| s.power.as_ref()), heard) {
            return bat::glyph(Some(p), None, true, Some(at), offset);
        }
        let peer = self.power.hub.as_ref()?.peers.iter().find(|p| p.id == key)?;
        bat::glyph(peer.status.as_ref(), Some(&peer.settings), true, peer.last_seen_secs(), offset)
    }
}
