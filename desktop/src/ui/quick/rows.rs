// One row of the list. A session row is two lines: its title with its
// project in grey beside it and its time at the right, then what it is doing
// or last said, coloured by what that means (clay: it wants you; blue: it is
// working; grey: it said this and stopped). An action row is one line: a
// plain icon, its name, its key.
//
// Every row leads with an 18px status slot on the panel's one left edge: a
// clay dot with a soft ring for needs you, a blue spinner for working, a
// small faint dot for a session at rest. No tinted boxes: the colour is in
// the dot and the second line, which is where the eye already is.

use super::*;
use crate::ui::conversation::spinner::Spinner;

/// The time at a row's right: a live clock for a running turn (in mono, so
/// the digits hold still as they tick), else how long ago.
pub(super) fn row_time(s: &QuickSession, now: i64) -> Option<(String, bool)> {
    let ago = |t: i64| Some(crate::api::sidebar::short_ago(now - t)).filter(|a| !a.is_empty());
    match s.state {
        SessionState::Running => clock::label(s.started_ms, now).map(|c| (c, true)),
        SessionState::AwaitingPermission => s.started_ms.and_then(ago).map(|a| (a, false)),
        _ => s.last_ms.and_then(ago).map(|a| (a, false)),
    }
}

/// A session's second line and its colour.
pub(super) fn row_line(s: &QuickSession) -> Option<(String, Rgba)> {
    let said = s.activity.clone().filter(|a| !a.trim().is_empty());
    match s.state {
        SessionState::AwaitingPermission => Some((said.unwrap_or_else(|| "Needs you".into()), glass::clay())),
        SessionState::Running => Some((said.unwrap_or_else(|| "Working".into()), glass::blue())),
        _ => said.map(|a| (a, glass::t2())),
    }
}

/// The status slot a session row leads with.
fn status(id: &str, state: SessionState) -> AnyElement {
    let slot = div().flex_none().size(px(SLOT)).flex().items_center().justify_center();
    match state {
        SessionState::AwaitingPermission => slot.child(glass::ask_dot(8.)).into_any_element(),
        SessionState::Running => slot
            .child(Spinner::new(ElementId::Name(format!("quick-spin-{id}").into()), rgba(0x2f6fdb47), glass::blue()).sized(12.))
            .into_any_element(),
        _ => slot.child(div().size(px(6.)).rounded_full().bg(glass::dot())).into_any_element(),
    }
}

fn action_icon(a: QuickAction) -> &'static str {
    match a {
        QuickAction::NewSession => "plus",
        QuickAction::OpenApp => "arrow-square-out",
        QuickAction::Reviews => "eye",
        QuickAction::Usage => "chart-bar",
        QuickAction::Settings => "gear-six",
    }
}

/// The key an action answers to in the list.
fn action_key(a: QuickAction) -> Option<String> {
    match a {
        QuickAction::NewSession => Some(format!("{}N", primary())),
        _ => None,
    }
}

/// The first line: the title, its project in grey after it.
fn title_line(title: &str, project: Option<String>) -> AnyElement {
    div()
        .flex()
        .items_baseline()
        .min_w_0()
        .gap(px(8.))
        .text_size(px(14.))
        .line_height(px(18.))
        .child(
            div()
                .min_w_0()
                .font_weight(FontWeight::MEDIUM)
                .text_color(glass::ink())
                .truncate()
                .child(SharedString::from(title.to_string())),
        )
        .children(project.filter(|p| p != title).map(|p| div().flex_none().text_color(glass::t3()).child(p)))
        .into_any_element()
}

impl QuickPanel {
    pub(super) fn render_row(&self, i: usize, item: &Item, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let (lead, h, text, right): (AnyElement, f32, AnyElement, Option<(String, bool)>) = match item {
            Item::Session(s) => {
                let line = row_line(s);
                (status(&s.id, s.state), ROW2_H, two_lines(&s.title, s.project.clone(), line), row_time(s, now))
            }
            Item::Recent(r) => {
                let age = r.at_ms.map(|t| crate::api::sidebar::short_ago(now - t)).filter(|a| !a.is_empty()).map(|a| (a, false));
                let line = r.said.clone().filter(|s| !s.trim().is_empty()).map(|s| (s, glass::t2()));
                (status(&r.id, SessionState::Idle), ROW2_H, two_lines(&r.title, r.project.clone(), line), age)
            }
            Item::Action(a) => {
                let icon_el = div()
                    .flex_none()
                    .size(px(SLOT))
                    .child(svg().path(icon(action_icon(*a))).size(px(SLOT)).text_color(glass::t2()))
                    .into_any_element();
                let label = div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(glass::ink())
                    .child(action_label(*a))
                    .into_any_element();
                (icon_el, ROW1_H, label, action_key(*a).map(|k| (k, true)))
            }
        };
        let row = div()
            .id(ElementId::NamedInteger("quick-row".into(), i as u64))
            .relative()
            .flex_none()
            .h(px(h))
            .px(px(ROW_X))
            .flex()
            .items_center()
            .gap(px(SLOT_GAP))
            .cursor_pointer()
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.sel != i {
                    this.sel = i;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.sel = i;
                this.activate(false, window, cx);
            }))
            .child(lead)
            .child(text)
            .children(right.map(|(label, mono)| {
                div()
                    .flex_none()
                    .text_color(glass::t3())
                    .map(|d| if mono { d.font_family(theme::MONO).text_size(px(11.5)) } else { d.text_size(px(12.)) })
                    .child(label)
            }));
        control(row).into_any_element()
    }
}

/// A session row's text: the title line over the second line, or the title
/// line alone, centred, when nothing is known to say under it.
fn two_lines(title: &str, project: Option<String>, line: Option<(String, Rgba)>) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .justify_center()
        .child(title_line(title, project))
        .children(line.map(|(text, color)| {
            div()
                .mt(px(2.))
                .text_size(px(12.5))
                .line_height(px(16.))
                .text_color(color)
                .truncate()
                .child(SharedString::from(text))
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(state: SessionState, activity: Option<&str>, started_ms: Option<i64>, last_ms: Option<i64>) -> QuickSession {
        QuickSession { id: "s".into(), title: "t".into(), project: None, state, activity: activity.map(Into::into), started_ms, last_ms }
    }

    #[test]
    fn a_row_says_its_time_as_a_clock_or_an_age() {
        let now = 10_000_000;
        assert_eq!(row_time(&session(SessionState::Running, None, Some(now - 21_000), None), now), Some(("0:21".into(), true)));
        assert_eq!(row_time(&session(SessionState::Running, None, None, None), now), None);
        assert_eq!(row_time(&session(SessionState::Idle, None, None, Some(now - 4 * 60_000)), now), Some(("4m".into(), false)));
        assert_eq!(row_time(&session(SessionState::Idle, None, None, None), now), None);
    }

    #[test]
    fn the_second_line_is_coloured_by_what_it_means() {
        let ask = row_line(&session(SessionState::AwaitingPermission, Some("Wants to run npm test"), None, None)).unwrap();
        assert_eq!((ask.0.as_str(), ask.1), ("Wants to run npm test", glass::clay()));
        let run = row_line(&session(SessionState::Running, None, None, None)).unwrap();
        assert_eq!((run.0.as_str(), run.1), ("Working", glass::blue()));
        assert_eq!(row_line(&session(SessionState::Idle, None, None, None)), None);
        assert_eq!(row_line(&session(SessionState::Idle, Some("one"), None, None)).unwrap().1, glass::t2());
    }
}
