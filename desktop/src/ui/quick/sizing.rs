// How tall the panel is. It is sized to what it holds rather than fixed: a
// list as tall as its rows, up to MAX_H, after which the list scrolls; and a
// session's view as tall as its reply, up to the same.
//
// The one rule that matters is at the cap: the list's visible height always
// ends on a row's bottom edge, never through the middle of one, and never on
// a section's name with nothing under it. Pure arithmetic, tested.

use super::*;

/// What sits around the list: the search row and the footer, each with its hairline.
pub(super) const LIST_CHROME: f32 = SEARCH_H + 1. + 1. + FOOTER_H;
/// The height the list takes when nothing matches.
const EMPTY_H: f32 = 96.;

/// One entry of the list as laid out: a section's name, or row `i`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Entry {
    Label(&'static str),
    Row(usize),
}

impl Entry {
    pub(super) fn height(self, items: &[Item]) -> f32 {
        match self {
            Entry::Label(_) => SECTION_H,
            Entry::Row(i) => match items.get(i) {
                Some(Item::Action(_)) => ROW1_H,
                _ => ROW2_H,
            },
        }
    }
}

/// Which section a row is listed under.
pub(super) fn section_of(item: &Item) -> &'static str {
    match item {
        Item::Session(s) if rank(s.state) < 2 => "Now",
        Item::Session(_) | Item::Recent(_) => "Recent",
        Item::Action(_) => "Actions",
    }
}

/// The list in order, each section's name before its first row.
pub(super) fn entries(items: &[Item]) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut last = None;
    for (i, item) in items.iter().enumerate() {
        let s = section_of(item);
        if last != Some(s) {
            out.push(Entry::Label(s));
            last = Some(s);
        }
        out.push(Entry::Row(i));
    }
    out
}

/// The list's visible height, padding included, given entry heights
/// (`true` for a section's name) and the room there is. All of it when it
/// fits; otherwise as many whole rows as fit, dropping a name left at the
/// bottom with no row under it.
pub(super) fn list_view_h(heights: &[(bool, f32)], room: f32) -> f32 {
    let full: f32 = LIST_TOP + heights.iter().map(|(_, h)| h).sum::<f32>() + LIST_BOTTOM;
    if full <= room {
        return full;
    }
    let mut y = LIST_TOP;
    let mut end = LIST_TOP;
    for &(label, h) in heights {
        if y + h + LIST_BOTTOM > room {
            break;
        }
        y += h;
        if !label {
            end = y;
        }
    }
    end + LIST_BOTTOM
}

impl QuickPanel {
    /// The list's visible height for `items`.
    pub(super) fn list_h(&self, items: &[Item]) -> f32 {
        if items.is_empty() {
            return EMPTY_H;
        }
        let heights: Vec<(bool, f32)> =
            entries(items).into_iter().map(|e| (matches!(e, Entry::Label(_)), e.height(items))).collect();
        list_view_h(&heights, MAX_H - LIST_CHROME)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_list_is_shown_whole() {
        let h = [(true, 28.), (false, 52.), (false, 52.)];
        assert_eq!(list_view_h(&h, 400.), LIST_TOP + 132. + LIST_BOTTOM);
    }

    #[test]
    fn a_long_list_ends_on_a_whole_row() {
        // 28 + 52 * 9 = 496, too tall for 300.
        let mut h = vec![(true, 28.)];
        h.extend(std::iter::repeat_n((false, 52.), 9));
        let v = list_view_h(&h, 300.);
        // 6 + 28 + 52 * 5 = 294, and 4 under it: 298 fits, a sixth row would not.
        assert_eq!(v, LIST_TOP + 28. + 52. * 5. + LIST_BOTTOM);
        assert!(v <= 300.);
    }

    #[test]
    fn a_section_name_is_never_left_at_the_bottom() {
        // Two rows, then a name that would just fit, then its row which would not.
        let h = [(true, 28.), (false, 52.), (false, 52.), (true, 28.), (false, 52.)];
        let room = LIST_TOP + 28. + 104. + 28. + LIST_BOTTOM + 10.;
        assert_eq!(list_view_h(&h, room), LIST_TOP + 28. + 104. + LIST_BOTTOM);
    }

    #[test]
    fn rows_fall_into_now_recent_and_actions() {
        let s = |state| Item::Session(QuickSession {
            id: "s".into(),
            title: "t".into(),
            project: None,
            state,
            activity: None,
            started_ms: None,
            last_ms: None,
        });
        let r = Item::Recent(QuickRecent { id: "r".into(), title: "t".into(), project: None, at_ms: None, said: None });
        let items = [s(SessionState::AwaitingPermission), s(SessionState::Running), s(SessionState::Idle), r, Item::Action(QuickAction::Usage)];
        assert_eq!(
            entries(&items),
            vec![
                Entry::Label("Now"),
                Entry::Row(0),
                Entry::Row(1),
                Entry::Label("Recent"),
                Entry::Row(2),
                Entry::Row(3),
                Entry::Label("Actions"),
                Entry::Row(4),
            ]
        );
    }
}
