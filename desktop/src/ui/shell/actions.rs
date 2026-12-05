// The open session's actions, as a row of icons at the right of the top bar:
// share, add a project, run in a loop, schedule, details, and close set a
// little apart. At rest they sit hugged together in one quiet pill, so the
// bar stays calm and still reads as several things; with the pointer over
// them they spread into separate buttons, each named by its tooltip.
//
// The cluster reserves the width it spreads to, so spreading never takes
// room from the title: a long title keeps its ellipsis where it was.

use super::sidebar::ico;
use super::{Overlay, Shell, forms, no_drag, toast};
use crate::api::wire::Command;
use crate::theme;
use crate::ui::motion::{self, lerp};
use gpui::{
    AnimationExt, AnyElement, AnyView, App, ClickEvent, Context, ElementId, IntoElement, Render, Rgba, SharedString, SpringAnimation,
    WeakEntity, Window, div, point, prelude::*, px,
};
use std::time::Duration;

/// A glyph's box at rest, and the button it grows into.
const SLOT_REST: f32 = 16.;
const SLOT_SPREAD: f32 = 28.;
/// Space between neighbours: none at rest, a hairline when spread.
const GAP_REST: f32 = 0.;
const GAP_SPREAD: f32 = 2.;
/// Close is set apart from the safe actions in both states.
const APART_REST: f32 = 6.;
const APART_SPREAD: f32 = 12.;
/// The resting pill's inner margin, gone once the icons are buttons.
const PAD_REST: f32 = 7.;
const GLYPH: f32 = 16.;
/// How long a first click on Close stays armed.
const ARM_FOR: Duration = Duration::from_secs(4);

/// What the cluster remembers between frames.
#[derive(Default)]
pub struct Acts {
    /// The pointer is over the cluster.
    spread: bool,
    /// The session whose Close has been clicked once.
    armed: Option<String>,
    /// Bumped on every arm, so an older timeout cannot disarm a newer click.
    arm_gen: u64,
}

/// One icon button.
struct Slot {
    key: &'static str,
    icon: &'static str,
    color: Rgba,
    title: SharedString,
    note: Option<SharedString>,
    /// Drawn with a ring in this colour (Close, armed).
    ring: Option<Rgba>,
    /// Close only: the session its tooltip watches for being armed. The
    /// tooltip outlives the click that arms or the timeout that disarms,
    /// so it reads the state live rather than what it was built with.
    arm: Option<(WeakEntity<Shell>, String)>,
    apart: bool,
    click: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
}

/// The width of the row at a spread `p` (0 at rest, 1 spread).
fn width(n: usize, apart: bool, p: f32) -> f32 {
    let gaps = n.saturating_sub(1) as f32;
    let (gap, sep) = (lerp(GAP_REST, GAP_SPREAD, p), lerp(APART_REST, APART_SPREAD, p));
    let between = if apart { (gaps - 1.).max(0.) * gap + sep } else { gaps * gap };
    n as f32 * lerp(SLOT_REST, SLOT_SPREAD, p) + between + 2. * lerp(PAD_REST, 0., p) + 2.
}

