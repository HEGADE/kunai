// Power: the battery, and who hears about it when power changes
// (internal/server/power.go). Only a machine with a battery has the page.
//
// The sections follow the reason somebody opens it: what is the battery doing
// (the instrument, battery.rs), what will tell me (Alerts), where does it go
// (Send alerts to), what if it dies (When it runs out). Everything but the
// instrument is an ordinary Settings row.
//
// A threshold sits where a value sits: the low and critical rows keep their
// switch as the row's one action and put a drop-down narrowed to 124px on the
// column's left edge, dimmed while the alert is off.
//
// Two servers answer for one page. The machine itself has its battery and its
// settings; the HUB (the server this app runs beside) has what delivery
// needs: how many phones and chats it can reach, the alerts it has sent, and
// the last reading of every machine, which is all there is to show once a
// machine has gone quiet. An offline machine's page is that reading, frozen,
// and one row saying its settings wait until it is back.

use super::battery::{self, PlateCell, StateBlock, StateIcon};
use super::look::{self, look};
use super::rows::{self, Dot, Item};
use super::{Machine, SettingsView, Tab, fail};
use crate::api::battery::{self as bat, Glyph};
use crate::api::settings::{PowerAlert, PowerInfo, PowerPeer, req};
use crate::api::wire::{Power, PowerSettings};
use crate::ui::settings::clock;
use gpui::{AnyElement, Context, Window, div, prelude::*, px};

#[derive(Default)]
pub struct State {
    /// The selected machine's own answer.
    pub mine: Option<PowerInfo>,
    /// The hub's answer: delivery, sent alerts, the fleet's last readings.
    pub hub: Option<PowerInfo>,
    busy: bool,
}

const LOW: [i64; 7] = [10, 15, 20, 25, 30, 40, 50];
const CRITICAL: [i64; 4] = [3, 5, 8, 10];

/// "your phone, Telegram and this app".
fn channels(sent_to: &[String]) -> Option<String> {
    let words: Vec<&str> = sent_to
        .iter()
        .filter_map(|c| match c.as_str() {
            "phone" => Some("your phone"),
            "telegram" => Some("Telegram"),
            "desktop" => Some("this app"),
            _ => None,
        })
        .collect();
    match words.as_slice() {
        [] => None,
        [one] => Some(one.to_string()),
        [rest @ .., last] => Some(format!("{} and {last}", rest.join(", "))),
    }
}

