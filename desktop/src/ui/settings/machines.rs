// The fleet, on the App tab: every machine, what it runs (on hover), updating
// one, finding and adding machines, removing one, and opening one's settings
// (the machine card's Switch does the same from any other tab). About says
// which kunai this app talks to and checks for a newer one.
//
// The update control lives here as well as in any nudge elsewhere on purpose:
// on the web the home banner was once the only way to update, a refactor
// dropped it, and a machine was left unable to offer the update that would
// have fixed it. Settings is where you go to act on a machine.

use super::look::{self, look};
use super::rows::{self, Dot, Item};
use super::{Machine, SettingsView, Tab, fail};
use crate::api::settings::{Api, MachineInfo, MachineStats, latest_version, req, update_available};
use futures::StreamExt;
use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct State {
    pub(super) adding_open: bool,
    adding: bool,
    discovering: bool,
    /// The newest version on this machine's channel, once asked.
    latest: Option<String>,
    version_asked: bool,
    version_error: Option<String>,
    /// Per machine id: download progress (negative while unknown, 1 once
    /// restarting) for an update in flight.
    updating: HashMap<String, f32>,
    update_error: HashMap<String, String>,
}

const RESTART_WAIT: Duration = Duration::from_secs(90);

impl SettingsView {
    /// After the machine list loads: ask once which version is newest, now
    /// that this machine's channel is known.
    pub(super) fn after_machines(&mut self, cx: &mut Context<Self>) {
        if self.mach.version_asked {
            return;
        }
        let Some(channel) = self.machines.iter().find(|m| m.info.is_self).and_then(|m| m.stats.as_ref()).map(|s| s.channel.clone()) else {
            return;
        };
        self.mach.version_asked = true;
        self.spawn(cx, move || latest_version(&channel), |this, res, _| match res {
            Ok(v) => this.mach.latest = Some(v),
            Err(e) => this.mach.version_error = Some(e.to_string()),
        });
    }

    fn outdated(&self, s: Option<&MachineStats>) -> bool {
        match (s, &self.mach.latest) {
            (Some(s), Some(l)) => update_available(&s.kunai_version, l, &s.channel),
            _ => false,
        }
    }

    fn update_label(&self, id: &str) -> String {
        match self.mach.updating.get(id) {
            None if self.mach.update_error.contains_key(id) => "Retry".into(),
            None => "Update".into(),
            Some(p) if *p >= 1. => "Restarting\u{2026}".into(),
            Some(p) if *p >= 0. => format!("{}%", (p * 100.).round() as i64),
            Some(_) => "Updating\u{2026}".into(),
        }
    }

