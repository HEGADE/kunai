// Choosing a folder: "Add a project" (another codebase for the open session,
// AddProject.svelte) and the new-session screen's "Choose a folder". Same
// words as the web; drawn fresh in Calm (view.rs).
//
// The load-bearing rule is WHICH machine is asked. A folder is a path on one
// machine, and kunai is a fleet: a session on linux has a linux path, so its
// folders are listed by linux's server, never by whichever machine new
// sessions happen to start on. Asking the wrong one is what printed "open
// /home/ninja/coding: no such file or directory" on a Mac (plan.rs).
//
// Nothing here is ever a dead end: a starting folder that is gone falls back
// to that machine's home and says so, and a folder that cannot be listed is a
// sentence with a way on, never the operating system's error in red.

mod keys;
pub mod plan;
mod view;

use super::Shell;
use super::input::{InputEvent, TextInput};
use super::net::Listing;
use crate::api::Client;
use super::overlay::Overlay;
use super::toast;
use crate::api::wire::Command;
use gpui::{Context, Entity, FocusHandle, ScrollHandle, Subscription, Window, prelude::*};
use plan::{Problem, Recent, Typed};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// The folder a new session starts in.
    NewSession,
    /// Another codebase for the open session.
    AddProject,
}

/// How many recent codebases are offered above the listing.
const RECENT: usize = 4;

pub struct Browse {
    pub purpose: Purpose,
    /// The fleet key of the machine being browsed, and its name.
    pub machine: String,
    pub machine_label: String,
    /// The session a project is added to, and its own folder (which it
    /// already has, so adding it again is refused).
    pub session: Option<String>,
    pub session_cwd: String,
    pub listing: Option<Listing>,
    pub loading: bool,
    /// The first folder shown; the recent codebases are offered there.
    pub start: Option<String>,
    pub recent: Vec<Recent>,
    /// A quiet line above the list: why it opened somewhere else.
    pub notice: Option<String>,
    pub failure: Option<Failure>,
    /// The selected row of `rows()`; none means the folder being shown.
    pub sel: Option<usize>,
    pub focus: FocusHandle,
    pub scroll: ScrollHandle,
    pub editor: Option<PathEditor>,
    /// Counts requests, so a slow answer cannot replace a newer one.
    nonce: u64,
}

pub struct Failure {
    pub problem: Problem,
    /// The folder that could not be listed, as asked for.
    pub path: String,
    pub sentence: String,
}

/// The path bar while somebody types into it.
pub struct PathEditor {
    pub input: Entity<TextInput>,
    _sub: Subscription,
}

/// One row of the list: a recent codebase or a folder of the one shown.
pub struct Row {
    pub path: String,
    pub name: String,
    pub recent: bool,
    pub repo: bool,
    pub branch: String,
}

/// What to list next.
enum Req {
    /// The first folder; if it is gone, the machine's home instead.
    Open(String),
    Path(String),
    Typed(Typed),
}

/// A folder worth offering. Files are not projects, and a repository's own
/// `.git` is never one; other dotfolders stay, since projects live there too.
pub fn pickable(e: &super::net::DirEntry) -> bool {
    e.dir && e.name != ".git"
}

impl Browse {
    pub fn showing_recent(&self) -> bool {
        !self.recent.is_empty() && self.listing.as_ref().zip(self.start.as_ref()).is_some_and(|(l, s)| &l.path == s)
    }

    pub fn rows(&self) -> Vec<Row> {
        let mut out = Vec::new();
        if self.showing_recent() {
            for r in &self.recent {
                out.push(Row { path: r.path.clone(), name: plan::leaf(&r.path), recent: true, repo: r.repo, branch: r.branch.clone() });
            }
        }
        if let Some(l) = &self.listing {
            for e in l.entries.iter().filter(|e| pickable(e)) {
                let path = if e.path.is_empty() { format!("{}/{}", l.path.trim_end_matches('/'), e.name) } else { e.path.clone() };
                out.push(Row { path, name: e.name.clone(), recent: false, repo: e.repo, branch: e.branch.clone() });
            }
        }
        out
    }

    /// Where row `i` sits among the list's children (the section headings
    /// are children too), for scrolling it into view.
    pub fn child_of(&self, i: usize) -> usize {
        if !self.showing_recent() {
            return i;
        }
        if i < self.recent.len() { i + 1 } else { i + 2 }
    }

