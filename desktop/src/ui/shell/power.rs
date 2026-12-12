// Power alerts, as the desktop app hears them, and the battery a machine's
// sidebar row carries (internal/server/power.go).
//
// Delivery is the hub's job: it keeps the alerts it sent in GET /api/power,
// each with a sequence number, and this app asks for them every POLL and
// shows each new one it has not seen as a system notification (UNUser-
// NotificationCenter in the Mac app's bundle, D-Bus on Linux, both through
// GPUI). The first answer is a baseline, never announced, or starting the app
// would replay the hub's last twenty alerts. The words are the hub's own, the
// same ones the phone and Telegram got.
//
// The one alert the hub cannot send is about itself: if the hub runs out,
// nothing is left to say so. So this app watches the hub on its own: last
// seen on battery, silent for OFFLINE_AFTER, and it posts the same "went
// offline" locally.

use super::Shell;
use crate::api::battery::{self as bat, Glyph};
use crate::api::settings::{Api, PowerInfo, req};
use gpui::{AppContext as _, Context, SharedString, SystemNotification};
use std::time::Duration;

/// How often the hub is asked for new alerts.
const POLL: Duration = Duration::from_secs(15);
/// How long the hub must be silent, last seen on battery, before this app says
/// it went offline: the server's power.OfflineAfter.
const OFFLINE_AFTER_MS: i64 = 2 * 60 * 1000;

/// What this app keeps of the hub's power.
#[derive(Default)]
pub(super) struct PowerWatch {
    /// The hub's last answer: its alerts, and every machine's last reading.
    pub hub: Option<PowerInfo>,
    /// The newest alert id announced (or seen at start); None before the
    /// first answer.
    seen: Option<i64>,
    /// The local "hub went offline" has been posted, until it answers again.
    hub_gone_sent: bool,
}

/// The alerts newer than `seen` that ask for the desktop, and the new mark.
pub(super) fn fresh(info: &PowerInfo, seen: Option<i64>) -> (Vec<(i64, String, String)>, i64) {
    let top = info.alerts.iter().map(|a| a.id).max().unwrap_or(0).max(seen.unwrap_or(0));
    let Some(seen) = seen else { return (Vec::new(), top) };
    let out = info.alerts.iter().filter(|a| a.id > seen && a.desktop).map(|a| (a.id, a.title.clone(), a.body.clone())).collect();
    (out, top)
}

impl Shell {
    /// Starts asking the hub for alerts. Not over the fixture.
    pub(super) fn watch_power(&mut self, cx: &mut Context<Self>) {
        self._tasks.push(cx.spawn(async move |this, cx| {
            loop {
                let base = this.update(cx, |this, _| if this.fixture_rows.is_some() { None } else { this.client.as_ref().map(|c| c.base().to_string()) }).ok().flatten();
                if let Some(base) = base {
                    let res = cx.background_spawn(async move { Api::new(&base).fetch::<PowerInfo>(&req::power()) }).await;
                    if this.update(cx, |this, cx| this.on_power(res.ok(), cx)).is_err() {
                        break;
                    }
                }
                cx.background_executor().timer(POLL).await;
            }
        }));
    }

    fn on_power(&mut self, info: Option<PowerInfo>, cx: &mut Context<Self>) {
        match info {
            Some(info) => {
                let (posts, top) = fresh(&info, self.power.seen);
                self.power.seen = Some(top);
                self.power.hub_gone_sent = false;
                for (id, title, body) in posts {
                    post(cx, format!("power/{id}"), title, body);
                }
                self.power.hub = Some(info);
                cx.notify();
            }
            None => self.notice_hub_gone(cx),
        }
    }

    /// The hub stopped answering: if it was last seen on battery and wanted
    /// to be watched, say so here, once.
    fn notice_hub_gone(&mut self, cx: &mut Context<Self>) {
        if self.power.hub_gone_sent {
            return;
        }
        let Some(l) = self.lists.get("") else { return };
        let Some(st) = l.stats.as_ref() else { return };
        let (Some(p), heard) = (st.power.as_ref(), l.heard_at) else { return };
        let watch = st.power_alerts.as_ref().is_none_or(|s| s.offline);
        if !p.on_battery() || !watch || heard == 0 || super::now_ms() - heard < OFFLINE_AFTER_MS {
            return;
        }
        self.power.hub_gone_sent = true;
        let name = super::short_host(&st.hostname);
        let at = bat::clock(heard / 1000, crate::ui::settings::clock::local_offset());
        post(
            cx,
            "power/hub-offline".into(),
            format!("{name} went offline"),
            format!("Last seen at {at}, on battery at {}%. It may have run out or gone to sleep.", p.level),
        );
    }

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

fn post(cx: &mut Context<Shell>, tag: String, title: String, body: String) {
    if std::env::var_os("KUNAI_DESKTOP_DEBUG").is_some() {
        eprintln!("[notify] {tag} | {title} | {body}");
    }
    cx.show_system_notification(SystemNotification { tag: SharedString::from(tag), title: title.into(), body: body.into(), actions: Vec::new() });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::settings::PowerAlert;

    fn alert(id: i64, desktop: bool) -> PowerAlert {
        PowerAlert { id, desktop, title: format!("t{id}"), ..Default::default() }
    }

    #[test]
    fn the_first_answer_is_a_baseline_then_only_new_ones() {
        let info = PowerInfo { alerts: vec![alert(5, true), alert(6, true)], ..Default::default() };
        let (posts, top) = fresh(&info, None);
        assert!(posts.is_empty());
        assert_eq!(top, 6);
        let info = PowerInfo { alerts: vec![alert(5, true), alert(6, true), alert(7, true), alert(8, false)], ..Default::default() };
        let (posts, top) = fresh(&info, Some(6));
        assert_eq!(posts.iter().map(|p| p.0).collect::<Vec<_>>(), [7]); // 8's machine turned the desktop off
        assert_eq!(top, 8);
        // A hub that restarted with nothing kept does not move the mark back.
        let (posts, top) = fresh(&PowerInfo::default(), Some(8));
        assert!(posts.is_empty());
        assert_eq!(top, 8);
    }
}
