// The right half before anything is installed: where the machine is, the
// sign-in options folded under it, the note when no key of yours worked,
// and a first connection's host key.

use super::parts::{self, EDGE, FAINT, INK, SOFT, WELL};
use super::{AddMachine, AuthKind, Stage};
use crate::theme;
use crate::ui::settings::widgets::ico;
use gpui::{ClickEvent, Context, Div, Entity, Focusable, FontWeight, SharedString, Window, div, prelude::*, px, rgb};
use crate::ui::shell::input::TextInput;

impl AddMachine {
    /// A field in the design's frame: 48px, white, a hairline at rest and a
    /// clay ring while it has the cursor.
    fn field(&self, input: &Entity<TextInput>, window: &Window, cx: &Context<Self>) -> Div {
        let focused = input.focus_handle(cx).is_focused(window);
        div()
            .h(px(48.))
            .px(px(16.))
            .rounded(px(12.))
            .bg(rgb(0xffffff))
            .flex()
            .items_center()
            .text_size(px(15.))
            .text_color(rgb(INK))
            .shadow(if focused { parts::focus_ring() } else { parts::hairline(EDGE) })
            .child(input.clone())
    }

    /// An input in a group row: no frame of its own, the row is the frame.
    fn bare(&self, input: &Entity<TextInput>) -> Div {
        div().flex_1().min_w_0().text_size(px(14.)).text_color(rgb(INK)).child(input.clone())
    }

