// Manage machines: the fleet page. Every machine, what it runs, updating one,
// finding and adding machines, removing one. A machine's name opens its own
// tab, where its settings are.
//
// The update control lives here as well as in any nudge elsewhere on purpose:
// on the web the home banner was once the only way to update, a refactor
// dropped it, and a machine was left unable to offer the update that would
// have fixed it. Settings is where you go to act on a machine.

use super::widgets::{self, Dot, Weight, button, dot, row};
use super::{Machine, SettingsView, fail};
use crate::api::settings::{Api, MachineInfo, MachineStats, latest_version, req, update_available};
use crate::theme;
use futures::StreamExt;
use gpui::{AnyElement, Context, FontWeight, IntoElement, SharedString, div, prelude::*, px};
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct State {
    adding_open: bool,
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


    /// One machine's line under its name: what it runs, or why nothing is
    /// known about it.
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

    pub(super) fn render_machines(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::calm();
        let mut list = widgets::list();
        if self.machines.is_empty() {
            list = list.child(widgets::empty(if self.machines_loaded { "No machines yet." } else { "Reading the fleet\u{2026}" }, None));
        }
        for (i, m) in self.machines.iter().enumerate() {
            let id = m.info.id.clone();
            let pick_id = id.clone();
            // The name opens that machine's own tab: this page is for the
            // fleet, the tab is for changing one machine.
            let left = div()
                .id(SharedString::from(format!("machine-{i}")))
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.))
                .cursor_pointer()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(dot(if m.online { Dot::On } else { Dot::Off }))
                        .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(m.info.label.clone()))
                        .when(m.info.is_self, |d| d.child(div().text_size(px(12.)).text_color(t.text3).child("this machine"))),
                )
                .child(widgets::mono_text(Self::machine_sub(m)).text_color(t.text3))
                .on_click(cx.listener(move |this, _, _, cx| this.pick_machine(pick_id.clone(), cx)));
            let mut r = row(i == 0).child(left);
            if self.outdated(m.stats.as_ref()) || self.mach.updating.contains_key(&id) {
                let busy = self.mach.updating.contains_key(&id);
                let uid = id.clone();
                r = r.child(button(
                    SharedString::from(format!("update-{i}")),
                    self.update_label(&id),
                    Weight::Solid,
                    !busy,
                    cx.listener(move |this, _, _, cx| this.update_machine(uid.clone(), cx)),
                ));
            }
            if !m.info.is_self {
                let rid = id.clone();
                r = r.child(button(
                    SharedString::from(format!("remove-machine-{i}")),
                    "Remove",
                    Weight::Ghost,
                    true,
                    cx.listener(move |this, _, _, cx| this.remove_machine(rid.clone(), cx)),
                ));
            }
            list = list.child(r);
            if let Some(e) = self.mach.update_error.get(&id) {
                list = list.child(div().pb(px(12.)).child(widgets::bad_text(format!("Update failed: {e}"))));
            }
        }

        let mut out = div().flex().flex_col().child(list);
        if let Some(e) = &self.mach.version_error {
            out = out.child(widgets::note(e.clone()));
        }
        out = out.child(
            widgets::actions()
                .mt(px(18.))
                .child(button(
                    "add-a-machine",
                    "Add a machine",
                    Weight::Solid,
                    true,
                    cx.listener(|this, _, window, cx| this.open_add_machine(window, cx)),
                ))
                .child(button(
                    "find-machines",
                    if self.mach.discovering { "Scanning the tailnet\u{2026}" } else { "Find machines" },
                    Weight::Ghost,
                    !self.mach.discovering,
                    cx.listener(|this, _, _, cx| this.discover(cx)),
                ))
                .child(button(
                    "add-by-address",
                    if self.mach.adding_open { "Cancel" } else { "Add by address" },
                    Weight::Ghost,
                    true,
                    cx.listener(|this, _, window, cx| {
                        this.mach.adding_open = !this.mach.adding_open;
                        if this.mach.adding_open {
                            this.inputs.machine_label.update(cx, |i, cx| i.focus(window, cx));
                        }
                        cx.notify();
                    }),
                )),
        );
        if self.mach.adding_open {
            let can = !self.mach.adding && !self.text(&self.inputs.machine_url, cx).trim().is_empty();
            out = out.child(
                widgets::flow()
                    .child(widgets::flow_head("Add by address", None))
                    .child(
                        div()
                            .flex()
                            .gap(px(12.))
                            .child(div().flex_1().child(widgets::field_label("Label")).child(self.inputs.machine_label.clone()))
                            .child(div().flex_1().child(widgets::field_label("Address")).child(self.inputs.machine_url.clone())),
                    )
                    .child(widgets::actions().child(button(
                        "add-machine",
                        if self.mach.adding { "Adding\u{2026}" } else { "Add machine" },
                        Weight::Solid,
                        can,
                        cx.listener(|this, _, _, cx| this.add_machine(cx)),
                    ))),
            );
        }
        out.child(widgets::note(
            "Add a machine installs kunai on another computer over SSH. Machines on your tailnet that already run it are found on their own; adding by address is for one that discovery cannot see. Each machine's settings are under its own tab above.",
        ))
        .into_any_element()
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