    /// Asks a machine to update itself, follows the download, then watches it
    /// come back and says what happened, because silence is a lie either way.
    fn update_machine(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(m) = self.machines.iter().find(|m| m.info.id == id) else { return };
        let api = m.api.clone();
        let before = m.stats.as_ref().map(|s| s.kunai_version.clone()).unwrap_or_default();
        let os = m.stats.as_ref().map(|s| s.os.clone()).unwrap_or_default();
        self.mach.updating.insert(id.clone(), -1.);
        self.mach.update_error.remove(&id);
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<f32>();
        let worker = api.clone();
        let download = cx.background_spawn(async move { worker.update(|p| _ = tx.unbounded_send(p)) });
        cx.spawn(async move |this, cx| {
            let id2 = id.clone();
            let progress = async {
                while let Some(p) = rx.next().await {
                    let _ = this.update(cx, |this, cx| {
                        this.mach.updating.insert(id2.clone(), p);
                        cx.notify();
                    });
                }
            };
            progress.await;
            if let Err(e) = download.await {
                let _ = this.update(cx, |this, cx| {
                    this.mach.updating.remove(&id);
                    this.mach.update_error.insert(id.clone(), e.to_string());
                    cx.notify();
                });
                return;
            }
            let _ = this.update(cx, |this, cx| {
                this.mach.updating.insert(id.clone(), 1.);
                cx.notify();
            });
            // Watch it come back. Success is being on the build we were
            // trying to reach, or at least on a different one than before.
            let latest = this.update(cx, |this, _| this.mach.latest.clone()).ok().flatten().unwrap_or_default();
            let start = Instant::now();
            let mut seen = String::new();
            let mut back = false;
            loop {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                let api = api.clone();
                let stats = cx.background_spawn(async move { api.fetch::<MachineStats>(&req::stats()) }).await;
                if let Ok(s) = &stats {
                    seen = s.kunai_version.clone();
                    if seen == latest || seen != before {
                        back = true;
                        break;
                    }
                }
                if start.elapsed() > RESTART_WAIT {
                    let hint = match os.as_str() {
                        "darwin" => "on the machine, run: launchctl kickstart -k gui/$UID/com.kunai.agent \u{b7} log: ~/.kunai/kunai.log",
                        "linux" => "on the machine, run: systemctl --user restart kunai \u{b7} log: journalctl --user -u kunai",
                        _ => "check the machine's service and log",
                    };
                    let msg = if seen.is_empty() {
                        format!("not back after {}s; {hint}", RESTART_WAIT.as_secs())
                    } else if latest.is_empty() {
                        format!("still on {seen} after restarting; {hint}")
                    } else {
                        format!("still on {seen} after restarting, not {latest}; {hint}")
                    };
                    let _ = this.update(cx, |this, _| _ = this.mach.update_error.insert(id.clone(), msg));
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.mach.updating.remove(&id);
                if back {
                    let name = this.machines.iter().find(|m| m.info.id == id).map(|m| m.info.label.clone()).unwrap_or_default();
                    crate::ui::shell::toast::success(cx, format!("{name} updated"), Some(format!("Now on {seen}.")));
                }
                this.load_machines(false, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// "Add a machine": install kunai on another computer over SSH. The sheet
    /// floats over the app; once it has added the machine, the list here is
    /// read again, and "Add a Claude account" lands on that machine's
    /// Accounts section.
    fn open_add_machine(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let (a, b) = (cx.weak_entity(), cx.weak_entity());
        let hooks = crate::ui::addmachine::Hooks {
            added: std::rc::Rc::new(move |_, cx| {
                let _ = a.update(cx, |this, cx| this.load_machines(false, cx));
            }),
            add_account: std::rc::Rc::new(move |m, cx| {
                let id = m.id.clone();
                let _ = b.update(cx, |this, cx| this.open_accounts_for(&id, cx));
            }),
        };
        crate::ui::addmachine::open(self.client.base(), hooks, window, cx);
    }

    pub(super) fn add_machine(&mut self, cx: &mut Context<Self>) {
        let url = self.text(&self.inputs.machine_url, cx).trim().to_string();
        let label = self.text(&self.inputs.machine_label, cx).trim().to_string();
        if url.is_empty() || self.mach.adding {
            return;
        }
        self.mach.adding = true;
        let hub = self.hub.clone();
        self.spawn(cx, move || hub.send(&req::add_machine(&label, &url)), |this, res, cx| {
            this.mach.adding = false;
            match res {
                Ok(_) => {
                    Self::set_text(&this.inputs.machine_label, "", cx);
                    Self::set_text(&this.inputs.machine_url, "", cx);
                    this.mach.adding_open = false;
                    this.load_machines(false, cx);
                }
                Err(e) => fail(cx, "Could not add the machine", e),
            }
        });
    }

    fn remove_machine(&mut self, id: String, cx: &mut Context<Self>) {
        let hub = self.hub.clone();
        self.spawn(cx, move || hub.send(&req::remove_machine(&id)), |this, res, cx| match res {
            Ok(_) => this.load_machines(false, cx),
            Err(e) => fail(cx, "Could not remove the machine", e),
        });
    }

    fn discover(&mut self, cx: &mut Context<Self>) {
        if self.mach.discovering {
            return;
        }
        self.mach.discovering = true;
        let hub = self.hub.clone();
        self.spawn(cx, move || hub.send(&req::discover()), |this, res, cx| {
            this.mach.discovering = false;
            if let Err(e) = res {
                fail(cx, "Could not look for machines", e);
            }
            this.load_machines(false, cx);
        });
    }

    /// One machine's line: what it runs, or why nothing is known about it.
    fn machine_sub(m: &Machine) -> String {
        match &m.stats {
            Some(s) => {
                let mut v = format!(
                    "kunai {} \u{b7} claude {}",
                    if s.kunai_version.is_empty() { "\u{2014}" } else { &s.kunai_version },
                    if s.claude_version.is_empty() { "\u{2014}" } else { &s.claude_version }
                );
                if !s.arch.is_empty() {
                    v.push_str(&format!(" \u{b7} {}/{}", s.os, s.arch));
                }
                v
            }
            None if !m.online => "Offline".into(),
            None if m.info.url.is_empty() => "this machine".into(),
            None => m.info.url.clone(),
        }
    }

    /// Asks again which version is newest, and says what that means here.
    fn check_version(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.machines.iter().find(|m| m.info.is_self).and_then(|m| m.stats.clone()) else { return };
        self.mach.version_asked = true;
        let channel = s.channel.clone();
        self.spawn(cx, move || latest_version(&channel), move |this, res, cx| match res {
            Ok(v) => {
                let newer = update_available(&s.kunai_version, &v, &s.channel);
                this.mach.latest = Some(v.clone());
                this.mach.version_error = None;
                if newer {
                    crate::ui::shell::toast::info(cx, "An update is ready", Some(format!("{v} is out.")));
                } else {
                    crate::ui::shell::toast::success(cx, "Up to date", None);
                }
            }
            Err(e) => fail(cx, "Could not check for updates", e),
        });
    }

    /// The Update link for a machine that is behind, or its progress.
    fn update_link(&self, i: usize, id: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self.machines.iter().find(|m| m.info.id == id)?;
        let busy = self.mach.updating.contains_key(id);
        if !busy && !self.outdated(m.stats.as_ref()) {
            return None;
        }
        let key = SharedString::from(format!("update-{i}"));
        if !busy && m.stats.as_ref().is_some_and(|s| s.updated_by == "app") {
            // The app carries this server and is its updater; the server
            // refuses to swap itself (it would break the app's signature).
            return Some(rows::idle_link(key, "Newer app available").into_any_element());
        }
        Some(if busy {
            rows::idle_link(key, self.update_label(id)).into_any_element()
        } else {
            let uid = id.to_string();
            rows::link(key, self.update_label(id), cx.listener(move |this, _, _, cx| this.update_machine(uid.clone(), cx))).into_any_element()
        })
    }

    fn start_add_by_address(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        self.close_flows(cx);
        self.mach.adding_open = true;
        Self::focus(&self.inputs.machine_url, window, cx);
        cx.notify();
    }

    /// The App tab's Machines group: every machine this app talks to. A row's
    /// menu opens that machine's settings or removes it; Update appears on a
    /// machine that is behind.
    pub(super) fn render_fleet(&mut self, window: &gpui::Window, cx: &mut Context<Self>) -> AnyElement {
        let l = look();
        let mut group = rows::group();
        if self.machines.is_empty() {
            group = group.child(rows::row(true).child(rows::quiet(if self.machines_loaded { "No machines yet" } else { "Reading the fleet\u{2026}" })));
        }
        let list: Vec<(MachineInfo, bool, String)> = self.machines.iter().map(|m| (m.info.clone(), m.online, Self::machine_sub(m))).collect();
        for (i, (info, online, sub)) in list.into_iter().enumerate() {
            let key = format!("machine-{i}");
            let mut col = rows::col().child(if !online {
                rows::status(Dot::Off, "Offline")
            } else if info.is_self {
                rows::status(Dot::On, "This one")
            } else {
                rows::status(Dot::On, "Online")
            });
            if let Some(link) = self.update_link(i, &info.id, cx) {
                col = col.child(link);
            }
            let mut entries = vec![Item::new("open", "Open its settings")];
            if !info.is_self {
                entries.push(Item::new("remove", format!("Remove {}", info.label)).danger().sep());
            }
            let id = info.id.clone();
            let menu = self.row_menu(&key, entries, cx, move |this, v, cx| match v.as_str() {
                "open" => {
                    this.pick_machine(id.clone(), cx);
                    this.go(Tab::Accounts, cx);
                }
                "remove" => this.remove_machine(id.clone(), cx),
                _ => {}
            });
            let k = key.clone();
            group = group.child(
                rows::row(i == 0)
                    .id(SharedString::from(key))
                    .relative()
                    .cursor_pointer()
                    .hover(|s| s.bg(look().flow_bg))
                    .tooltip(rows::tip(&sub))
                    .child(rows::icon_cell(rows::ico(if info.is_self { "laptop" } else { "hard-drives" }, 15., l.text2)))
                    .child(rows::label(info.label.clone()))
                    .child(col)
                    .children(menu)
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_menu(&k, cx))),
            );
        }
        if self.mach.adding_open {
            let can = !self.mach.adding && !self.text(&self.inputs.machine_url, cx).trim().is_empty();
            group = group.child(rows::flow_row().child(self.field(&self.inputs.machine_label, window, cx).flex_1().min_w_0())).child(
                rows::flow_row()
                    .child(self.field(&self.inputs.machine_url, window, cx).flex_1().min_w_0())
                    .child(rows::button("add-machine", if self.mach.adding { "Adding\u{2026}" } else { "Add" }, can, cx.listener(|this, _, _, cx| this.add_machine(cx))))
                    .child(rows::cancel("add-machine-cancel", cx.listener(|this, _, _, cx| {
                        this.mach.adding_open = false;
                        cx.notify();
                    }))),
            );
        }
        let errors: Vec<String> = self.mach.update_error.iter().map(|(id, e)| {
            let name = self.machines.iter().find(|m| &m.info.id == id).map(|m| m.info.label.clone()).unwrap_or_default();
            format!("{name}: update failed, {e}")
        }).collect();
        let note = if let Some(e) = errors.first() {
            rows::bad_note(e.clone())
        } else if self.mach.adding_open {
            rows::note("For a machine discovery cannot see. The label is optional.", None)
        } else {
            let by_address = rows::link("add-by-address", "Add by address", cx.listener(|this, _, window, cx| this.start_add_by_address(window, cx)));
            rows::note("Tailnet machines appear on their own.", Some(by_address.text_size(px(look::LABEL)).into_any_element()))
        };
        // The section's own actions sit in its header: looking again, and
        // adding one. The note under the group keeps one.
        let find = if self.mach.discovering {
            rows::idle_link("find-machines", "Scanning\u{2026}")
        } else {
            rows::link("find-machines", "Find", cx.listener(|this, _, _, cx| this.discover(cx)))
        };
        let add = rows::add_action("add-a-machine", "Add", cx.listener(|this, _, window, cx| {
            this.close_flows(cx);
            this.open_add_machine(window, cx)
        }));
        let actions = div().flex().items_center().gap(px(16.)).child(find.text_size(px(look::LABEL))).child(add);
        rows::section("Machines", Some(actions.into_any_element()), div().flex().flex_col().child(group).child(note)).into_any_element()
    }

    /// About: the kunai this app was started against, and checking for a
    /// newer one.
    pub(super) fn render_about(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let me = self.machines.iter().position(|m| m.info.is_self);
        let stats = me.and_then(|i| self.machines[i].stats.clone());
        let version = stats.as_ref().map(|s| if s.channel.is_empty() { s.kunai_version.clone() } else { format!("{} {}", s.channel, s.kunai_version) }).unwrap_or_else(|| "\u{2014}".into());
        let id = me.map(|i| self.machines[i].info.id.clone()).unwrap_or_default();
        let link = match me.and_then(|i| self.update_link(i, &id, cx)) {
            Some(update) => update,
            None if stats.is_some() => rows::link("check-version", "Check", cx.listener(|this, _, _, cx| this.check_version(cx))).into_any_element(),
            None => rows::idle_link("check-version", "Check").into_any_element(),
        };
        let group = rows::group().child(rows::row(true).child(rows::label("Version")).child(rows::col().child(rows::mono(version)).child(link)));
        let mut body = div().flex().flex_col().child(group);
        if let Some(e) = &self.mach.version_error {
            body = body.child(rows::bad_note(e.clone()));
        }
        rows::section("About", None, body).into_any_element()
    }
}

/// The machine list, with this machine always in it and each one's stats.
/// The self entry is reached at the address this app is talking to, which is
/// the one proven reachable (the registry's URL for it is its tailnet name).
pub(super) fn fetch_fleet(hub: &Api, base: &str, known: Vec<(MachineInfo, Api)>) -> Vec<Machine> {
    let infos: Vec<MachineInfo> = match hub.fetch::<Vec<MachineInfo>>(&req::machines()) {
        Ok(v) => v,
        // Keep whatever we had; a blipped answer must not empty the list.
        Err(_) if !known.is_empty() => known.iter().map(|(i, _)| i.clone()).collect(),
        Err(_) => Vec::new(),
    };
    let mut infos = infos;
    if !infos.iter().any(|m| m.is_self) {
        infos.insert(0, MachineInfo { id: "self".into(), label: String::new(), url: String::new(), is_self: true });
    }
    let handles: Vec<_> = infos
        .into_iter()
        .map(|info| {
            let api = if info.is_self || info.url.is_empty() { Api::new(base) } else { Api::new(&info.url) };
            std::thread::spawn(move || {
                let stats = api.fetch::<MachineStats>(&req::stats());
                (info, api, stats)
            })
        })
        .collect();
    handles
        .into_iter()
        .filter_map(|h| h.join().ok())
        .map(|(mut info, api, stats)| {
            let online = stats.is_ok();
            let stats = stats.ok();
            if info.label.is_empty() {
                info.label = stats.as_ref().map(|s| s.hostname.clone()).unwrap_or_default();
            }
            // A host name, not a domain: "MacBook-Pro.local" is "MacBook-Pro",
            // the way the sidebar names it. An address stays whole.
            if info.label.parse::<std::net::IpAddr>().is_err() {
                info.label = info.label.split('.').next().unwrap_or("").trim().to_string();
            }
            if info.label.is_empty() {
                info.label = "This machine".into();
            }
            Machine { info, api, online, stats }
        })
        .collect()
}
