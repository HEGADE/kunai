// Choosing a folder: "Add a project" (another codebase for the open session,
// AddProject.svelte) and the new-session screen's "Choose a folder". Drawn in
// Calm (view.rs).
//
// It is a search. Walking a tree one listing at a time is how somebody who
// does not know where a folder is finds it; somebody choosing where to work
// nearly always knows its name. So the dialog opens on a focused field:
// empty, it offers what is most likely wanted (the folders this machine's
// sessions worked in, then its git checkouts); typed into, it ranks every
// folder the machine's index knows (search.rs); and a query that starts with
// `/` or `~` is a path, completed a segment at a time from the machine's own
// listing. Enter takes the highlighted folder.
//
// The load-bearing rule is still WHICH machine is asked. A folder is a path on
// one machine, and kunai is a fleet: a session on linux has a linux path, so
// its folders are searched on linux's server, never on whichever machine new
// sessions happen to start on (plan.rs). An older server without the index
// still works: the search falls back to the home folder's own listing, and
// typing a path works against any server.

mod keys;
pub mod plan;
pub mod search;
mod view;

use super::Shell;
use super::input::{InputEvent, TextInput};
use super::net::{FolderIndex, Listing};
use super::overlay::Overlay;
use super::toast;
use crate::api::Client;
use crate::api::wire::Command;
use gpui::{Context, Entity, ScrollHandle, Subscription, Window, prelude::*};
use plan::{Problem, Recent};
use search::{Candidate, PathQuery};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// The folder a new session starts in.
    NewSession,
    /// Another codebase for the open session.
    AddProject,
}

/// How many recent folders are offered before anything is typed.
const RECENT: usize = 5;
/// How many checkouts are offered before anything is typed.
const PROJECTS: usize = 40;
/// How many matches a search shows: past this the query wants another letter.
const MATCHES: usize = 80;

/// Where the folders to search come from.
pub enum Source {
    Loading,
    /// The machine's folder index.
    Index(FolderIndex),
    /// A server without the index: its home folder's own listing.
    Home(Listing),
    /// Neither could be read.
    Failed(Problem),
}

pub struct Browse {
    pub purpose: Purpose,
    /// The fleet key of the machine searched, and its name.
    pub machine: String,
    pub machine_label: String,
    /// The session a project is added to, and its own folder (which it
    /// already has, so adding it again is refused).
    pub session: Option<String>,
    pub session_cwd: String,
    pub input: Entity<TextInput>,
    _sub: Subscription,
    /// What is typed, as last read from the field.
    pub query: String,
    pub recent: Vec<Recent>,
    pub source: Source,
    /// The listings typed paths asked for, by folder (None while asked).
    pub listings: HashMap<String, Option<Result<Listing, Problem>>>,
    /// What the list shows, worked out when the query or the data changes.
    pub rows: Vec<Row>,
    /// The highlighted row: what Enter takes.
    pub sel: Option<usize>,
    pub scroll: ScrollHandle,
}

/// One row of the list.
#[derive(Clone, Debug, Default)]
pub struct Row {
    pub path: String,
    pub name: String,
    /// The quiet line: where it is ("" for a typed path's children, which
    /// all share the folder typed).
    pub place: String,
    /// The matched characters, as char indices.
    pub name_hits: Vec<usize>,
    pub place_hits: Vec<usize>,
    pub repo: bool,
    pub branch: String,
    /// The heading drawn above this row (only before anything is typed).
    pub section: Option<&'static str>,
    /// The typed folder itself, above its children: a path ending in `/`
    /// can be taken as it is.
    pub here: bool,
}

/// What the field holds.
pub enum Mode {
    Empty,
    Search,
    Path(PathQuery),
    /// A `~` path before the machine's home is known.
    PathWaiting,
}

/// A folder worth offering. Files are not projects, and a repository's own
/// `.git` is never one.
pub fn pickable(e: &super::net::DirEntry) -> bool {
    e.dir && e.name != ".git"
}

impl Browse {
    pub fn home(&self) -> &str {
        match &self.source {
            Source::Index(ix) => &ix.home,
            Source::Home(l) => &l.path,
            _ => "",
        }
    }

