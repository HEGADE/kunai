// Unattended: what this machine may do while nobody is watching it. Staying
// awake while locked, working with the lid shut, and the thermal guard that
// stops every session when the machine runs too hot or has been held awake
// too long (internal/server/guardian.go).
//
// The guard's limits belong to its switch, so they are rows under it that
// exist only while it is on. Each limit is a drop-down of sensible values
// (plus whatever the machine has now, if it is something else), so nothing
// is ever sent half typed.

use super::rows::{self, Item};
use super::{SettingsView, fail};
use crate::api::settings::{ThermalConfig, req};
use gpui::{AnyElement, Context, div, prelude::*};

#[derive(Default)]
pub struct State {
    awake_busy: bool,
    lid_busy: bool,
    thermal_busy: bool,
}

/// "90" not "90.0" for a whole number.
fn show(n: f64) -> String {
    if n.fract() == 0. { format!("{}", n as i64) } else { format!("{n}") }
}

/// The values a limit offers: the usual ones, and the current one when it is
/// not among them, in order.
pub fn choices(usual: &[f64], current: f64) -> Vec<f64> {
    let mut out = usual.to_vec();
    if !out.iter().any(|v| (*v - current).abs() < 1e-9) {
        out.push(current);
        out.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    }
    out
}

pub fn degrees(n: f64) -> String {
    format!("{} \u{b0}C", show(n))
}

pub fn hours(n: f64) -> String {
    if n <= 0. {
        "Never".into()
    } else if n == 1. {
        "1 hour".into()
    } else {
        format!("{} hours", show(n))
    }
}

const SOFT: [f64; 7] = [70., 75., 80., 85., 90., 95., 100.];
const HARD: [f64; 5] = [90., 95., 100., 105., 110.];
const AWAKE: [f64; 9] = [0., 1., 2., 4., 6., 8., 12., 24., 48.];

impl SettingsView {
    fn save_thermal(&mut self, cfg: ThermalConfig, cx: &mut Context<Self>) {
        if self.unatt.thermal_busy {
            return;
        }
        self.unatt.thermal_busy = true;
        self.call(req::set_thermal(&cfg), cx, |this, res: anyhow::Result<serde_json::Value>, cx| {
            this.unatt.thermal_busy = false;
            if let Err(e) = res {
                fail(cx, "Could not change the thermal guard", e);
            }
            this.reload_stats(cx);
        });
    }

    /// Changes one part of the thermal policy and saves it.
    fn change_thermal(&mut self, f: impl FnOnce(&mut ThermalConfig), cx: &mut Context<Self>) {
        let Some(mut cfg) = self.thermal() else { return };
        f(&mut cfg);
        self.save_thermal(cfg, cx);
    }

    fn toggle_awake(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.unatt.awake_busy {
            return;
        }
        self.unatt.awake_busy = true;
        self.call(req::set_keep_awake(on), cx, |this, res: anyhow::Result<serde_json::Value>, cx| {
            this.unatt.awake_busy = false;
            if let Err(e) = res {
                fail(cx, "Could not change staying awake", e);
            }
            this.reload_stats(cx);
        });
    }

    fn toggle_lid(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.unatt.lid_busy {
            return;
        }
        self.unatt.lid_busy = true;
        self.call(req::set_lid(on), cx, |this, res: anyhow::Result<serde_json::Value>, cx| {
            this.unatt.lid_busy = false;
            if let Err(e) = res {
                fail(cx, "Could not change the lid setting", e);
            }
            this.reload_stats(cx);
        });
    }

    /// A limit's drop-down: `values` shown with `fmt`, picking one saves it.
    fn limit(&self, key: &str, values: Vec<f64>, current: f64, fmt: fn(f64) -> String, cx: &mut Context<Self>, set: fn(&mut ThermalConfig, f64)) -> AnyElement {
        let entries = values.iter().map(|v| Item::new(show(*v), fmt(*v))).collect();
        let busy = self.unatt.thermal_busy;
        self.dropdown(key, fmt(current), entries, &show(current), !busy, cx, move |this, v, cx| {
            if let Ok(n) = v.parse::<f64>() {
                this.change_thermal(|c| set(c, n), cx);
            }
        })
    }

