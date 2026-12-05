// Unattended: what this machine may do while nobody is watching it. Staying
// awake while locked, working with the lid shut, and the thermal guard that
// stops every session when the machine runs too hot or has been held awake too
// long (internal/server/guardian.go).
//
// The limits belong to the guard's switch, so they sit under it, hung off one
// hairline, and exist only while it is on. A limit is saved with Enter or the
// Save beside it; nothing is sent while a number is half typed.

use super::{SettingsView, fail};
use super::widgets::{self, Weight, button, checkbox, row};
use crate::api::settings::{MachineStats, ThermalConfig, req};
use crate::theme;
use gpui::{AnyElement, Context, Entity, FontWeight, IntoElement, div, prelude::*, px};

#[derive(Default)]
pub struct State {
    awake_busy: bool,
    lid_busy: bool,
    thermal_busy: bool,
}

/// The number in a field, if it is one.
fn num(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok()
}

/// "90" not "90.0" for a whole number.
fn show(n: f64) -> String {
    if n.fract() == 0. { format!("{}", n as i64) } else { format!("{n}") }
}

impl SettingsView {
    /// Puts the machine's current limits into the fields.
    pub(super) fn sync_limits(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.sel_stats().cloned() else { return };
        let cfg = ThermalConfig::of(&s);
        Self::set_text(&self.inputs.soft_c, &show(cfg.soft_c), cx);
        Self::set_text(&self.inputs.max_hours, &show(cfg.max_hours), cx);
        Self::set_text(&self.inputs.hard_c, &show(if cfg.hard_c > 0. { cfg.hard_c } else { 100. }), cx);
    }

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

    /// The limits as typed, on top of the machine's current policy.
    fn typed_limits(&self, s: &MachineStats, cx: &Context<Self>) -> ThermalConfig {
        let mut cfg = ThermalConfig::of(s);
        if s.cpu_temp_c > 0.
            && let Some(v) = num(self.inputs.soft_c.read(cx).text())
        {
            cfg.soft_c = v;
        }
        if let Some(v) = num(self.inputs.max_hours.read(cx).text()) {
            cfg.max_hours = v;
        }
        if cfg.action == "poweroff"
            && s.cpu_temp_c > 0.
            && let Some(v) = num(self.inputs.hard_c.read(cx).text())
        {
            cfg.hard_c = v;
        }
        cfg
    }

    pub(super) fn commit_limits(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.sel_stats().cloned() else { return };
        let cfg = self.typed_limits(&s, cx);
        if cfg != ThermalConfig::of(&s) {
            self.save_thermal(cfg, cx);
        }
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

    fn limit(label: &str, input: &Entity<crate::ui::shell::input::TextInput>, unit: &str) -> impl IntoElement {
        let t = theme::calm();
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(13.))
            .text_color(t.text2)
            .child(label.to_string())
            .child(div().w(px(70.)).child(input.clone()))
            .child(div().text_size(px(12.)).text_color(t.text3).child(unit.to_string()))
    }

    pub(super) fn render_unattended(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(s) = self.sel_stats().cloned() else {
            return widgets::note("This machine has not reported its state yet.").into_any_element();
        };
        let busy = self.unatt.thermal_busy;
        let mut c = widgets::list();
        let mut first = true;
        if s.keep_awake_supported {
            let on = s.keep_awake;
            c = c.child(
                row(first)
                    .child(widgets::label("Stay awake while locked", Some("Needs the lid open and power.".into())))
                    .child(widgets::switch("keep-awake", on, !self.unatt.awake_busy, cx.listener(move |this, _, _, cx| this.toggle_awake(!on, cx)))),
            );
            first = false;
        }
        if s.keep_lid_supported {
            let on = s.keep_lid;
            let sub = if s.thermal_privileged {
                widgets::sub_text("The machine will not sleep when you shut it.")
            } else {
                widgets::warn_text("Needs the admin setup from install.")
            };
            c = c.child(
                row(first)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child("Keep working with the lid closed"))
                            .child(sub),
                    )
                    .child(widgets::switch("keep-lid", on, !self.unatt.lid_busy, cx.listener(move |this, _, _, cx| this.toggle_lid(!on, cx)))),
            );
            first = false;
        }
        let temp = if s.cpu_temp_c > 0. {
            format!("Running at {}\u{b0}C now.", s.cpu_temp_c.round() as i64)
        } else if !s.thermal_pressure.is_empty() {
            format!("Thermal pressure is {} now.", s.thermal_pressure)
        } else {
            "This machine reports no temperature, so the time limit is the guard.".into()
        };
        let guard_on = s.thermal_guard;
        let cfg = ThermalConfig::of(&s);
        let flip = ThermalConfig { enabled: !guard_on, ..cfg.clone() };
        c = c.child(
            row(first)
                .child(widgets::label("Stop everything if it overheats", Some(temp.into())))
                .child(widgets::switch("thermal-guard", guard_on, !busy, cx.listener(move |this, _, _, cx| this.save_thermal(flip.clone(), cx)))),
        );

        if guard_on {
            let typed = self.typed_limits(&s, cx);
            let dirty = typed != cfg;
            let mut limits = div().flex().flex_wrap().items_center().gap_x(px(20.)).gap_y(px(10.));
            if s.cpu_temp_c > 0. {
                limits = limits.child(Self::limit("Stop at", &self.inputs.soft_c, "\u{b0}C"));
            }
            limits = limits.child(Self::limit("Or after", &self.inputs.max_hours, "hours awake (0 = never)"));
            if dirty {
                limits = limits.child(button("save-limits", if busy { "Saving\u{2026}" } else { "Save" }, Weight::Solid, !busy, cx.listener(|this, _, _, cx| this.commit_limits(cx))));
            }
            // The guard's limits belong to its switch, so they hang under it
            // as an aside rather than as rows of their own.
            let mut sub = widgets::flow().mt(px(0.)).mb(px(14.)).gap(px(14.)).child(limits);
            if s.cpu_temp_c > 0. || !s.thermal_pressure.is_empty() {
                let poweroff = cfg.action == "poweroff";
                let next = ThermalConfig {
                    action: if poweroff { "sleep".into() } else { "poweroff".into() },
                    hard_c: if poweroff { 0. } else if cfg.hard_c > 0. { cfg.hard_c } else { 100. },
                    ..cfg.clone()
                };
                let sub_line = if s.thermal_privileged {
                    widgets::sub_text("A last resort, once stopping the work was not enough.")
                } else {
                    widgets::warn_text("Needs the admin setup from install.")
                };
                sub = sub.child(checkbox(
                    "poweroff",
                    poweroff,
                    !busy,
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(div().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).child("Power off if it keeps climbing"))
                        .child(sub_line)
                        .into_any_element(),
                    cx.listener(move |this, _, _, cx| this.save_thermal(next.clone(), cx)),
                ));
                if poweroff && s.cpu_temp_c > 0. {
                    sub = sub.child(Self::limit("Power off at", &self.inputs.hard_c, "\u{b0}C"));
                }
            }
            c = c.child(sub);
        }
        c.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_and_print_plainly() {
        assert_eq!(num(" 85 "), Some(85.));
        assert_eq!(num(""), None);
        assert_eq!(show(90.), "90");
        assert_eq!(show(1.5), "1.5");
    }
}