    /// What the primary button adds: the selected row, else the folder shown.
    pub fn chosen(&self) -> Option<String> {
        match self.sel {
            Some(i) => self.rows().into_iter().nth(i).map(|r| r.path),
            None => self.listing.as_ref().map(|l| l.path.clone()),
        }
    }

    /// Whether the chosen folder is the session's own (it has it already).
    pub fn already(&self) -> bool {
        self.purpose == Purpose::AddProject
            && self.chosen().is_some_and(|p| p.trim_end_matches('/') == self.session_cwd.trim_end_matches('/'))
    }
}

impl Shell {
    pub(super) fn open_browse(&mut self, purpose: Purpose, window: &mut Window, cx: &mut Context<Self>) {
        // Start beside the folder already in play, on the machine it is on:
        // the next one is usually a sibling.
        let (start, session, cwd) = match purpose {
            Purpose::NewSession => (plan::for_new_session(&self.target, self.home.project.as_deref()), None, String::new()),
            Purpose::AddProject => {
                let Some(o) = self.open.as_ref() else { return };
                (plan::for_session(&self.machine_of(&o.id), &o.chat.cwd), Some(o.id.clone()), o.chat.cwd.clone())
            }
        };
        let worked = self
            .live
            .iter()
            .map(|m| plan::Worked { machine: &m.machine, paths: [&m.repo, &m.project, &m.cwd], branch: &m.branch })
            .chain(self.history.iter().map(|h| plan::Worked { machine: &h.machine, paths: [&h.repo, &h.project, &h.cwd], branch: &h.branch }));
        let recent = plan::recent(worked, &start.machine, &[cwd.as_str()], RECENT);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.set_overlay(
            Overlay::Browse(Browse {
                purpose,
                machine_label: self.machine_label(&start.machine),
                machine: start.machine,
                session,
                session_cwd: cwd,
                listing: None,
                loading: true,
                start: None,
                recent,
                notice: None,
                failure: None,
                sel: None,
                focus,
                scroll: ScrollHandle::new(),
                editor: None,
                nonce: 0,
            }),
            cx,
        );
        self.browse_req(Req::Open(start.path), None, cx);
    }

    fn browse(&mut self) -> Option<&mut Browse> {
        match self.overlay.as_mut() {
            Some(Overlay::Browse(b)) => Some(b),
            _ => None,
        }
    }

    /// Lists a folder on the browsed machine.
    pub(super) fn browse_to(&mut self, path: String, cx: &mut Context<Self>) {
        self.browse_req(Req::Path(path), None, cx);
    }

    /// Up a level, with the folder just left selected so the way back is one key.
    pub(super) fn browse_up(&mut self, cx: &mut Context<Self>) {
        let Some(l) = self.browse().and_then(|b| b.listing.as_ref()) else { return };
        if l.parent.is_empty() || l.parent == l.path {
            return;
        }
        let (up, from) = (l.parent.clone(), l.path.clone());
        self.browse_req(Req::Path(up), Some(from), cx);
    }

    pub(super) fn browse_typed(&mut self, text: String, cx: &mut Context<Self>) {
        let current = self.browse().and_then(|b| b.listing.as_ref().map(|l| l.path.clone())).unwrap_or_default();
        let Some(t) = plan::resolve_typed(&text, &current) else { return };
        self.browse_req(Req::Typed(t), None, cx);
    }

    fn browse_req(&mut self, req: Req, select: Option<String>, cx: &mut Context<Self>) {
        let Some(b) = self.browse() else { return };
        b.nonce += 1;
        b.loading = true;
        let nonce = b.nonce;
        let machine = b.machine.clone();
        let asked = match &req {
            Req::Open(p) | Req::Path(p) | Req::Typed(Typed::Path(p)) => p.clone(),
            Req::Typed(Typed::Home(rest)) if rest.is_empty() => "~".into(),
            Req::Typed(Typed::Home(rest)) => format!("~/{rest}"),
        };
        let typed = matches!(req, Req::Typed(_));
        let client = self.client_of(&machine);
        self.call_on(client, cx, move |c| fetch(c, req), move |this, res, _| {
            let Some(b) = this.browse() else { return };
            if b.nonce != nonce {
                return;
            }
            b.loading = false;
            match res {
                Ok((l, fell_back)) => {
                    b.notice = fell_back.map(|p| {
                        let why = plan::explain(&p, &asked, &b.machine_label, false);
                        format!("{why} Showing the home folder instead.")
                    });
                    if b.start.is_none() {
                        b.start = Some(l.path.clone());
                    }
                    b.listing = Some(l);
                    b.failure = None;
                    b.editor = None;
                    let sel = select.and_then(|s| b.rows().iter().position(|r| r.path == s));
                    b.sel = sel;
                    if let Some(i) = b.sel {
                        b.scroll.scroll_to_item(b.child_of(i));
                    } else {
                        b.scroll.scroll_to_item(0);
                    }
                }
                Err(e) => {
                    let problem = plan::classify(&format!("{e:#}"));
                    let sentence = plan::explain(&problem, &asked, &b.machine_label, typed);
                    b.failure = Some(Failure { problem, path: asked, sentence });
                }
            }
        });
        cx.notify();
    }

