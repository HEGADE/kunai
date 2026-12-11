// The App tab's Server group: which kunai this app reads its machines from.
//
// It used to be a launch flag only (--server, or KUNAI_SERVER), which is fine
// on a Mac whose app carries its own server and useless on a computer that
// runs no kunai at all, Windows above all: there the app is a client of a
// server somewhere else, and somebody who opened it from the Start menu has
// no flag to pass. So the address can be typed here. It is checked before it
// is kept (a kunai has to answer at it), saved in the app's own settings, and
// the app starts again on it, since every machine, list and socket hangs off
// the server it was started against.

use super::{SettingsView, rows};
use crate::api::Client;
use gpui::{AnyElement, Context, Window, div, prelude::*, px};

#[derive(Default)]
pub struct State {
    pub(super) open: bool,
    checking: bool,
    error: Option<String>,
}

/// What was typed, as an address: a bare name gets https (what a tailnet
/// install serves) and kunai's port, except on this computer, where kunai
/// serves plain http.
pub fn normalise(typed: &str) -> Option<String> {
    let t = typed.trim().trim_end_matches('/');
    if t.is_empty() || t.contains(char::is_whitespace) {
        return None;
    }
    if t.contains("://") {
        return Some(t.to_string());
    }
    let host = t.split(':').next().unwrap_or(t);
    let local = matches!(host, "localhost" | "127.0.0.1" | "[::1]") || host.ends_with(".localhost");
    let with_port = if t.contains(':') { t.to_string() } else { format!("{t}:8443") };
    Some(format!("{}://{with_port}", if local { "http" } else { "https" }))
}

impl SettingsView {
    pub(super) fn start_server_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_flows(cx);
        self.server.open = true;
        self.server.error = None;
        Self::set_text(&self.inputs.server_url, "", cx);
        Self::focus(&self.inputs.server_url, window, cx);
        cx.notify();
    }

    /// Checks that a kunai answers at the typed address, then keeps it and
    /// starts the app again on it.
    pub(super) fn connect_server(&mut self, cx: &mut Context<Self>) {
        if self.server.checking {
            return;
        }
        let Some(url) = normalise(&self.text(&self.inputs.server_url, cx)) else {
            self.server.error = Some("Type an address, like https://box.tailnet.ts.net:8443".into());
            return;
        };
        self.server.checking = true;
        self.server.error = None;
        let probe = url.clone();
        self.spawn(
            cx,
            move || Client::new(&probe).stats().map(|_| ()),
            move |this, res, cx| {
                this.server.checking = false;
                if let Err(e) = res {
                    eprintln!("kunai: server check {url}: {e:#}");
                    this.server.error = Some(format!("No kunai answered at {url}. Check the address, and that kunai runs there."));
                    return;
                }
                let mut config = crate::config::load();
                config.server = url;
                if let Err(e) = crate::config::save(&config) {
                    this.server.error = Some(format!("Could not save it: {e}"));
                    return;
                }
                cx.restart();
            },
        );
    }

    pub(super) fn render_server(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let current = crate::app::server().unwrap_or(self.client.base()).to_string();
        let mut group = rows::group().child(rows::irow(true, "line-link").child(rows::label("Connects to")).child(rows::col().child(rows::mono(current))));
        if self.server.open {
            let can = !self.server.checking && !self.text(&self.inputs.server_url, cx).trim().is_empty();
            group = group.child(
                rows::flow_row()
                    .child(self.field(&self.inputs.server_url, window, cx).flex_1().min_w_0())
                    .child(rows::button(
                        "server-connect",
                        if self.server.checking { "Checking\u{2026}" } else { "Connect" },
                        can,
                        cx.listener(|this, _, _, cx| this.connect_server(cx)),
                    ))
                    .child(rows::cancel("server-cancel", cx.listener(|this, _, _, cx| {
                        this.server.open = false;
                        this.server.error = None;
                        cx.notify();
                    }))),
            );
        }
        let note = match &self.server.error {
            Some(e) => rows::bad_note(e.clone()),
            None if self.server.open => rows::note("kunai checks the address answers, then opens again on it.", None),
            None => rows::note("The kunai this app reads its machines from. It can run on another computer.", None),
        };
        let change = rows::link("server-change", "Change", cx.listener(|this, _, window, cx| this.start_server_change(window, cx)));
        let actions = div().flex().items_center().child(change.text_size(px(super::look::LABEL)));
        rows::section("Server", Some(actions.into_any_element()), div().flex().flex_col().child(group).child(note)).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::normalise;

    #[test]
    fn a_typed_address_becomes_a_server_url() {
        assert_eq!(normalise("box.tail1234.ts.net").as_deref(), Some("https://box.tail1234.ts.net:8443"));
        assert_eq!(normalise(" box.tail1234.ts.net:8444/ ").as_deref(), Some("https://box.tail1234.ts.net:8444"));
        assert_eq!(normalise("localhost").as_deref(), Some("http://localhost:8443"));
        assert_eq!(normalise("http://10.0.0.5:8443").as_deref(), Some("http://10.0.0.5:8443"));
        assert_eq!(normalise("   "), None);
        assert_eq!(normalise("two words"), None);
    }
}
