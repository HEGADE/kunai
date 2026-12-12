// X-ray: whether this machine sends its X-ray events anywhere, and exactly
// what one of them holds.
//
// Off is the default and means nothing leaves the machine. Local keeps the
// events on this machine; the third choice also posts them to the person's
// own PostHog project. The server is what sends, so the project key is
// stored there and only ever PUT from here: the answer carries a hint of it,
// never the key. The most important part of the panel is the last one: the
// server's own sample event, printed field by field, so the choice is made
// against the real thing rather than a description of it.

use super::look::{INSET, look};
use super::rows::{self, Dot};
use super::{SettingsView, fail};
use crate::api::xray::{XrayExport, export_req};
use crate::ui::usage::xray::fold::count;
use gpui::{AnyElement, Context, IntoElement, Window, div, prelude::*, px};
use serde_json::Value;

#[derive(Default)]
pub struct State {
    cfg: Option<XrayExport>,
    error: Option<String>,
    busy: bool,
}

const MODES: [(&str, &str); 3] = [("off", "Off"), ("local", "Local only"), ("posthog", "Local + PostHog")];
const DEFAULT_HOST: &str = "https://us.i.posthog.com";

/// An older server answers this route with the app's own page (or a 404),
/// which is a sentence a person can act on rather than a decode error.
fn explain(e: &anyhow::Error) -> String {
    let s = format!("{e:#}");
    if crate::api::rest::is_older(e) || s.contains("decode") || s.contains("expected value") || s.contains("HTTP 404") || s.contains("unexpected answer") {
        "This machine's kunai has no X-ray export yet. Update it, then open this tab again.".into()
    } else {
        s
    }
}

/// The sample event as (key, value) rows: nested objects are walked with
/// dotted keys so every field that would leave the machine has a row of its
/// own; a list is shown as written.
pub(super) fn flatten(v: &Value) -> Vec<(String, String)> {
    fn walk(prefix: &str, v: &Value, out: &mut Vec<(String, String)>) {
        match v {
            Value::Object(m) if !m.is_empty() => {
                for (k, x) in m {
                    let key = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                    walk(&key, x, out);
                }
            }
            Value::String(s) => out.push((prefix.to_string(), s.clone())),
            other => out.push((prefix.to_string(), other.to_string())),
        }
    }
    let mut out = Vec::new();
    walk("", v, &mut out);
    out
}

fn when(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(ms)
        .map(|ts| ts.to_zoned(jiff::tz::TimeZone::system()).strftime("%b %-d %H:%M").to_string())
        .unwrap_or_default()
}

impl SettingsView {
    pub(super) fn load_xray_export(&mut self, cx: &mut Context<Self>) {
        self.call(export_req::get(), cx, |this, res: anyhow::Result<XrayExport>, cx| match res {
            Ok(c) => {
                if this.xray.cfg.is_none() {
                    let host = if c.host.is_empty() { DEFAULT_HOST } else { c.host.as_str() };
                    Self::set_text(&this.inputs.xray_host, host, cx);
                }
                this.xray.cfg = Some(c);
                this.xray.error = None;
            }
            Err(e) => this.xray.error = Some(explain(&e)),
        });
    }

    /// While history is being sent the counts move, so the tab follows them;
    /// otherwise nothing here changes on its own.
    pub(super) fn poll_xray_export(&mut self, cx: &mut Context<Self>) {
        if self.xray.cfg.as_ref().is_some_and(|c| c.backfill_running || c.pending > 0) {
            self.load_xray_export(cx);
        }
    }

    /// Saves the whole setting. `mode` and the two switches come from the
    /// control just pressed; the host and a newly typed key from the fields.
    fn save_xray_export(&mut self, mode: Option<String>, names: Option<bool>, hash: Option<bool>, cx: &mut Context<Self>) {
        let Some(cur) = self.xray.cfg.clone() else { return };
        if self.xray.busy {
            return;
        }
        let mode = mode.unwrap_or(cur.mode.clone());
        let names = names.unwrap_or(cur.project_names);
        let hash = hash.unwrap_or(cur.hash_targets);
        let host = self.text(&self.inputs.xray_host, cx).trim().to_string();
        let key = self.text(&self.inputs.xray_key, cx).trim().to_string();
        // Optimistic for the controls, so a switch moves under the finger;
        // the answer replaces it, and a refusal puts the old state back.
        if let Some(c) = self.xray.cfg.as_mut() {
            c.mode = mode.clone();
            c.project_names = names;
            c.hash_targets = hash;
        }
        self.xray.busy = true;
        self.call(export_req::put(&mode, &host, &key, names, hash), cx, move |this, res: anyhow::Result<XrayExport>, cx| {
            this.xray.busy = false;
            match res {
                Ok(c) => {
                    if !key.is_empty() {
                        // No reason to keep a key in a text box once the
                        // server has it.
                        Self::set_text(&this.inputs.xray_key, "", cx);
                        crate::ui::shell::toast::success(cx, "Project key saved", None);
                    }
                    this.xray.cfg = Some(c);
                }
                Err(e) => {
                    this.xray.cfg = Some(cur);
                    fail(cx, "Could not change X-ray export", anyhow::anyhow!(explain(&e)));
                }
            }
        });
    }

