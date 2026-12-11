// Switching between light and dark from the top bar's moon and sun.

use super::Shell;
use gpui::{Bounds, Context, IntoElement, Pixels, Window, canvas, prelude::*};
use std::cell::Cell;

thread_local! {
    /// Where the moon/sun button was last drawn, in window coordinates: the
    /// switch starts from its centre.
    static ANCHOR: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
}

impl Shell {
    /// Drawn inside the toggle, so the button's bounds are known to the switch.
    pub(super) fn reveal_anchor(&self) -> impl IntoElement {
        canvas(|bounds, _, _| ANCHOR.with(|a| a.set(Some(bounds))), |_, _, _, _| {}).absolute().size_full()
    }

    pub(super) fn switch_theme(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        crate::ui::appearance::toggle(cx);
    }
}