    pub(super) fn render_unattended(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(s) = self.sel_stats().cloned() else {
            return rows::section("When nobody is watching", None, rows::note("This machine has not reported its state yet.", None)).into_any_element();
        };
        let busy = self.unatt.thermal_busy;
        let mut group = rows::group();
        let mut first = true;
        let mut needs_admin = false;
        if s.keep_awake_supported {
            let on = s.keep_awake;
            group = group.child(
                rows::irow(first, "line-sun")
                    .child(rows::label("Stay awake while locked"))
                    .child(rows::switch_col(rows::switch("keep-awake", on, !self.unatt.awake_busy, cx.listener(move |this, _, _, cx| this.toggle_awake(!on, cx))))),
            );
            first = false;
        }
        if s.keep_lid_supported {
            let on = s.keep_lid;
            needs_admin |= !s.thermal_privileged;
            group = group.child(
                rows::irow(first, "line-laptop")
                    .child(rows::label("Keep working with the lid closed"))
                    .child(rows::switch_col(rows::switch("keep-lid", on, !self.unatt.lid_busy, cx.listener(move |this, _, _, cx| this.toggle_lid(!on, cx))))),
            );
            first = false;
        }
        let cfg = ThermalConfig::of(&s);
        let guard = cfg.enabled;
        group = group.child(
            rows::irow(first, "line-thermo")
                .child(rows::label("Stop everything if it overheats"))
                .child(rows::switch_col(rows::switch("thermal-guard", guard, !busy, cx.listener(move |this, _, _, cx| this.change_thermal(|c| c.enabled = !guard, cx))))),
        );
        let has_temp = s.cpu_temp_c > 0.;
        if guard {
            if has_temp {
                let pick = self.limit("thermal-soft", choices(&SOFT, cfg.soft_c), cfg.soft_c, degrees, cx, |c, n| c.soft_c = n);
                group = group.child(rows::irow(false, "line-thermo").child(rows::label("Stop at temperature")).child(rows::col().child(pick)));
            }
            let pick = self.limit("thermal-hours", choices(&AWAKE, cfg.max_hours), cfg.max_hours, hours, cx, |c, n| c.max_hours = n);
            group = group.child(rows::irow(false, "line-timer").child(rows::label("Stop after awake for")).child(rows::col().child(pick)));
            if has_temp || !s.thermal_pressure.is_empty() {
                let poweroff = cfg.action == "poweroff";
                needs_admin |= !s.thermal_privileged;
                group = group.child(
                    rows::irow(false, "line-power").child(rows::label("Power off if it keeps climbing")).child(rows::switch_col(rows::switch(
                        "poweroff",
                        poweroff,
                        !busy,
                        cx.listener(move |this, _, _, cx| {
                            this.change_thermal(
                                |c| {
                                    c.action = if poweroff { "sleep".into() } else { "poweroff".into() };
                                    c.hard_c = if poweroff { 0. } else if c.hard_c > 0. { c.hard_c } else { 100. };
                                },
                                cx,
                            )
                        }),
                    ))),
                );
                if poweroff && has_temp {
                    let hard = if cfg.hard_c > 0. { cfg.hard_c } else { 100. };
                    let pick = self.limit("thermal-hard", choices(&HARD, hard), hard, degrees, cx, |c, n| c.hard_c = n);
                    group = group.child(rows::irow(false, "line-thermo").child(rows::label("Power off at")).child(rows::col().child(pick)));
                }
            }
        }
        let now = if has_temp {
            format!("Running at {} \u{b0}C now.", s.cpu_temp_c.round() as i64)
        } else if !s.thermal_pressure.is_empty() {
            format!("Thermal pressure is {} now.", s.thermal_pressure)
        } else {
            "It reports no temperature, so the time limit is the guard.".into()
        };
        let note = if needs_admin {
            rows::warn_note("The lid and power-off need the admin setup from install.")
        } else if guard {
            rows::note(format!("{now} Stops every session and lets it sleep, whichever comes first."), None)
        } else {
            rows::note(now, None)
        };
        rows::section("When nobody is watching", None, div().flex().flex_col().child(group).child(note)).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_offer_the_usual_values_and_the_current_one() {
        assert_eq!(choices(&[80., 90.], 90.), vec![80., 90.]);
        assert_eq!(choices(&[80., 90.], 87.5), vec![80., 87.5, 90.]);
        assert_eq!(degrees(90.), "90 \u{b0}C");
        assert_eq!(hours(0.), "Never");
        assert_eq!(hours(1.), "1 hour");
        assert_eq!(hours(1.5), "1.5 hours");
    }
}