    fn send_history(&mut self, cx: &mut Context<Self>) {
        if self.xray.busy {
            return;
        }
        self.xray.busy = true;
        self.call(export_req::backfill(), cx, |this, res: anyhow::Result<XrayExport>, cx| {
            this.xray.busy = false;
            match res {
                Ok(c) => this.xray.cfg = Some(c),
                Err(e) => fail(cx, "Could not send past history", anyhow::anyhow!(explain(&e))),
            }
        });
    }

    pub(super) fn render_xray_export(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(c) = self.xray.cfg.clone() else {
            let body = match &self.xray.error {
                Some(e) => div()
                    .flex()
                    .flex_col()
                    .child(rows::group().child(rows::row(true).child(rows::status(Dot::Bad, "Not available"))))
                    .child(rows::bad_note(e.clone())),
                None => div().child(rows::group().child(rows::row(true).child(rows::quiet("Reading\u{2026}")))),
            };
            return vec![rows::section("Export", None, body).into_any_element()];
        };
        let busy = self.xray.busy;
        let mut out = Vec::new();

        // Where events go.
        let pick = self.pick(cx, |this, v, cx| this.save_xray_export(Some(v), None, None, cx));
        let posthog = c.mode == "posthog";
        let mut group = rows::group().child(
            div().px(px(INSET)).py(px(9.)).child(rows::segmented("xray-mode", &MODES, &c.mode, pick)),
        );
        if posthog {
            let key_label = if c.key_set { "Replace key" } else { "Project API key" };
            group = group
                .child(rows::row(false).child(rows::label(key_label)).child(rows::col().child(self.col_field(&self.inputs.xray_key, window, cx))))
                .child(rows::row(false).child(rows::label("Host")).child(rows::col().child(self.col_field(&self.inputs.xray_host, window, cx))));
        }
        let names = c.project_names;
        let hash = c.hash_targets;
        group = group
            .child(rows::row(false).child(rows::label("Send project names in plain text")).child(rows::switch_col(rows::switch(
                "xray-names",
                names,
                !busy,
                cx.listener(move |this, _, _, cx| this.save_xray_export(None, Some(!names), None, cx)),
            ))))
            .child(rows::row(false).child(rows::label("Hash file targets")).child(rows::switch_col(rows::switch(
                "xray-hash",
                hash,
                !busy,
                cx.listener(move |this, _, _, cx| this.save_xray_export(None, None, Some(!hash), cx)),
            ))));
        let note = match c.mode.as_str() {
            "off" => rows::note("Nothing is recorded or sent. X-ray still works on this machine.", None),
            "local" => rows::note("Events stay on this machine.", None),
            _ => {
                let typed = !self.text(&self.inputs.xray_key, cx).trim().is_empty();
                let host_now = self.text(&self.inputs.xray_host, cx).trim().to_string();
                let dirty = typed || (host_now != c.host && !host_now.is_empty());
                let save = if busy {
                    rows::idle_link("xray-save", "Saving\u{2026}").into_any_element()
                } else if dirty {
                    rows::link("xray-save", "Save", cx.listener(|this, _, _, cx| this.save_xray_export(None, None, None, cx))).into_any_element()
                } else {
                    rows::idle_link("xray-save", "Save").into_any_element()
                };
                let text = if c.key_set {
                    format!("Key saved on this machine ({}). Leave the field empty to keep it.", c.key_hint)
                } else {
                    "Events go to your own PostHog project. The key is kept on this machine, which is what sends.".to_string()
                };
                rows::note(text, Some(save.into_any_element()))
            }
        };
        out.push(rows::section("Export", None, div().flex().flex_col().child(group).child(note)).into_any_element());

        // What has gone, what is waiting, what went wrong.
        let status = if !c.last_error.is_empty() {
            rows::status(Dot::Bad, "Failing")
        } else if c.mode == "off" {
            rows::status(Dot::Off, "Off")
        } else {
            rows::status(Dot::On, "Working")
        };
        let history = if c.backfill_running {
            rows::busy("xray-backfill-busy", "Sending\u{2026}").into_any_element()
        } else {
            rows::link("xray-backfill", "Send past history", cx.listener(|this, _, _, cx| this.send_history(cx)))
                .when(c.mode == "off" || busy, |d| d.opacity(0.5))
                .into_any_element()
        };
        let mut sgroup = rows::group()
            .child(rows::row(true).child(rows::label("Status")).child(rows::col().child(status)))
            .child(rows::row(false).child(rows::label("Sent")).child(rows::col().child(rows::mono(count(c.sent)))))
            .child(rows::row(false).child(rows::label("Waiting")).child(rows::col().child(rows::mono(count(c.pending)))));
        if c.last_sent_at > 0 {
            sgroup = sgroup.child(rows::row(false).child(rows::label("Last sent")).child(rows::col().child(rows::value(when(c.last_sent_at)))));
        }
        sgroup = sgroup.child(rows::row(false).child(rows::label("Earlier sessions")).child(rows::col().child(history)));
        let snote = if c.last_error.is_empty() {
            rows::note("Past history is sent once, in the background; later work is sent as it happens.", None)
        } else {
            rows::bad_note(c.last_error.clone())
        };
        out.push(rows::section("Status", None, div().flex().flex_col().child(sgroup).child(snote)).into_any_element());

        // Exactly what is sent: the server's own event, field by field.
        let body = match c.sample.as_ref() {
            Some(v) => {
                let l = look();
                let mut g = rows::group();
                // A nested object is a heading with its fields indented under
                // it, so no key has to be cut short to fit the column: a key
                // shown as "properties.co...tokens" is not exactly what is sent.
                let mut parent = String::new();
                for (i, (k, val)) in flatten(v).into_iter().enumerate() {
                    let (dir, leaf) = match k.rsplit_once('.') {
                        Some((d, f)) => (d.to_string(), f.to_string()),
                        None => (String::new(), k.clone()),
                    };
                    if dir != parent && !dir.is_empty() {
                        g = g.child(
                            div()
                                .px(px(INSET))
                                .pt(px(8.))
                                .pb(px(2.))
                                .when(i > 0, |d| d.border_t(px(0.5)).border_color(l.hairline))
                                .child(rows::mono(dir.clone()).text_color(l.text3)),
                        );
                    }
                    let nested = !dir.is_empty();
                    let first_under = nested && dir != parent;
                    parent = dir;
                    g = g.child(
                        div()
                            .pl(px(if nested { INSET + 12. } else { INSET }))
                            .pr(px(INSET))
                            .py(px(if nested { 4. } else { 7. }))
                            .flex()
                            .gap(px(12.))
                            .when(i > 0 && !nested, |d| d.border_t(px(0.5)).border_color(l.hairline))
                            .when(first_under, |d| d.pt(px(2.)))
                            .child(rows::mono(leaf).w(px(200.)).flex_none().text_color(l.text2))
                            .child(rows::mono(val).flex_1().min_w_0()),
                    );
                }
                div().flex().flex_col().child(g.pb(px(4.))).child(rows::note("One real event from this machine, exactly as it would be sent.", None))
            }
            None => div().flex().flex_col().child(rows::group().child(rows::row(true).child(rows::quiet("No event recorded yet")))).child(rows::note(
                "Once a session runs, one of its events is shown here exactly as it would be sent.",
                None,
            )),
        };
        out.push(rows::section("Exactly what is sent", None, body).into_any_element());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flattens_the_sample_so_every_field_has_a_row() {
        let v: Value = serde_json::from_str(r#"{"event":"xray_call","properties":{"tool":"Read","tokens":120,"tags":["a"]}}"#).unwrap();
        let rows = flatten(&v);
        assert!(rows.contains(&("event".into(), "xray_call".into())));
        assert!(rows.contains(&("properties.tool".into(), "Read".into())));
        assert!(rows.contains(&("properties.tokens".into(), "120".into())));
        assert!(rows.contains(&("properties.tags".into(), r#"["a"]"#.into())));
    }

    #[test]
    fn an_older_server_is_explained() {
        let e = anyhow::anyhow!("decode http://x/api/xray/export: expected value at line 1 column 1");
        assert!(explain(&e).contains("no X-ray export yet"));
        assert_eq!(explain(&anyhow::anyhow!("key refused")), "key refused");
    }
}