    fn segmented(&self, cx: &mut Context<Self>) -> Div {
        let mut bar = div().flex().p(px(3.)).rounded(px(9.)).bg(rgb(WELL));
        for (kind, text) in [(AuthKind::Mine, "My keys"), (AuthKind::File, "Key file"), (AuthKind::Password, "Password")] {
            let on = self.auth == kind;
            bar = bar.child(
                div()
                    .id(SharedString::from(format!("am-auth-{text}")))
                    .px(px(12.))
                    .py(px(5.))
                    .rounded(px(7.))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(if on { INK } else { SOFT }))
                    .when(on, |d| d.bg(rgb(0xffffff)).shadow_sm())
                    .cursor_pointer()
                    .child(text)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.auth = kind;
                        this.error = None;
                        cx.notify();
                    })),
            );
        }
        bar
    }

    /// The chosen key file as a chip with Remove, or where to put one.
    fn key_chip(&self, cx: &mut Context<Self>) -> Div {
        let t = theme::calm();
        let Some(path) = &self.key_file else {
            return div().flex_1().text_size(px(14.)).text_color(rgb(FAINT)).child("Drop a key file here");
        };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
        div().flex_1().min_w_0().flex().child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(30.))
                .px(px(10.))
                .rounded(px(8.))
                .bg(rgb(parts::CHIP))
                .min_w_0()
                .child(div().min_w_0().truncate().font_family(theme::MONO).text_size(px(12.5)).text_color(t.text).child(name))
                .child(
                    div()
                        .id("am-key-remove")
                        .flex_none()
                        .text_size(px(12.))
                        .text_color(rgb(FAINT))
                        .cursor_pointer()
                        .hover(|s| s.text_color(rgb(INK)))
                        .child("Remove")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.remove_key(cx))),
                ),
        )
    }

    fn options(&self, cx: &mut Context<Self>) -> Div {
        let mut g = parts::group()
            .child(parts::group_row("Port", true).child(self.bare(&self.port)))
            .child(parts::group_row("Sign in with", false).child(self.segmented(cx)));
        match self.auth {
            AuthKind::Mine => {}
            AuthKind::File => {
                g = g.child(
                    parts::group_row("Key file", false)
                        .child(self.key_chip(cx))
                        .child(parts::link("am-choose", "Choose", 13., cx.listener(|this, _: &ClickEvent, _, cx| this.pick_key(cx)))),
                );
                if self.key_needs_passphrase() {
                    g = g.child(parts::group_row("Passphrase", false).child(self.bare(&self.passphrase)));
                }
            }
            AuthKind::Password => g = g.child(parts::group_row("Password", false).child(self.bare(&self.password))),
        }
        g
    }

    /// The dashed place to drop a key, or the chosen one.
    fn drop_zone(&self, cx: &mut Context<Self>) -> Div {
        if self.key_file.is_some() {
            return self.key_chip(cx);
        }
        div().flex_1().child(
            div()
                .id("am-drop")
                .h(px(34.))
                .rounded(px(9.))
                .border(px(1.5))
                .border_dashed()
                .border_color(rgb(0xddd4c6))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .text_size(px(12.5))
                .text_color(rgb(parts::QUIET))
                .cursor_pointer()
                .child(ico("export", 14., rgb(parts::QUIET)))
                .child("Drop a .pem here, or")
                .child(div().font_weight(FontWeight::MEDIUM).text_color(theme::calm().accent).child("choose"))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.pick_key(cx))),
        )
    }

    fn buttons(&self, back: &'static str, go: String, enabled: bool, cx: &mut Context<Self>) -> Div {
        let back_to_where = self.stage == Stage::NoKey || matches!(self.stage, Stage::HostKey { .. } | Stage::HostChanged { .. });
        div()
            .mt_auto()
            .pt(px(26.))
            .flex()
            .items_center()
            .justify_end()
            .gap(px(20.))
            .child(parts::ghost(
                "am-back",
                back,
                cx.listener(move |this, _: &ClickEvent, window, cx| {
                    if back_to_where {
                        this.stage = super::Stage::Where;
                        this.error = None;
                        this.addr.update(cx, |i, cx| i.focus(window, cx));
                        cx.notify();
                    } else {
                        this.dismiss(cx);
                    }
                }),
            ))
            .child(parts::cta("am-go", go, enabled, cx.listener(|this, _: &ClickEvent, _, cx| match this.stage.clone() {
                Stage::HostKey { key, .. } => this.trust(key, cx),
                Stage::HostChanged { .. } => this.forget_key(cx),
                _ => this.connect(cx),
            })))
    }

    pub(super) fn render_where(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let connecting = self.stage == Stage::Connecting;
        let no_key = self.stage == Stage::NoKey || (connecting && self.no_key);
        let host = self.host(cx);
        let mut body = div().flex_1().flex().flex_col().child(parts::heading("Add a machine", "kunai installs itself there over SSH."));
        let tight = self.options_open || no_key;
        body = body.child(
            div()
                .mt(px(if tight { 22. } else { 28. }))
                .child(parts::label("Where is it"))
                .child(self.field(&self.addr, window, cx))
                .when(!tight, |d| d.child(parts::hint("As you would type after ssh.").mt(px(9.)))),
        );
        if no_key {
            let (strong, rest) = match &self.error {
                Some(e) => (e.clone(), None),
                None => (format!("None of your keys opened {host}."), Some(" Use its password, or drop in the key file it expects.".to_string())),
            };
            body = body
                .child(div().mt(px(20.)).child(parts::note_inline(strong, rest)))
                .child(
                    parts::group()
                        .mt(px(12.))
                        .child(parts::group_row("Password", true).child(self.bare(&self.password)))
                        .child(parts::group_row("Or a key", false).child(self.drop_zone(cx)))
                        .when(self.key_needs_passphrase(), |g| g.child(parts::group_row("Passphrase", false).child(self.bare(&self.passphrase)))),
                )
                .child(div().mt(px(10.)).text_size(px(12.)).text_color(rgb(FAINT)).child("Used for this install only, then forgotten."))
                .child(self.buttons("Back", if connecting { "Trying\u{2026}".into() } else { "Try again".into() }, !connecting, cx));
            return body;
        }
        if let Some(e) = &self.error {
            body = body.child(div().mt(px(20.)).child(parts::note(e.clone(), None)));
        }
        let open = self.options_open;
        body = body.child(
            div()
                .id("am-options")
                .mt(px(18.))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(SOFT))
                .cursor_pointer()
                .child(ico(if open { "caret-down" } else { "caret-right" }, 12., rgb(SOFT)))
                .child("Sign-in options")
                .when(!open, |d| d.child(div().ml(px(6.)).font_weight(FontWeight::NORMAL).text_color(rgb(FAINT)).child("port, key file, password")))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.options_open = !this.options_open;
                    cx.notify();
                })),
        );
        if open {
            body = body.child(self.options(cx).mt(px(14.)));
        }
        let go = if connecting { format!("Connecting to {host}\u{2026}") } else { "Connect".into() };
        body.child(self.buttons("Cancel", go, !connecting, cx))
    }

    pub(super) fn render_host_key(&mut self, fingerprint: &str, algorithm: &str, cx: &mut Context<Self>) -> Div {
        let host = self.target.as_ref().map(|t| t.host.clone()).unwrap_or_default();
        let kind = algorithm.trim_start_matches("ssh-").to_uppercase();
        div()
            .flex_1()
            .flex()
            .flex_col()
            .child(parts::heading(format!("First time at {}", super::model::short_host(&host)), "Check its key before anything is sent to it."))
            .child(div().mt(px(24.)).child(parts::label(format!("{kind} key fingerprint"))).child(parts::value_box(fingerprint.to_string())))
            .child(div().mt(px(16.)).child(parts::label("On that machine, this prints it")).child(parts::value_box(format!(
                "ssh-keygen -lf /etc/ssh/ssh_host_{}_key.pub",
                key_file_kind(algorithm)
            ))))
            .child(parts::hint("Once trusted you will not be asked again, and a different key later is refused.").mt(px(12.)))
            .child(self.buttons("Back", "Trust and continue".into(), true, cx))
    }

    pub(super) fn render_host_changed(&mut self, fingerprint: &str, file: &str, cx: &mut Context<Self>) -> Div {
        let host = self.target.as_ref().map(|t| t.host.clone()).unwrap_or_default();
        div()
            .flex_1()
            .flex()
            .flex_col()
            .child(parts::heading(format!("{} has a different key", super::model::short_host(&host)), "Nothing was sent to it."))
            .child(div().mt(px(20.)).child(parts::note(
                "Its key is not the one trusted before.",
                Some("A reinstalled machine gets a new key; so does a connection something is sitting in the middle of. Only you can tell which.".into()),
            )))
            .child(div().mt(px(16.)).child(parts::label("The key it shows now")).child(parts::value_box(fingerprint.to_string())))
            .child(parts::hint(format!("Trusted keys are kept in {file}. Forget the old one only if you know why it changed.")).mt(px(12.)))
            .child(self.buttons("Back", "Forget the old key".into(), true, cx))
    }
}

fn key_file_kind(algorithm: &str) -> &'static str {
    if algorithm.contains("ed25519") {
        "ed25519"
    } else if algorithm.contains("ecdsa") {
        "ecdsa"
    } else {
        "rsa"
    }
}