    /// Adds the chosen folder (or starts the new session there).
    pub(super) fn browse_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.browse() else { return };
        if b.already() || b.loading && b.listing.is_none() {
            return;
        }
        let Some(path) = b.chosen() else { return };
        let (purpose, session) = (b.purpose, b.session.clone());
        self.close_overlay(window, cx);
        match purpose {
            Purpose::NewSession => self.set_home_project(path, cx),
            Purpose::AddProject => {
                // The socket is the open session's; the dialog is modal, so it
                // is still the one the dialog was opened for, but say so.
                if self.open.as_ref().map(|o| &o.id) != session.as_ref() {
                    return;
                }
                self.send(Command::add_project(path.clone()));
                toast::success(cx, format!("Added {}", plan::leaf(&path)), Some(path));
            }
        }
    }

    /// Opens a row: into the folder, for a recent codebase as for any other.
    pub(super) fn browse_open_row(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(row) = self.browse().and_then(|b| b.rows().into_iter().nth(i)) else { return };
        self.browse_to(row.path, cx);
    }

    pub(super) fn browse_select(&mut self, sel: Option<usize>, cx: &mut Context<Self>) {
        if let Some(b) = self.browse() {
            b.sel = sel;
            if let Some(i) = sel {
                b.scroll.scroll_to_item(b.child_of(i));
            }
        }
        cx.notify();
    }

    /// Turns the path bar into a field, holding `text` with the cursor after it.
    pub(super) fn browse_edit(&mut self, text: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.browse() else { return };
        let text = text.unwrap_or_else(|| b.listing.as_ref().map(|l| l.path.clone()).unwrap_or_default());
        let input = cx.new(|cx| {
            let mut i = TextInput::new("A path, or ~ for home", cx).mono();
            i.set_text_end(&text, cx);
            i
        });
        let sub = cx.subscribe_in(&input, window, |this, input, ev: &InputEvent, window, cx| match ev {
            InputEvent::Submit => {
                // The list takes the keyboard back at once, so the arrows work
                // on whatever arrives (and a failure is one key from retyping).
                let text = input.read(cx).text().to_string();
                this.browse_stop_edit(window, cx);
                this.browse_typed(text, cx);
            }
            InputEvent::Cancel | InputEvent::Up | InputEvent::Down => this.browse_stop_edit(window, cx),
            InputEvent::Changed => cx.notify(),
        });
        input.update(cx, |i, cx| i.focus(window, cx));
        if let Some(b) = self.browse() {
            b.editor = Some(PathEditor { input, _sub: sub });
        }
        cx.notify();
    }

    pub(super) fn browse_stop_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.browse() else { return };
        b.editor = None;
        let focus = b.focus.clone();
        window.focus(&focus, cx);
        cx.notify();
    }
}

/// The listing a request asks for, on the machine's own server. Opening falls
/// back to home when the first folder is gone or closed to kunai, and returns
/// why, so the dialog opens on something rather than on an error.
fn fetch(c: &Client, req: Req) -> anyhow::Result<(Listing, Option<Problem>)> {
    match req {
        Req::Open(p) => match c.browse(&p) {
            Ok(l) => Ok((l, None)),
            Err(e) if !p.is_empty() => {
                let problem = plan::classify(&format!("{e:#}"));
                if problem == Problem::Unreachable {
                    return Err(e);
                }
                Ok((c.browse("")?, Some(problem)))
            }
            Err(e) => Err(e),
        },
        Req::Path(p) | Req::Typed(Typed::Path(p)) => Ok((c.browse(&p)?, None)),
        Req::Typed(Typed::Home(rest)) => {
            let home = c.browse("")?;
            if rest.is_empty() {
                return Ok((home, None));
            }
            Ok((c.browse(&format!("{}/{rest}", home.path.trim_end_matches('/')))?, None))
        }
    }
}