    pub fn mode(&self) -> Mode {
        let q = self.query.as_str();
        if q.trim().is_empty() {
            return Mode::Empty;
        }
        if !search::is_path(q) {
            return Mode::Search;
        }
        match search::path_query(q, self.home()) {
            Some(p) => Mode::Path(p),
            None => Mode::PathWaiting,
        }
    }

    /// Every folder the search can offer: the recent ones first, then the
    /// machine's, each once.
    fn candidates(&self) -> Vec<Candidate> {
        let mut out: Vec<Candidate> = self
            .recent
            .iter()
            .map(|r| Candidate { path: r.path.clone(), name: plan::leaf(&r.path), recent: true, repo: r.repo, branch: r.branch.clone(), touched: 0 })
            .collect();
        let mut seen: HashMap<String, usize> = out.iter().enumerate().map(|(i, c)| (c.path.clone(), i)).collect();
        let mut add = |c: Candidate| match seen.get(&c.path) {
            Some(&i) => {
                let r = &mut out[i];
                r.repo |= c.repo;
                r.touched = c.touched;
                if r.branch.is_empty() {
                    r.branch = c.branch;
                }
            }
            None => {
                seen.insert(c.path.clone(), out.len());
                out.push(c);
            }
        };
        match &self.source {
            Source::Index(ix) => {
                for f in &ix.folders {
                    add(Candidate { path: f.path.clone(), name: f.name.clone(), recent: false, repo: f.repo, branch: f.branch.clone(), touched: f.touched });
                }
            }
            Source::Home(l) => {
                for e in l.entries.iter().filter(|e| pickable(e) && !e.name.starts_with('.')) {
                    add(Candidate { path: e.path.clone(), name: e.name.clone(), recent: false, repo: e.repo, branch: e.branch.clone(), touched: 0 });
                }
            }
            _ => {}
        }
        out
    }

