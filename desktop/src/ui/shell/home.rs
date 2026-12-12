// The New session screen, as approved (kunai-notes/designs/new-session-astra):
// "What should kunai work on?" beside a small mountain print that turns from
// day to night with the theme; the composer, whose sheet is the conversation
// side's Composer (embedded) set inside an outer edge with the destination
// line under it: machine / folder / where (this checkout or a worktree), and
// the account at the far end; then two lists side by side, the machine's
// recent folders and the fleet, either of which is a place to start.
//
// Sending creates the session where the line says and sends the text as its
// first prompt. Every picker opens from its own button (`menu_at`), 16 below
// it, and the lists fade while one is open.

use super::astrapop::{folder_tint, glyph, ns_ring, pop, pop_detail, pop_heading, pop_note, pop_row, pop_sep, reach_dot, reach_word, tile};
use super::{Shell, browse, toast};
use crate::api::chat::project_name;
use crate::api::reach::Reach;
use crate::api::sidebartree::{in_machine_order, looks_like_laptop};
use crate::theme;
use crate::ui::composer::chevron;
use gpui::{
    AnyElement, Bounds, ClickEvent, Context, FontWeight, Image, ImageFormat, IntoElement, Pixels, Point, SharedString, Window, canvas, div, img, point,
    prelude::*, px, relative,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

/// How far below its button a picker hangs.
const MENU_DROP: f32 = 16.;
/// The composer's column.
const COLUMN: f32 = 816.;
/// Popover widths: the machine list, the folders, the worktree and branch
/// choices, the account.
const MACHINE_W: f32 = 389.;
const FOLDER_W: f32 = 368.;
const WORKTREE_W: f32 = 296.;
const ACCOUNT_W: f32 = 216.;
/// How many rows each list under the composer shows.
const LIST_ROWS: usize = 5;

thread_local! {
    // Where each button of the destination line (and the composer itself)
    // was last painted, so a picker hangs from the button rather than from
    // wherever on it the click landed.
    static PILLS: RefCell<HashMap<&'static str, Bounds<Pixels>>> = RefCell::new(HashMap::new());
}

/// How a picker lines up with what opened it: the machine list with the
/// composer's left edge, the account with its button's right edge (plus 4),
/// every other one 4 left of its button.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Align {
    Composer,
    Right(f32),
    Left,
}

/// A picker's top-left corner: 16 under its button. Falls back to the click
/// when the button has not been painted yet.
fn menu_at(pill: Option<Bounds<Pixels>>, composer: Option<Bounds<Pixels>>, align: Align, click: Point<Pixels>) -> Point<Pixels> {
    let Some(b) = pill else { return point(click.x - px(40.), click.y + px(20.)) };
    let y = b.origin.y + b.size.height + px(MENU_DROP);
    let x = match (align, composer) {
        (Align::Composer, Some(c)) => c.origin.x,
        (Align::Right(w), _) => b.origin.x + b.size.width + px(4.) - px(w),
        _ => b.origin.x - px(4.),
    };
    point(x, y)
}