fn plural(n: i64, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

/// The state block beside the number, word for word.
pub fn state_block(p: &Power, s: &PowerSettings, name: &str, offline: Option<i64>) -> StateBlock {
    if let Some(seen) = offline {
        let on = if p.on_battery() { "on battery" } else { "on power" };
        return StateBlock {
            icon: StateIcon::Ring,
            title: "Offline".into(),
            detail: Some((format!("Since {}, {on}", bat::clock(seen, clock::local_offset())), false)),
            warn: None,
        };
    }
    let _ = name;
    if p.charging {
        let detail = (p.minutes_to_full > 0).then(|| (format!("Full in {}", bat::duration(p.minutes_to_full)), false));
        return StateBlock { icon: StateIcon::Line("line-bolt"), title: "Charging".into(), detail, warn: None };
    }
    if !p.on_battery() {
        let detail = (p.limit > 0 && p.level >= p.limit - 1).then(|| (format!("Held at {}%", p.limit), false));
        return StateBlock { icon: StateIcon::Line("line-plug"), title: "On power, not charging".into(), detail, warn: None };
    }
    let detail = if p.minutes_left > 0 {
        (format!("About {} left", bat::duration(p.minutes_left)), false)
    } else {
        ("Working out time left".into(), true)
    };
    let warn = if s.critical && p.level <= s.critical_at {
        Some(format!("Below your {}% alert", s.critical_at))
    } else if s.low && p.level <= s.low_at {
        Some(format!("Below your {}% alert", s.low_at))
    } else {
        None
    };
    StateBlock { icon: StateIcon::Line("line-battery"), title: "On battery".into(), detail: Some(detail), warn }
}

/// The plate under the instrument: a Mac's health and adapter, or a Linux
/// laptop's capacity, cycles and charge limit. A field the machine does not
/// report is left out rather than shown empty.
pub fn plate(p: &Power, offline: bool) -> Vec<PlateCell> {
    let cell = |label, value: String| PlateCell { label, value, dot: None, lock: false, quiet: false };
    let mut out = Vec::new();
    if !p.condition.is_empty() {
        let fine = p.condition.eq_ignore_ascii_case("normal");
        let value = if fine { "Normal".to_string() } else { "Service recommended".to_string() };
        out.push(PlateCell { dot: Some(if fine { Dot::On } else { Dot::Warn }), ..cell("Condition", value) });
    }
    if p.capacity > 0 {
        out.push(cell("Capacity", format!("{}% of new", p.capacity)));
    }
    if p.cycles > 0 {
        out.push(cell("Charge cycles", p.cycles.to_string()));
    }
    if !p.condition.is_empty() || p.adapter_w > 0 {
        // The adapter is a Mac's line; a Mac on battery says so.
        if p.adapter_w > 0 && !offline {
            out.push(cell("Power adapter", format!("{} W", p.adapter_w)));
        } else if p.on_battery() && !offline {
            out.push(PlateCell { quiet: true, ..cell("Power adapter", "Not connected".into()) });
        }
    }
    if p.limit > 0 {
        out.push(PlateCell { lock: true, ..cell("Charge limit", format!("{}%", p.limit)) });
    }
    out
}

impl SettingsView {
    /// Reads the selected machine's power, and the hub's.
    pub(super) fn load_power(&mut self, cx: &mut Context<Self>) {
        if self.fixture {
            return;
        }
        self.call(req::power(), cx, |this, res: anyhow::Result<PowerInfo>, _| {
            if let Ok(info) = res {
                this.pw.mine = Some(info);
            }
        });
        self.load_hub_power(cx);
    }

    /// The hub's record of the fleet: delivery, sent alerts, and the last
    /// reading of a machine that has gone quiet (the tree's offline glyph).
    pub(super) fn load_hub_power(&mut self, cx: &mut Context<Self>) {
        if self.fixture {
            return;
        }
        let hub = self.hub.clone();
        self.spawn(cx, move || hub.fetch::<PowerInfo>(&req::power()), |this, res, _| {
            if let Ok(info) = res {
                this.pw.hub = Some(info);
            }
        });
    }

    /// What the hub last knew of a machine.
    fn hub_peer(&self, id: &str) -> Option<&PowerPeer> {
        self.pw.hub.as_ref()?.peers.iter().find(|p| p.id == id)
    }

    /// Whether a machine has a battery, and the glyph its tree heading shows.
    pub(super) fn machine_battery(&self, m: &Machine) -> (bool, Option<Glyph>) {
        let stats = m.stats.as_ref();
        let peer = self.hub_peer(&m.info.id);
        let battery = stats.is_some_and(|s| s.power.is_some()) || peer.is_some_and(|p| p.status.is_some());
        let glyph = if m.reach.is_offline() {
            let p = peer.and_then(|p| p.status.as_ref());
            bat::glyph(p, peer.map(|p| &p.settings), true, peer.and_then(|p| p.last_seen_secs()), clock::local_offset())
        } else {
            bat::glyph(stats.and_then(|s| s.power.as_ref()), stats.and_then(|s| s.power_alerts.as_ref()), false, None, clock::local_offset())
        };
        (battery, glyph)
    }

    /// The selected machine's settings, from its own answer or its stats.
    fn power_settings(&self) -> PowerSettings {
        self.pw
            .mine
            .as_ref()
            .map(|i| i.settings.clone())
            .or_else(|| self.sel_stats().and_then(|s| s.power_alerts.clone()))
            .unwrap_or_default()
    }

    fn save_power(&mut self, set: PowerSettings, cx: &mut Context<Self>) {
        if self.pw.busy {
            return;
        }
        // Shown at once: a switch that waits a round trip to move reads as
        // a switch that did not take the click.
        if let Some(i) = self.pw.mine.as_mut() {
            i.settings = set.clone();
        }
        if self.fixture {
            cx.notify();
            return;
        }
        self.pw.busy = true;
        self.call(req::set_power(&set), cx, |this, res: anyhow::Result<PowerInfo>, cx| {
            this.pw.busy = false;
            match res {
                Ok(info) => this.pw.mine = Some(info),
                Err(e) => {
                    fail(cx, "Could not change power alerts", e);
                    this.load_power(cx);
                }
            }
        });
    }

    fn change_power(&mut self, f: impl FnOnce(&mut PowerSettings), cx: &mut Context<Self>) {
        let mut set = self.power_settings();
        f(&mut set);
        // Critical always stays under low, as the server holds it.
        if set.critical_at >= set.low_at {
            set.critical_at = CRITICAL.iter().copied().filter(|c| *c < set.low_at).max().unwrap_or(3);
        }
        self.save_power(set, cx);
    }

    /// A switch bound to one setting.
    fn power_switch(&self, key: &'static str, on: bool, cx: &mut Context<Self>, set: fn(&mut PowerSettings, bool)) -> AnyElement {
        rows::switch(key, on, !self.pw.busy, cx.listener(move |this, _, _, cx| this.change_power(|s| set(s, !on), cx)))
    }

    /// A threshold: "Below 20%", in the value's place, 124 wide.
    fn threshold(&self, key: &str, choices: Vec<i64>, current: i64, on: bool, cx: &mut Context<Self>, set: fn(&mut PowerSettings, i64)) -> AnyElement {
        let entries = choices.iter().map(|v| Item::new(v.to_string(), format!("Below {v}%"))).collect();
        let pick = self.dropdown(key, format!("Below {current}%"), entries, &current.to_string(), on && !self.pw.busy, cx, move |this, v, cx| {
            if let Ok(n) = v.parse::<i64>() {
                this.change_power(|s| set(s, n), cx);
            }
        });
        div().w(px(124.)).flex_none().child(pick).into_any_element()
    }

    pub(super) fn render_power(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(m) = self.sel() else { return Vec::new() };
        let (id, label, offline) = (m.info.id.clone(), m.info.label.clone(), m.reach.is_offline());
        let name = if m.info.is_self { super::tree::here_name().to_string() } else { label.clone() };
        let reduced = crate::ui::motion::reduced(cx);
        let offset = clock::local_offset();

        if offline {
            return self.render_power_offline(&id, &label, reduced, offset);
        }

        let reading = self.pw.mine.as_ref().and_then(|i| i.status.clone()).or_else(|| self.sel_stats().and_then(|s| s.power.clone()));
        let Some(p) = reading else {
            let msg = if self.sel_stats().is_some() { "This machine has no battery." } else { "Reading the battery\u{2026}" };
            return vec![rows::section("Battery", None, rows::note(msg, None)).into_any_element()];
        };
        let s = self.power_settings();
        let mut out = Vec::new();

        // Battery.
        let inst = battery::instrument(&id, &p, &s, false, state_block(&p, &s, &name, None), plate(&p, false), reduced);
        let mut lines: Vec<String> = Vec::new();
        if p.on_battery() && p.level <= s.low_at {
            if let Some(to) = self.last_alert(&id, &["low", "critical"]).and_then(|a| Some((channels(&a.sent_to)?, a.at))) {
                lines.push(format!("Alert sent to {} at {}.", to.0, bat::clock(to.1, offset)));
            }
        }
        if p.limit > 0 {
            lines.push(format!("The charge limit is set on {label} itself. Changing it needs an admin grant there, so kunai only reads it."));
        }
        let notes = div().flex().flex_col().children(lines.into_iter().enumerate().map(|(i, t)| rows::note(t, None).when(i > 0, |d| d.pt(px(4.)))));
        out.push(rows::section("Battery", None, div().flex().flex_col().child(inst).child(notes)).into_any_element());

        // Alerts.
        let low_choices: Vec<i64> = LOW.iter().copied().filter(|v| *v > s.critical_at).collect();
        let crit_choices: Vec<i64> = CRITICAL.iter().copied().filter(|v| *v < s.low_at).collect();
        let group = rows::group()
            .child(rows::irow(true, "line-unplug").child(rows::label("Unplugged from power")).child(rows::switch_col(self.power_switch("pw-unplug", s.unplugged, cx, |s, v| s.unplugged = v))))
            .child(rows::irow(false, "line-plug").child(rows::label("Back on power")).child(rows::switch_col(self.power_switch("pw-replug", s.replugged, cx, |s, v| s.replugged = v))))
            .child(
                rows::irow(false, "line-bat-low")
                    .child(rows::label("Battery low"))
                    .child(rows::col().child(self.threshold("pw-low", low_choices, s.low_at, s.low, cx, |s, v| s.low_at = v)).child(self.power_switch("pw-low-on", s.low, cx, |s, v| s.low = v))),
            )
            .child(
                rows::irow(false, "line-bat-crit")
                    .child(rows::label("Battery critical"))
                    .child(rows::col().child(self.threshold("pw-crit", crit_choices, s.critical_at, s.critical, cx, |s, v| s.critical_at = v)).child(self.power_switch("pw-crit-on", s.critical, cx, |s, v| s.critical = v))),
            );
        out.push(rows::section("Alerts", None, div().flex().flex_col().child(group).child(rows::note("Each alert is sent once until the battery charges again.", None))).into_any_element());

        // Send alerts to: what the hub can reach.
        let hub = self.pw.hub.as_ref();
        let (phones, chats) = (hub.map_or(0, |h| h.phones), hub.map_or(0, |h| h.chats));
        let hub_self = self.machines.iter().find(|m| m.info.is_self).map(|m| m.info.id.clone());
        let phone_status = if phones > 0 { rows::status(Dot::On, plural(phones, "phone", "phones")).into_any_element() } else { rows::quiet("Not set up").into_any_element() };
        let chat_status = if chats > 0 { rows::status(Dot::On, plural(chats, "chat", "chats")).into_any_element() } else { rows::quiet("Not set up").into_any_element() };
        let chat_action = if chats > 0 {
            self.power_switch("pw-telegram", s.telegram, cx, |s, v| s.telegram = v)
        } else {
            rows::link("pw-telegram-setup", "Set up", cx.listener(move |this, _, _, cx| this.open_page(hub_self.clone(), Tab::Channels, cx))).into_any_element()
        };
        let group = rows::group()
            .child(rows::irow(true, "line-phone").child(rows::label("Phone")).child(rows::col().child(phone_status).child(self.power_switch("pw-phone", s.phone, cx, |s, v| s.phone = v))))
            .child(rows::irow(false, "line-chat").child(rows::label("Telegram")).child(rows::col().child(chat_status).child(chat_action)))
            .child(
                rows::irow(false, "line-monitor")
                    .child(rows::label("Desktop app"))
                    .child(rows::col().child(rows::status(Dot::On, super::tree::here_name())).child(self.power_switch("pw-desktop", s.desktop, cx, |s, v| s.desktop = v))),
            );
        out.push(
            rows::section("Send alerts to", None, div().flex().flex_col().child(group).child(rows::note("Alerts name the machine and the battery level, never what a session is doing.", None)))
                .into_any_element(),
        );

        // When it runs out.
        let group = rows::group()
            .child(rows::irow(true, "line-shield").child(rows::label("Stop sessions at critical")).child(rows::switch_col(self.power_switch("pw-stop", s.stop_at_critical, cx, |s, v| s.stop_at_critical = v))))
            .child(rows::irow(false, "line-wifi-off").child(rows::label("Alert if it goes offline on battery")).child(rows::switch_col(self.power_switch("pw-offline", s.offline, cx, |s, v| s.offline = v))));
        out.push(
            rows::section(
                "When it runs out",
                None,
                div().flex().flex_col().child(group).child(rows::note(
                    "Stopping first means no edit is cut off halfway, and each session can be reopened from Recent. A machine that has died cannot say so, so another machine watches and sends that alert.",
                    None,
                )),
            )
            .into_any_element(),
        );
        out
    }

    /// The newest alert the hub sent about a machine, of one of `kinds`.
    fn last_alert(&self, machine: &str, kinds: &[&str]) -> Option<&PowerAlert> {
        self.pw.hub.as_ref()?.alerts.iter().rev().find(|a| a.machine == machine && kinds.contains(&a.kind.as_str()))
    }

    /// An offline machine: its last reading, frozen, and nothing to change.
    fn render_power_offline(&self, id: &str, label: &str, reduced: bool, offset: i64) -> Vec<AnyElement> {
        let peer = self.hub_peer(id);
        let reading = peer.and_then(|p| p.status.clone()).or_else(|| self.sel_stats().and_then(|s| s.power.clone()));
        let settings = peer.map(|p| p.settings.clone()).or_else(|| self.sel_stats().and_then(|s| s.power_alerts.clone())).unwrap_or_default();
        let mut out = Vec::new();
        if let Some(p) = reading {
            let seen = peer.and_then(|p| p.last_seen_secs());
            let mut notes = div().flex().flex_col();
            let hub_name = self.machines.iter().find(|m| m.info.is_self).map(|_| super::tree::here_name().to_string()).unwrap_or_else(|| "kunai".into());
            let note = match (p.on_battery(), self.last_alert(id, &["offline"]).and_then(|a| Some((channels(&a.sent_to)?, a.at)))) {
                (true, Some((to, at))) => format!("It may have run out or gone to sleep. {hub_name} sent the offline alert to {to} at {}.", bat::clock(at, offset)),
                (true, None) => "It may have run out or gone to sleep.".to_string(),
                (false, _) => "It was on power when it went quiet.".to_string(),
            };
            notes = notes.child(rows::note(note, None));
            let inst = battery::instrument(id, &p, &settings, true, state_block(&p, &settings, label, Some(seen.unwrap_or(0))), plate(&p, true), reduced);
            out.push(rows::section("Battery when last seen", None, div().flex().flex_col().child(inst).child(notes)).into_any_element());
        } else {
            out.push(rows::section("Battery when last seen", None, rows::note(format!("{label} is offline, and no reading of its battery is on record."), None)).into_any_element());
        }
        let row = rows::row(true).child(rows::no_icon()).child(rows::quiet(format!("Alerts for {label} can be changed once it is back.")).text_size(px(look::TEXT)));
        out.push(rows::section("Alerts", None, rows::group().child(row)).into_any_element());
        let _ = look();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bat(level: i64, left: i64) -> Power {
        Power { level, source: "battery".into(), minutes_left: left, ..Default::default() }
    }

    #[test]
    fn the_state_block_says_what_the_design_says() {
        let s = PowerSettings::default();
        let b = state_block(&bat(18, 30), &s, "linux", None);
        assert_eq!(b.title, "On battery");
        assert_eq!(b.detail, Some(("About 30\u{a0}min left".into(), false)));
        assert_eq!(b.warn.as_deref(), Some("Below your 20% alert"));
        let b = state_block(&bat(64, 0), &s, "linux", None);
        assert_eq!(b.detail, Some(("Working out time left".into(), true)));
        assert_eq!(b.warn, None);
        let charging = Power { level: 86, source: "ac".into(), charging: true, minutes_to_full: 38, ..Default::default() };
        let b = state_block(&charging, &s, "mac", None);
        assert_eq!((b.title.as_str(), b.detail), ("Charging", Some(("Full in 38\u{a0}min".into(), false))));
        let held = Power { level: 80, source: "ac".into(), limit: 80, ..Default::default() };
        let b = state_block(&held, &s, "linux", None);
        assert_eq!((b.title.as_str(), b.detail), ("On power, not charging", Some(("Held at 80%".into(), false))));
    }

    #[test]
    fn the_plate_reads_each_platform() {
        let mac = Power { level: 86, source: "ac".into(), charging: true, capacity: 91, cycles: 412, adapter_w: 96, condition: "Normal".into(), ..Default::default() };
        let labels: Vec<&str> = plate(&mac, false).iter().map(|c| c.label).collect();
        assert_eq!(labels, ["Condition", "Capacity", "Charge cycles", "Power adapter"]);
        let linux = Power { level: 18, source: "battery".into(), capacity: 94, cycles: 183, limit: 80, ..Default::default() };
        let cells = plate(&linux, false);
        let labels: Vec<&str> = cells.iter().map(|c| c.label).collect();
        assert_eq!(labels, ["Capacity", "Charge cycles", "Charge limit"]);
        assert!(cells[2].lock);
        // A Mac off its adapter says so.
        let mac_bat = Power { source: "battery".into(), condition: "Normal".into(), ..Default::default() };
        assert!(plate(&mac_bat, false).iter().any(|c| c.label == "Power adapter" && c.value == "Not connected"));
    }

    #[test]
    fn channels_read_as_a_sentence() {
        let v = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(channels(&v(&["phone", "telegram", "desktop"])).as_deref(), Some("your phone, Telegram and this app"));
        assert_eq!(channels(&v(&["telegram"])).as_deref(), Some("Telegram"));
        assert_eq!(channels(&v(&[])), None);
    }
}
