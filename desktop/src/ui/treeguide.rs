// The curved guides of a tree: a 1px line down each level that runs on past
// a row, and a rounded elbow joining a child to its parent's line. The
// session sidebar (shell/sessions.rs) and the Settings tree
// (settings/treeview.rs) both draw their rows through this, so the two trees
// are the same drawing at their own row heights.
//
// A row says where its lines go the way api::sidebartree::Row does: `rails`
// holds, for each level above it, whether that level's line runs on below
// the row; `depth` is how deep it sits; `kids` that children are shown under
// it, so a line starts beneath its icon.

use gpui::{Div, Rgba, div, prelude::*, px};

#[derive(Clone, Copy)]
pub struct Guides {
    /// Each level's indent.
    pub indent: f32,
    /// Where a level's line runs inside its indent (under the parent's icon).
    pub x: f32,
    /// The row's height.
    pub row_h: f32,
    /// How far down a parent row its own line starts (just under its icon).
    pub kid_from: f32,
    pub color: Rgba,
}

/// Adds a row's guides to `el`, which must be `relative` and `row_h` tall.
pub fn draw(mut el: Div, rails: &[bool], depth: usize, kids: bool, g: Guides) -> Div {
    let line = || div().absolute().w(px(1.)).bg(g.color);
    for (j, &goes_on) in rails.iter().enumerate() {
        let x = j as f32 * g.indent + g.x;
        if goes_on {
            el = el.child(line().left(px(x)).top_0().h(px(g.row_h)));
        }
        if j + 1 == depth {
            // The elbow: down from the top, a rounded corner, across.
            el = el.child(
                div()
                    .absolute()
                    .left(px(x))
                    .top_0()
                    .w(px(g.indent - g.x - 2.))
                    .h(px((g.row_h / 2.).floor() + 1.))
                    .border_l_1()
                    .border_b_1()
                    .border_color(g.color)
                    .rounded_bl(px(6.)),
            );
        }
    }
    if kids {
        // From under this row's icon down to its first child.
        let x = depth as f32 * g.indent + g.x;
        el = el.child(line().left(px(x)).top(px(g.kid_from)).h(px(g.row_h - g.kid_from)));
    }
    el
}