fn align_of(which: Pick) -> Align {
    match which {
        Pick::Machine => Align::Composer,
        Pick::Account => Align::Right(ACCOUNT_W),
        _ => Align::Left,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pick {
    Project,
    Machine,
    Account,
    Worktree,
    Branch,
}

/// "/home/me/coding/kunai" -> "~/coding/kunai". Any home folder, not only
/// this computer's: a folder on a peer is under that machine's home, which
/// is a different path from this one's.
pub(super) fn compact_path(path: &str) -> String {
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
        && (path == home || path.starts_with(&format!("{home}/")))
    {
        return format!("~{}", &path[home.len()..]);
    }
    for root in ["/Users/", "/home/"] {
        if let Some(rest) = path.strip_prefix(root)
            && !rest.is_empty()
        {
            let (_, tail) = rest.split_once('/').unwrap_or((rest, ""));
            return if tail.is_empty() { "~".into() } else { format!("~/{tail}") };
        }
    }
    path.to_string()
}

/// The print: rasterised from assets/art/ridge.svg with its grain and edge
/// fade baked in (GPUI draws an svg as a one-colour mask), at 3x so it stays
/// sharp on a Retina screen. The sun becomes a moon at night.
fn ridge() -> Arc<Image> {
    static DAY: OnceLock<Arc<Image>> = OnceLock::new();
    static NIGHT: OnceLock<Arc<Image>> = OnceLock::new();
    if theme::is_dark() {
        NIGHT.get_or_init(|| Arc::new(Image::from_bytes(ImageFormat::Png, include_bytes!("../../../assets/art/ridge-night@3x.png").to_vec()))).clone()
    } else {
        DAY.get_or_init(|| Arc::new(Image::from_bytes(ImageFormat::Png, include_bytes!("../../../assets/art/ridge-day@3x.png").to_vec()))).clone()
    }
}

/// What the composer calls the machine it runs on.
pub(super) fn this_machine_word(fixture: bool) -> &'static str {
    if cfg!(target_os = "macos") || fixture { "This Mac" } else { "This machine" }
}

/// One machine as the New session screen lists it.
pub(super) struct MachineRow {
    pub key: String,
    pub label: String,
    pub reach: Reach,
    pub laptop: bool,
    /// The folder a session is working in right now, if one is.
    pub working: Option<String>,
}

impl Shell {
    /// The machines in the order every picker shows them: this one, then the
    /// ones that answer, the ones being asked, the ones that do not.
    pub(super) fn machine_rows(&self) -> Vec<MachineRow> {
        let mut rows: Vec<MachineRow> = self
            .machine_entries()
            .into_iter()
            .map(|(key, label, _)| {
                let reach = self.machine_reach(&key);
                let working = self
                    .live
                    .iter()
                    .filter(|m| m.machine == key && m.state == "running")
                    .find_map(|m| [m.repo.as_str(), m.project.as_str(), m.cwd.as_str()].into_iter().find(|p| !p.is_empty()).and_then(project_name));
                MachineRow { laptop: key.is_empty() && self.fixture_rows.is_some() || looks_like_laptop(&label), key, label, reach, working }
            })
            .collect();
        in_machine_order(&mut rows, |m| (m.key.is_empty(), m.reach));
        rows
    }

    pub(super) fn render_home(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let a = theme::astra();
        let dark = theme::is_dark();
        let open = match &self.overlay {
            Some(super::Overlay::Pick { which, .. }) => Some(*which),
            _ => None,
        };
        let heading = div()
            .when(!dark, |d| d.font_family(theme::SERIF).text_size(px(39.)).line_height(px(46.)).font_weight(FontWeight::NORMAL))
            .when(dark, |d| d.font_family(theme::SANS).text_size(px(34.)).line_height(px(44.)).font_weight(FontWeight::MEDIUM))
            .text_color(a.ink)
            .child("What should kunai work on?");
        let intro = div()
            .relative()
            .flex_none()
            .h(px(150.))
            .flex()
            .items_end()
            .pb(px(25.))
            .pl(px(2.))
            .child(img(ridge()).absolute().right(px(2.)).bottom_0().w(px(344.)).h(px(344. * 150. / 390.)))
            .child(heading);
        let yolo = self.home.mode == "bypassPermissions";
        let composer = div()
            .id("ns-composer")
            .relative()
            .flex_none()
            .rounded(px(22.))
            .border_1()
            .border_color(if yolo { theme::calm().yolo } else { a.edge })
            .bg(a.shelf)
            .shadow(theme::astra_composer_shadow())
            .child(self.home_composer.clone())
            .child(self.destination(open, cx))
            .child(
                canvas(|b, _, _| PILLS.with(|p| p.borrow_mut().insert("composer", b)), |_, _, _, _| {})
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            );
        let repo = self.home.project.as_ref().is_some_and(|p| self.home.is_repo.get(p) == Some(&true));
        // The column is the design's 628: heading 150, composer 210, lists
        // 228 under a 40 gap. Longer lists run on below it, so the composer
        // stays where it is however many rows there are.
        let block = div()
            .w_full()
            .max_w(px(COLUMN))
            .h(px(628.))
            .flex_none()
            .flex()
            .flex_col()
            .children(self.render_resume_ask(cx))
            .child(intro)
            .child(composer)
            .children(repo.then(|| self.render_wt_setup_note()).flatten())
            .child(self.lists(open.is_some() || self.home_composer.read(cx).menu_open(), cx));
        // Centred in the pane and lifted 21, as the design places it: the bar
        // above is 54, so 96 more below than above lands the composer where
        // the 1440 x 900 frame has it.
        div()
            .id("home")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                div()
                    .w_full()
                    .min_h(relative(1.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .px(px(24.))
                    .pt(px(16.))
                    .pb(px(112.))
                    .child(block),
            )
            .into_any_element()
    }

    /// The line under the sheet: machine / folder / where, and the account.
    fn destination(&self, open: Option<Pick>, cx: &mut Context<Self>) -> impl IntoElement {
        let a = theme::astra();
        let fixture = self.fixture_rows.is_some();
        let machine = self.machine_rows().into_iter().find(|m| m.key == self.target);
        let (mlabel, reach, laptop) = match &machine {
            Some(m) if m.key.is_empty() => (this_machine_word(fixture).to_string(), m.reach, m.laptop),
            Some(m) => (m.label.clone(), m.reach, m.laptop),
            None => (self.machine_name(), Reach::Online, false),
        };
        let device = div()
            .relative()
            .flex_none()
            .size(px(18.))
            .child(glyph(if laptop { "a-laptop" } else { "a-server" }, 18., a.soft))
            .child(div().absolute().right(px(-2.5)).bottom(px(-0.5)).child(reach_dot(reach, 7., Some(a.shelf))));
        let mut row = div()
            .flex()
            .items_center()
            .gap(px(3.))
            .h(px(51.))
            .px(px(12.))
            .text_size(px(13.5))
            .line_height(px(17.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(a.soft)
            .child(self.dest_button("pill-machine", device.into_any_element(), mlabel, false, Pick::Machine, open, cx));
        let project = self.home.project.clone();
        let folder = project.as_deref().and_then(project_name).unwrap_or_else(|| "Choose a folder".into());
        row = row.child(slash()).child(
            self.dest_button("pill-project", glyph("a-folder", 18., a.ink).into_any_element(), folder, true, Pick::Project, open, cx)
                .max_w(px(322.))
                .when_some(project.clone(), |d, p| {
                    let full = compact_path(&p);
                    d.tooltip(move |_, cx| crate::ui::tip::tip(format!("Folder \u{b7} {full}"), None, cx))
                }),
        );
        let repo = project.as_ref().is_some_and(|p| self.home.is_repo.get(p) == Some(&true));
        if repo {
            let label = self.wt_pill_label(cx);
            row = row
                .child(slash())
                .child(self.dest_button("pill-worktree", glyph("a-git", 18., a.soft).into_any_element(), label, false, Pick::Worktree, open, cx).max_w(px(260.)));
        }
        let account = if self.home.cli.is_empty() { self.default_account() } else { self.home.cli.clone() };
        row.child(div().flex_1())
            .child(self.dest_button("pill-account", glyph("a-account", 18., a.soft).into_any_element(), account, false, Pick::Account, open, cx))
    }

    /// A button of the destination line: its icon, its value, a chevron.
    #[allow(clippy::too_many_arguments)]
    fn dest_button(
        &self,
        id: &'static str,
        icon: AnyElement,
        value: String,
        strong: bool,
        which: Pick,
        open: Option<Pick>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let a = theme::astra();
        let on = open == Some(which);
        div()
            .id(id)
            .relative()
            .min_w_0()
            .h(px(34.))
            .px(px(9.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .gap(px(8.))
            .cursor_pointer()
            .when(on, |d| d.bg(a.hover))
            .hover(move |s| s.bg(a.hover))
            .child(icon)
            .child(
                div()
                    .min_w_0()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .when(strong, |d| d.text_color(a.ink).font_weight(FontWeight::SEMIBOLD))
                    .child(value),
            )
            .child(chevron(on))
            .child(
                canvas(move |b, _, _| PILLS.with(|p| p.borrow_mut().insert(id, b)), |_, _, _, _| {})
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            )
            .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                if this.overlay.is_some() {
                    return this.close_overlay(window, cx);
                }
                let at = PILLS.with(|p| {
                    let p = p.borrow();
                    menu_at(p.get(id).copied(), p.get("composer").copied(), align_of(which), ev.position())
                });
                this.open_pick(which, at, cx);
                match which {
                    Pick::Worktree => this.focus_wt_name(window, cx),
                    Pick::Account => this.refresh_quotas(None, cx),
                    _ => {}
                }
            }))
    }

    pub(super) fn render_pick(&self, which: Pick, cx: &mut Context<Self>) -> impl IntoElement {
        let a = theme::astra();
        let close = |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| this.close_overlay(window, cx);
        let on_this = self.target.is_empty();
        let place = if on_this { "this Mac".to_string() } else { self.machine_label(&self.target) };
        let place = if on_this && !(cfg!(target_os = "macos") || self.fixture_rows.is_some()) { "this machine".to_string() } else { place };
        match which {
            Pick::Project => {
                let mut p = pop(FOLDER_W, 15.).child(pop_heading(format!("Recent folders on {place}")));
                let choices = self.project_choices();
                if choices.is_empty() {
                    p = p.child(pop_note("No folders yet"));
                }
                for (i, path) in choices.into_iter().take(10).enumerate() {
                    let on = self.home.project.as_deref() == Some(path.as_str());
                    let label = project_name(&path).unwrap_or_else(|| path.clone());
                    let lead = tile("a-folder", folder_tint(&a, i), 30., 8., 17.).into_any_element();
                    p = p.child(
                        pop_row(SharedString::from(format!("proj-{i}")), Some(lead), label, Some(pop_detail(compact_path(&path), true)), None, on, false, 52.)
                            .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                                close(this, w, cx);
                                this.set_home_project(path.clone(), cx);
                                this.home_composer.update(cx, |c, cx| c.focus(w, cx));
                            })),
                    );
                }
                p.child(pop_sep()).child(
                    pop_row("proj-browse", Some(glyph("a-browse", 18., a.soft).into_any_element()), "Browse folders\u{2026}", None, None, false, false, 34.)
                        .on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.open_browse(browse::Purpose::NewSession, w, cx))),
                )
            }
            Pick::Machine => {
                let mut p = pop(MACHINE_W, 15.).child(pop_heading("Machine"));
                let rows = self.machine_rows();
                let lone = rows.len() <= 1;
                for (i, m) in rows.into_iter().enumerate() {
                    let on = m.key == self.target;
                    // Only a machine that answers can start a session; this one always can.
                    let off = !m.key.is_empty() && m.reach != Reach::Online;
                    let lead = tile(if m.laptop { "a-laptop" } else { "a-server" }, a.grey, 30., 8., 17.).when(off, |d| d.opacity(0.64)).into_any_element();
                    let detail = machine_detail(&m, self.fixture_rows.is_some(), true);
                    let status = div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .mr(px(4.))
                        .text_size(px(12.5))
                        .line_height(px(17.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(a.muted)
                        .child(reach_dot(m.reach, 7., None))
                        .child(reach_word(m.reach))
                        .into_any_element();
                    let key = m.key.clone();
                    p = p.child(
                        pop_row(SharedString::from(format!("hm-{i}")), Some(lead), m.label.clone(), detail, Some(status), on, off, 52.).when(!off, |d| {
                            d.on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                                close(this, w, cx);
                                this.pick_machine(key.clone(), cx);
                            }))
                        }),
                    );
                }
                if lone {
                    p = p.child(pop_note("Other machines on your tailnet that run kunai appear here."));
                }
                p
            }
            Pick::Account => {
                let current = if self.home.cli.is_empty() { self.default_account() } else { self.home.cli.clone() };
                let mut p = pop(ACCOUNT_W, 15.).child(pop_heading("Account"));
                for (i, choice) in self.account_choices(&self.target.clone()).into_iter().enumerate() {
                    let on = choice.name.eq_ignore_ascii_case(&current);
                    let right = choice
                        .status
                        .clone()
                        .or_else(|| choice.used.map(crate::ui::usage::quota::pct_label))
                        .map(|s| div().text_size(px(12.)).font_weight(FontWeight::NORMAL).text_color(a.muted).child(s).into_any_element());
                    let name = choice.name.clone();
                    p = p.child(pop_row(SharedString::from(format!("ha-{i}")), None, choice.name, None, right, on, false, 34.).on_click(cx.listener(
                        move |this, _: &ClickEvent, w, cx| {
                            close(this, w, cx);
                            let name = name.clone();
                            this.home_pick(
                                move |h| {
                                    h.cli = name;
                                    h.provider_model.clear();
                                },
                                cx,
                            );
                        },
                    )));
                }
                p
            }
            Pick::Worktree => self.render_wt_pick(cx),
            Pick::Branch => {
                let mut p = pop(WORKTREE_W, 15.).child(pop_heading("Base branch for new worktree"));
                match &self.home.branches {
                    None => p = p.child(pop_note("Reading the branches\u{2026}")),
                    Some((_, b)) => {
                        let current = if self.home.wt_base.is_empty() { b.default.clone() } else { self.home.wt_base.clone() };
                        let mut list = div().id("branches").max_h(px(320.)).overflow_y_scroll().flex().flex_col();
                        for (i, r) in b.refs.iter().enumerate() {
                            let name = r.name.clone();
                            let hint = if r.current {
                                Some(pop_detail("current branch", false))
                            } else if r.name == b.default {
                                Some(pop_detail("default", false))
                            } else {
                                None
                            };
                            let lead = glyph("a-git", 16., a.muted).into_any_element();
                            list = list.child(pop_row(SharedString::from(format!("br-{i}")), Some(lead), r.name.clone(), hint, None, name == current, false, 34.).on_click(
                                cx.listener(move |this, _: &ClickEvent, w, cx| {
                                    close(this, w, cx);
                                    // Choosing a base chooses a new worktree.
                                    this.home.worktree = true;
                                    this.home.wt_base = name.clone();
                                    cx.notify();
                                }),
                            ));
                        }
                        p = p.child(list);
                    }
                }
                p
            }
        }
    }

    /// A machine picked on this screen: new sessions start there.
    fn pick_machine(&mut self, key: String, cx: &mut Context<Self>) {
        if self.fixture_rows.is_some() {
            return toast::info(cx, "Not connected to a server", None);
        }
        self.set_target(key, cx);
    }

    /// The two lists under the composer: this machine's recent folders, and
    /// the machines. Faded while a picker is open, so the picker reads first.
    fn lists(&self, faded: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let a = theme::astra();
        let label = |title: &'static str| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .h(px(39.))
                .pb(px(10.))
                .mb(px(6.))
                .border_b_1()
                .border_color(a.line)
                .child(div().text_size(px(15.)).line_height(px(20.)).font_weight(FontWeight::SEMIBOLD).text_color(a.ink).child(title))
        };
        let browse = div()
            .id("ns-browse")
            .h(px(28.))
            .px(px(7.))
            .mr(px(-6.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .gap(px(6.))
            .cursor_pointer()
            .hover(move |s| s.bg(a.hover))
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(a.soft)
            .child(glyph("a-browse", 16., a.soft))
            .child("Browse\u{2026}")
            .on_click(cx.listener(|this, _: &ClickEvent, w, cx| this.open_browse(browse::Purpose::NewSession, w, cx)));
        let mut folders = div().w(relative(390.75 / 806.)).flex_none().flex().flex_col().child(label("Recent folders").child(browse));
        let choices = self.project_choices();
        if choices.is_empty() {
            folders = folders.child(div().pt(px(10.)).text_size(px(13.)).text_color(a.muted).child("Folders you work in show here. Browse to start in any folder."));
        }
        for (i, path) in choices.into_iter().take(LIST_ROWS).enumerate() {
            let name = project_name(&path).unwrap_or_else(|| path.clone());
            let tint = folder_tint(&a, i);
            let gid = SharedString::from(format!("nsf-{i}"));
            folders = folders.child(
                list_row(gid.clone(), tile("a-folder", tint, 34., 10., 19.), name, Some(mono_line(compact_path(&path))), None, false)
                    .child(glyph("a-right", 16., a.muted).invisible().group_hover(gid, |s| s.visible()))
                    .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                        this.set_home_project(path.clone(), cx);
                        this.home_composer.update(cx, |c, cx| c.focus(w, cx));
                    })),
            );
        }
        let mut machines = div().flex_1().min_w_0().flex().flex_col().child(label("Machines"));
        let fixture = self.fixture_rows.is_some();
        for (i, m) in self.machine_rows().into_iter().take(LIST_ROWS).enumerate() {
            // Only a machine that answers can start a session; this one always can.
            let off = !m.key.is_empty() && m.reach != Reach::Online;
            let status = div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(7.))
                .text_size(px(12.5))
                .line_height(px(17.))
                .font_weight(FontWeight::NORMAL)
                .text_color(a.muted)
                .child(reach_dot(m.reach, 7., None))
                .child(reach_word(m.reach));
            let detail = machine_detail(&m, fixture, false);
            let key = m.key.clone();
            machines = machines.child(
                list_row(
                    SharedString::from(format!("nsm-{i}")),
                    tile(if m.laptop { "a-laptop" } else { "a-server" }, a.grey, 34., 10., 19.).when(off, |d| d.opacity(0.64)),
                    m.label.clone(),
                    detail,
                    Some(status),
                    off,
                )
                .when(!off, |d| d.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pick_machine(key.clone(), cx)))),
            );
        }
        div()
            .flex()
            .flex_none()
            .gap(px(60.))
            .mt(px(40.))
            .mx(px(5.))
            .when(faded, |d| d.opacity(0.18))
            .child(folders)
            .child(machines)
    }
}

