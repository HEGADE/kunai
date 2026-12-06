// Every state of the sheet with made-up facts and no network, so each can
// be looked at and screenshot headless (examples/addmachine.rs).

use super::model::{ClaudeCode, Kunai, Link, Linger, Run, SignIn};
use super::{AddMachine, AuthKind, Stage};
use crate::api::settings::MachineInfo;
use crate::remote::Event;
use crate::remote::plan::{Phase, Probe, Said};
use crate::remote::ssh::{Auth, Target};
use gpui::Context;

/// The states the example can open on.
pub const STATES: [&str; 14] = [
    "where",
    "options",
    "nokey",
    "connecting",
    "hostkey",
    "error",
    "installing",
    "claude-missing",
    "claude-installing",
    "claude-failed",
    "signin",
    "signin-paste",
    "done-claude",
    "done",
];

fn probe(claude: bool) -> Probe {
    Probe {
        os: "Darwin".into(),
        arch: "arm64".into(),
        host: "studio".into(),
        user: "ninja".into(),
        claude: if claude { "/Users/ninja/.local/bin/claude".into() } else { String::new() },
        fetch: true,
        bash: true,
        ..Default::default()
    }
}

fn run(upto: &[Phase]) -> Run {
    let mut r = Run::new(false);
    r.apply(Event::KunaiStarted);
    for p in upto {
        r.apply(Event::Said(Said::Done(*p)));
    }
    r
}

impl AddMachine {
    pub(super) fn fixture(&mut self, state: &str, cx: &mut Context<Self>) {
        self.addr.update(cx, |i, cx| i.set_text_end("ninja@studio.local", cx));
        let reached = |this: &mut AddMachine, claude: bool| {
            this.probe = Some(probe(claude));
            this.target = Some(Target { host: "studio.local".into(), port: 22, user: "ninja".into(), auth: Auth::Mine });
            this.claude = if claude { ClaudeCode::Present } else { ClaudeCode::Missing };
            this.stage = Stage::Work;
        };
        let live = [Phase::Prerequisites, Phase::Binary, Phase::Service, Phase::Live];
        let linked = |this: &mut AddMachine| {
            let mut r = run(&live);
            r.apply(Event::Said(Said::Phone("https://studio.tail75ba2a.ts.net:8443".into())));
            r.apply(Event::Finished(Ok(Some(0))));
            this.run = Some(r);
            this.kunai = Kunai::Installing;
        };
        match state {
            "options" => {
                self.options_open = true;
                self.auth = AuthKind::File;
                self.key_file = Some("/Users/ninja/keys/studio.pem".into());
                self.port.update(cx, |i, cx| i.set_text("2222", cx));
            }
            "nokey" => {
                self.target = Some(Target { host: "studio.local".into(), port: 22, user: "ninja".into(), auth: Auth::Mine });
                self.stage = Stage::NoKey;
                self.password.update(cx, |i, cx| i.set_text("hunter2hunt", cx));
            }
            "connecting" => self.stage = Stage::Connecting,
            "error" => self.error = Some("No machine called studio.local could be found.".into()),
            "hostkey" => {
                self.target = Some(Target { host: "studio.local".into(), port: 22, user: "ninja".into(), auth: Auth::Mine });
                self.stage = Stage::HostKey {
                    key: String::new(),
                    fingerprint: "SHA256:q3Vt0m4lR6p9cK2yQ1nJ8xWb5zF7hD0aE3sG6uI9oPk".into(),
                    algorithm: "ssh-ed25519".into(),
                };
            }
            "installing" => {
                reached(self, true);
                self.run = Some(run(&[Phase::Prerequisites, Phase::Binary]));
                self.run.as_mut().unwrap().phases.retain(|_| true);
                self.kunai = Kunai::Installing;
            }
            "claude-missing" => reached(self, false),
            "claude-installing" => {
                reached(self, false);
                self.claude = ClaudeCode::Installing;
            }
            "claude-failed" => {
                reached(self, false);
                self.claude = ClaudeCode::Failed {
                    why: "Its installer stopped (exit 1).".into(),
                    tail: vec!["Downloading Claude Code...".into(), "curl: (6) Could not resolve host: downloads.claude.ai".into()],
                };
            }
            "signin" | "signin-paste" => {
                reached(self, false);
                self.claude = ClaudeCode::Installed("2.1.330 (Claude Code)".into());
                linked(self);
                self.account_name.update(cx, |i, cx| i.set_text("work", cx));
                self.account = SignIn::Waiting;
                self.login_url = "https://claude.ai/oauth/authorize".into();
                self.show_code = state == "signin-paste";
            }
            "done-claude" | "done" => {
                let claude = state == "done";
                reached(self, claude);
                if !claude {
                    self.claude = ClaudeCode::Installed("2.1.330 (Claude Code)".into());
                    self.account_name.update(cx, |i, cx| i.set_text("work", cx));
                    self.account = SignIn::Done;
                } else {
                    self.account = SignIn::Unneeded;
                }
                linked(self);
                self.register = Link::Done;
                self.linger = Linger::Unneeded;
                self.added = Some(MachineInfo { id: "studio".into(), label: "studio".into(), url: "https://studio.tail75ba2a.ts.net:8443".into(), ..Default::default() });
                self.stage = Stage::Done;
            }
            _ => {}
        }
    }
}