    /// Works the rows out again. `keep` holds the highlight on the same
    /// folder (more data arrived); otherwise it goes back to the top (the
    /// query changed).
    pub fn refresh(&mut self, keep: bool) {
        let was = self.sel.and_then(|i| self.rows.get(i)).map(|r| r.path.clone());
        let home = self.home().to_string();
        let mut rows = Vec::new();
        match self.mode() {
            Mode::Empty => {
                let cands = self.candidates();
                let row = |c: &Candidate| Row {
                    path: c.path.clone(),
                    name: c.name.clone(),
                    place: search::place(&c.path, &home),
                    repo: c.repo,
                    branch: c.branch.clone(),
                    ..Default::default()
                };
                for (i, c) in cands.iter().filter(|c| c.recent).take(RECENT).enumerate() {
                    rows.push(Row { section: (i == 0).then_some("Recent"), ..row(c) });
                }
                let mut projects: Vec<&Candidate> = cands.iter().filter(|c| !c.recent && c.repo).collect();
                projects.sort_by(|a, b| b.touched.cmp(&a.touched).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
                for (i, c) in projects.into_iter().take(PROJECTS).enumerate() {
                    rows.push(Row { section: (i == 0).then_some("Projects"), ..row(c) });
                }
            }
            Mode::Search => {
                let cands = self.candidates();
                for h in search::rank(&self.query, &cands, &home, crate::ui::settings::clock::now_secs()).into_iter().take(MATCHES) {
                    let c = &cands[h.i];
                    rows.push(Row {
                        path: c.path.clone(),
                        name: c.name.clone(),
                        place: search::place(&c.path, &home),
                        name_hits: h.name_hits,
                        place_hits: h.place_hits,
                        repo: c.repo,
                        branch: c.branch.clone(),
                        ..Default::default()
                    });
                }
            }
            Mode::Path(q) => {
                if let Some(Some(Ok(l))) = self.listings.get(&q.dir) {
                    if q.seg.is_empty() {
                        rows.push(Row { path: l.path.clone(), name: plan::leaf(&l.path), place: search::place(&l.path, &home), here: true, ..Default::default() });
                    }
                    let kids: Vec<&super::net::DirEntry> = l.entries.iter().filter(|e| pickable(e)).collect();
                    let names: Vec<&str> = kids.iter().map(|e| e.name.as_str()).collect();
                    for (i, hits) in search::filter_children(&names, &q.seg) {
                        let e = kids[i];
                        let path = if e.path.is_empty() { format!("{}/{}", l.path.trim_end_matches('/'), e.name) } else { e.path.clone() };
                        rows.push(Row { path, name: e.name.clone(), name_hits: hits, repo: e.repo, branch: e.branch.clone(), ..Default::default() });
                    }
                }
            }
            Mode::PathWaiting => {}
        }
        self.rows = rows;
        self.sel = match was.filter(|_| keep).and_then(|p| self.rows.iter().position(|r| r.path == p)) {
            Some(i) => Some(i),
            None if self.rows.is_empty() => None,
            None => Some(0),
        };
        self.scroll_to_sel();
    }

    /// Where row `i` sits among the list's children (a section heading is a
    /// child too), for scrolling it into view.
    pub fn child_of(&self, i: usize) -> usize {
        i + self.rows.iter().take(i + 1).filter(|r| r.section.is_some()).count()
    }

    pub fn scroll_to_sel(&self) {
        match self.sel {
            // The first row of a section brings its heading with it.
            Some(i) if self.rows[i].section.is_some() => self.scroll.scroll_to_item(self.child_of(i) - 1),
            Some(i) => self.scroll.scroll_to_item(self.child_of(i)),
            None => self.scroll.scroll_to_item(0),
        }
    }

    /// What a typed path's folder came back as: None while it is asked for.
    pub fn typed_listing(&self) -> Option<&Result<Listing, Problem>> {
        match self.mode() {
            Mode::Path(q) => self.listings.get(&q.dir).and_then(|r| r.as_ref()),
            _ => None,
        }
    }

    /// What Enter takes: the highlighted row.
    pub fn chosen(&self) -> Option<String> {
        self.sel.and_then(|i| self.rows.get(i)).map(|r| r.path.clone())
    }

    /// Whether the chosen folder is the session's own (it has it already).
    pub fn already(&self) -> bool {
        self.purpose == Purpose::AddProject
            && self.chosen().is_some_and(|p| p.trim_end_matches('/') == self.session_cwd.trim_end_matches('/'))
    }
}

impl Shell {
    pub(super) fn open_browse(&mut self, purpose: Purpose, window: &mut Window, cx: &mut Context<Self>) {
        // The machine the folder will be on: the open session's, or the one
        // the new session starts on. Never simply the hub: on a Mac, a linux
        // session's `/home/ninja/coding` is "no such file or directory".
        let (machine, session, cwd) = match purpose {
            Purpose::NewSession => (self.target.clone(), None, String::new()),
            Purpose::AddProject => {
                let Some(o) = self.open.as_ref() else { return };
                (self.machine_of(&o.id), Some(o.id.clone()), o.chat.cwd.clone())
            }
        };
        let worked = self
            .live
            .iter()
            .map(|m| plan::Worked { machine: &m.machine, paths: [&m.repo, &m.project, &m.cwd], branch: &m.branch })
            .chain(self.history.iter().map(|h| plan::Worked { machine: &h.machine, paths: [&h.repo, &h.project, &h.cwd], branch: &h.branch }));
        let recent = plan::recent(worked, &machine, &[cwd.as_str()], RECENT);
        let input = cx.new(|cx| TextInput::new("Search folders", cx));
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| this.on_browse_input(ev, window, cx));
        input.update(cx, |i, cx| i.focus(window, cx));
        let mut b = Browse {
            purpose,
            machine_label: self.machine_label(&machine),
            machine: machine.clone(),
            session,
            session_cwd: cwd,
            input,
            _sub: sub,
            query: String::new(),
            recent,
            source: Source::Loading,
            listings: HashMap::new(),
            rows: Vec::new(),
            sel: None,
            scroll: ScrollHandle::new(),
        };
        b.refresh(false);
        self.set_overlay(Overlay::Browse(b), cx);
        let client = self.client_of(&machine);
        self.call_on(client, cx, load_source, |this, res, cx| {
            let Some(b) = this.browse() else { return };
            b.source = match res {
                Ok(s) => s,
                Err(e) => Source::Failed(plan::classify(&format!("{e:#}"))),
            };
            b.refresh(true);
            this.browse_ensure_listing(cx);
            cx.notify();
        });
    }

    fn browse(&mut self) -> Option<&mut Browse> {
        match self.overlay.as_mut() {
            Some(Overlay::Browse(b)) => Some(b),
            _ => None,
        }
    }