/// A list row: at least 61 high, its hit area 8 past the column on each
/// side, a 34 tile, the name over a quieter line, a status on the right.
fn list_row(
    id: SharedString,
    lead: gpui::Div,
    name: String,
    detail: Option<AnyElement>,
    status: Option<gpui::Div>,
    disabled: bool,
) -> gpui::Stateful<gpui::Div> {
    let a = theme::astra();
    div()
        .id(id.clone())
        .group(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(12.))
        .min_h(px(61.))
        .p(px(8.))
        .mx(px(-8.))
        .rounded(px(7.))
        .text_size(px(14.5))
        .line_height(px(19.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if disabled { a.muted } else { a.ink })
        .when(!disabled, move |d| d.cursor_pointer().hover(move |s| s.bg(a.hover)))
        .child(lead)
        .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.)).child(div().overflow_hidden().text_ellipsis().whitespace_nowrap().child(name)).children(detail))
        .children(status)
}

fn mono_line(text: String) -> AnyElement {
    let a = theme::astra();
    div()
        .font_family(theme::MONO)
        .text_size(px(12.5))
        .line_height(px(17.))
        .font_weight(FontWeight::NORMAL)
        .text_color(a.muted)
        .overflow_hidden()
        .text_ellipsis()
        .whitespace_nowrap()
        .child(text)
        .into_any_element()
}