impl Shell {
    pub(super) fn render_actions(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.open.as_ref().map(|o| o.id.clone()).or_else(|| self.selected.clone())?;
        let slots = self.action_slots(&id, cx);
        let apart = slots.iter().any(|s| s.apart);
        let n = slots.len();
        let t = theme::calm();
        let p_target = if self.acts.spread { 1. } else { 0. };
        let cluster = no_drag(div().id("acts"))
            .h(px(30.))
            .flex()
            .items_center()
            .rounded(px(10.))
            .border_1()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| this.set_spread(*hovered, cx)))
            .with_spring("acts-spread", SpringAnimation::new(motion::spring::TOGGLE).to(p_target), move |d, p| {
                let p = p.clamp(0., 1.);
                // The pill dissolves as the icons become buttons of their own.
                let rest = 1. - p;
                let mut d = d
                    .w(px(width(n, apart, p)))
                    .px(px(lerp(PAD_REST, 0., p)))
                    .bg(Rgba { a: rest, ..t.box_bg })
                    .border_color(Rgba { a: rest, ..t.line_strong });
                for (i, s) in slots.into_iter().enumerate() {
                    let lead = match (i, s.apart) {
                        (0, _) => 0.,
                        (_, true) => lerp(APART_REST, APART_SPREAD, p),
                        _ => lerp(GAP_REST, GAP_SPREAD, p),
                    };
                    d = d.child(slot(s, lead, p));
                }
                d
            });
        // The reserve: the row's full spread width, the icons at its right.
        Some(div().flex_none().w(px(width(n, apart, 1.))).flex().justify_end().child(cluster).into_any_element())
    }

    fn action_slots(&self, id: &str, cx: &mut Context<Self>) -> Vec<Slot> {
        let t = theme::calm();
        let live = self.fixture_rows.is_some() || self.live.iter().any(|m| m.id == id);
        let details = {
            let id = id.to_string();
            Slot {
                key: "act-info",
                icon: "info",
                color: t.text2,
                title: "Session details".into(),
                note: Some("Folder, branch, account".into()),
                ring: None,
                arm: None,
                apart: false,
                // Under the cluster, its right edge on the bar's.
                click: Box::new(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    let w = f32::from(window.viewport_size().width);
                    this.set_overlay(Overlay::Info { id: id.clone(), at: point(px(w - 14. - 380.), px(50.)) }, cx)
                })),
            }
        };
        // An ended session can only be looked at: reopening it from Recent
        // is what brings the rest back.
        if !live {
            return vec![details];
        }
        let shared = self.shared.as_ref().is_some_and(|(s, on)| s == id && *on);
        let looping = self.open.as_ref().is_some_and(|o| o.chat.note().is_some());
        let armed = self.acts.armed.as_deref() == Some(id);
        let sid = id.to_string();
        vec![
            Slot {
                key: "act-share",
                icon: "export",
                // Shared is a state, not just an action: a link you forgot
                // you made is the failure to avoid, so it shows at rest.
                color: if shared { t.ok } else { t.text2 },
                title: if shared { "Shared".into() } else { "Share\u{2026}".into() },
                note: shared.then(|| "Manage the link".into()),
                ring: None,
                arm: None,
                apart: false,
                click: Box::new(cx.listener({
                    let id = sid.clone();
                    move |this, _: &ClickEvent, w, cx| this.open_share(&id, w, cx)
                })),
            },
            Slot {
                key: "act-add",
                icon: "folder-simple-plus",
                color: t.text2,
                title: "Add project\u{2026}".into(),
                note: Some("Another codebase for this session".into()),
                ring: None,
                arm: None,
                apart: false,
                click: Box::new(cx.listener(|this, _: &ClickEvent, _, cx| this.open_browse(forms::Purpose::AddProject, cx))),
            },
            if looping {
                Slot {
                    key: "act-loop",
                    icon: "repeat",
                    color: t.run,
                    title: "Stop the loop".into(),
                    note: Some("A loop is running".into()),
                    ring: None,
                    arm: None,
                    apart: false,
                    click: Box::new(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.send(Command::stop_loop());
                        toast::info(cx, "Stopping the loop", None);
                    })),
                }
            } else {
                Slot {
                    key: "act-loop",
                    icon: "repeat",
                    color: t.text2,
                    title: "Run in a loop\u{2026}".into(),
                    note: Some("Run this prompt in a loop".into()),
                    ring: None,
                    arm: None,
                    apart: false,
                    click: Box::new(cx.listener(|this, _: &ClickEvent, w, cx| this.open_loop(w, cx))),
                }
            },
            Slot {
                key: "act-sched",
                icon: "calendar-plus",
                color: t.text2,
                title: "Schedule\u{2026}".into(),
                note: Some("Schedule a prompt for later".into()),
                ring: None,
                arm: None,
                apart: false,
                click: Box::new(cx.listener(|this, _: &ClickEvent, w, cx| this.open_schedule(w, cx))),
            },
            details,
            Slot {
                key: "act-close",
                icon: "power",
                color: if armed { t.del } else { t.text2 },
                title: "Close session".into(),
                note: Some("Ends it; it stays in Recent".into()),
                ring: armed.then_some(t.del),
                arm: Some((cx.entity().downgrade(), sid.clone())),
                apart: true,
                // Two clicks: the first arms, the second closes. Ending a
                // session is the one action here that cannot be clicked back.
                click: Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if this.acts.armed.as_deref() == Some(&sid) {
                        this.acts.armed = None;
                        this.close_session(&sid, cx);
                    } else {
                        this.arm_close(&sid, cx);
                    }
                    cx.notify();
                })),
            },
        ]
    }

    fn set_spread(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.acts.spread == hovered {
            return;
        }
        self.acts.spread = hovered;
        // Walking away is changing your mind.
        if !hovered {
            self.acts.armed = None;
        }
        cx.notify();
    }

    fn arm_close(&mut self, id: &str, cx: &mut Context<Self>) {
        self.acts.armed = Some(id.to_string());
        self.acts.arm_gen += 1;
        let gen_now = self.acts.arm_gen;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ARM_FOR).await;
            let _ = this.update(cx, |this, cx| {
                if this.acts.arm_gen == gen_now && this.acts.armed.take().is_some() {
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

/// One icon, `lead` px after its neighbour, at spread `p`.
fn slot(s: Slot, lead: f32, p: f32) -> impl IntoElement {
    let t = theme::calm();
    let (title, note, arm) = (s.title.clone(), s.note.clone(), s.arm.clone());
    let click = s.click;
    div()
        .id(ElementId::Name(s.key.into()))
        .flex_none()
        .ml(px(lead))
        .w(px(lerp(SLOT_REST, SLOT_SPREAD, p)))
        .h(px(28.))
        .rounded(px(8.))
        .border_1()
        .border_color(s.ring.unwrap_or(Rgba { a: 0., ..t.del }))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|st| st.bg(theme::calm().sunk))
        .child(ico(s.icon, GLYPH, s.color))
        .tooltip(move |_, cx| {
            let (title, note, arm) = (title.clone(), note.clone(), arm.clone());
            cx.new(move |cx| {
                if let Some(shell) = arm.as_ref().and_then(|(s, _)| s.upgrade()) {
                    cx.observe(&shell, |_, _, cx| cx.notify()).detach();
                }
                Tip { title, note, arm }
            })
            .into()
        })
        .on_click(move |ev, w, cx| click(ev, w, cx))
}

/// A tooltip: the action's name, and a quieter line saying what it does.
pub(super) struct Tip {
    title: SharedString,
    note: Option<SharedString>,
    arm: Option<(WeakEntity<Shell>, String)>,
}

/// A plain tooltip (no arming), for other small icon buttons in the shell.
pub(super) fn tip(title: impl Into<SharedString>, note: Option<SharedString>, cx: &mut App) -> AnyView {
    let title = title.into();
    cx.new(move |_| Tip { title, note, arm: None }).into()
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        let armed = self
            .arm
            .as_ref()
            .and_then(|(s, id)| s.upgrade().map(|s| s.read(cx).acts.armed.as_deref() == Some(id.as_str())))
            .unwrap_or(false);
        let title: SharedString = if armed { "Click again to close".into() } else { self.title.clone() };
        div()
            .font_family(theme::SANS)
            .px(px(9.))
            .py(px(6.))
            .rounded(px(8.))
            .bg(t.box_bg)
            .border_1()
            .border_color(t.line)
            .shadow_md()
            .flex()
            .flex_col()
            .gap(px(1.))
            .child(div().text_size(px(12.5)).text_color(if armed { t.del } else { t.text }).child(title))
            .children(self.note.clone().map(|n| div().text_size(px(12.)).text_color(t.text3).child(n)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rest_is_tight_and_spread_is_a_row_of_buttons() {
        // Six icons, Close apart: hugged into a pill of ~114px at rest...
        assert!((width(6, true, 0.) - (6. * 16. + 6. + 14. + 2.)).abs() < 1e-3);
        // ...and six 28px buttons, 2px apart, Close 12px further, spread.
        assert!((width(6, true, 1.) - (6. * 28. + 4. * 2. + 12. + 2.)).abs() < 1e-3);
        // The reserve is the widest the row gets, so the title never moves.
        for i in 0..=10 {
            assert!(width(6, true, i as f32 / 10.) <= width(6, true, 1.) + 1e-3);
        }
        // A lone icon (an ended session) has nothing to set apart.
        assert!((width(1, false, 1.) - 30.).abs() < 1e-3);
    }
}