    fn on_browse_input(&mut self, ev: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.browse() else { return };
        match ev {
            InputEvent::Changed => {
                let text = b.input.read(cx).text().to_string();
                // A Tab the platform typed into the field is a completion.
                if text.contains('\t') {
                    b.query = text.replace('\t', "");
                    return self.browse_complete(window, cx);
                }
                b.query = text;
                b.refresh(false);
                self.browse_ensure_listing(cx);
            }
            InputEvent::Up => self.browse_step(-1, cx),
            InputEvent::Down => self.browse_step(1, cx),
            InputEvent::Submit => return self.browse_pick(window, cx),
            // Escape clears what is typed first, and only then closes.
            InputEvent::Cancel => {
                if b.query.is_empty() {
                    return self.close_overlay(window, cx);
                }
                self.browse_set_query(String::new(), window, cx);
            }
        }
        cx.notify();
    }

    /// Replaces what is typed, the cursor after it.
    fn browse_set_query(&mut self, text: String, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.browse() else { return };
        b.input.update(cx, |i, cx| i.set_text_end(&text, cx));
        b.query = text;
        b.refresh(false);
        self.browse_ensure_listing(cx);
        cx.notify();
    }

    /// Moves the highlight, stopping at either end.
    pub(super) fn browse_step(&mut self, by: i32, cx: &mut Context<Self>) {
        let Some(b) = self.browse() else { return };
        let n = b.rows.len();
        if n == 0 {
            return;
        }
        b.sel = Some(match (b.sel, by > 0) {
            (None, _) => 0,
            (Some(i), true) => (i + 1).min(n - 1),
            (Some(i), false) => i.saturating_sub(1),
        });
        b.scroll_to_sel();
        cx.notify();
    }

    pub(super) fn browse_select(&mut self, sel: Option<usize>, cx: &mut Context<Self>) {
        if let Some(b) = self.browse() {
            b.sel = sel;
        }
        cx.notify();
    }

    /// Tab: the highlighted folder becomes the typed path, so its own
    /// folders come next. From a search that turns a match into a path.
    pub(super) fn browse_complete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.browse() else { return };
        let i = b.sel.unwrap_or(0);
        let text = match (b.rows.get(i), b.mode()) {
            // The typed folder itself is already complete.
            (Some(row), Mode::Path(q)) if !row.here => search::complete(&q, &row.name),
            (Some(row), Mode::Empty | Mode::Search) => format!("{}/", search::compact(&row.path, b.home()).trim_end_matches('/')),
            // Nothing to complete: the field stays as it was typed.
            _ => b.query.clone(),
        };
        self.browse_set_query(text, window, cx);
    }

    /// Asks the machine for the folder a typed path names, once.
    fn browse_ensure_listing(&mut self, cx: &mut Context<Self>) {
        let Some(b) = self.browse() else { return };
        let Mode::Path(q) = b.mode() else { return };
        if b.listings.contains_key(&q.dir) {
            return;
        }
        // Marked as asked, so a second keystroke in the same folder does not
        // ask again.
        b.listings.insert(q.dir.clone(), None);
        let dir = q.dir.clone();
        let machine = b.machine.clone();
        let client = self.client_of(&machine);
        self.call_on(client, cx, move |c| c.browse(&dir), move |this, res, cx| {
            let Some(b) = this.browse() else { return };
            b.listings.insert(q.dir.clone(), Some(res.map_err(|e| plan::classify(&format!("{e:#}")))));
            b.refresh(true);
            cx.notify();
        });
    }

    /// Adds the chosen folder (or makes it the new session's).
    pub(super) fn browse_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.browse() else { return };
        if b.already() {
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

    /// A click on a row highlights it; a second click takes it.
    pub(super) fn browse_click(&mut self, i: usize, count: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.browse_select(Some(i), cx);
        if count >= 2 {
            self.browse_pick(window, cx);
        }
    }
}

/// What the search searches, from the machine's own server: its folder
/// index, or on a server that has none, its home folder's listing.
fn load_source(c: &Client) -> anyhow::Result<Source> {
    match c.browse_index() {
        Ok(ix) => Ok(Source::Index(ix)),
        Err(e) => {
            if plan::classify(&format!("{e:#}")) == Problem::Unreachable {
                return Err(e);
            }
            Ok(Source::Home(c.browse("")?))
        }
    }
}