/// The slash between the destination's parts: muted at 58%.
fn slash() -> impl IntoElement {
    let a = theme::astra();
    div().flex_none().px(px(2.)).text_size(px(15.)).font_weight(FontWeight::NORMAL).text_color(a.muted).opacity(0.58).child("/")
}

/// A machine's second line: "This Mac" for this one, or the folder a session
/// is working in, in blue with its ring.
fn machine_detail(m: &MachineRow, fixture: bool, small: bool) -> Option<AnyElement> {
    let a = theme::astra();
    let size = if small { 12. } else { 13. };
    if m.key.is_empty() {
        return Some(
            div().text_size(px(size)).line_height(px(17.)).font_weight(FontWeight::NORMAL).text_color(a.muted).child(this_machine_word(fixture)).into_any_element(),
        );
    }
    if let Some(folder) = &m.working {
        return Some(
            div()
                .flex()
                .items_center()
                .gap(px(7.))
                .text_size(px(size))
                .line_height(px(17.))
                .font_weight(FontWeight::NORMAL)
                .text_color(a.blue)
                .child(ns_ring(a.blue))
                .child(div().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(format!("Working in {folder}")))
                .into_any_element(),
        );
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    #[test]
    fn a_picker_hangs_16_under_its_button() {
        let pill = Bounds::new(point(px(625.), px(429.)), size(px(120.), px(34.)));
        let composer = Bounds::new(point(px(437.5), px(265.)), size(px(816.), px(210.)));
        // Clicked near the button's right end: still 4 left of its left edge.
        let at = menu_at(Some(pill), Some(composer), Align::Left, point(px(700.), px(440.)));
        assert_eq!(at, point(px(621.), px(429. + 34. + MENU_DROP)));
        // The machine list lines up with the composer.
        assert_eq!(menu_at(Some(pill), Some(composer), Align::Composer, point(px(0.), px(0.))).x, px(437.5));
        // The account ends 4 past its button's right edge.
        assert_eq!(menu_at(Some(pill), Some(composer), Align::Right(216.), point(px(0.), px(0.))).x, px(625. + 120. + 4. - 216.));
        // Not painted yet: under the click.
        assert_eq!(compact_path("/home/someone/coding/kunai"), "~/coding/kunai");
        assert_eq!(compact_path("/Users/me"), "~");
        assert_eq!(compact_path("/srv/app"), "/srv/app");
        assert_eq!(menu_at(None, None, Align::Left, point(px(100.), px(100.))), point(px(60.), px(120.)));
    }
}
