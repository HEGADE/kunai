// The main window's root: the shell, with the welcome deck in front of it
// while the deck is showing. The shell is built (and starts reading the
// server) from the first frame, so it is ready the moment the deck is done.

use super::{Finished, Onboarding, Options};
use crate::ui::shell::Shell;
use gpui::{AnyElement, Context, Entity, Focusable, Subscription, Window, prelude::*};

pub struct Main {
    pub shell: Entity<Shell>,
    deck: Option<(Entity<Onboarding>, Subscription)>,
}

impl Main {
    pub fn new(shell: Entity<Shell>, deck: Option<Options>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Main { shell, deck: None };
        if let Some(opts) = deck {
            this.show_deck(opts, window, cx);
        }
        this
    }

    /// Puts the deck in front of the shell (a first run, or Settings' "Show
    /// welcome again").
    pub fn show_deck(&mut self, opts: Options, window: &mut Window, cx: &mut Context<Self>) {
        let deck = cx.new(|cx| Onboarding::new(opts, cx));
        let sub = cx.subscribe_in(&deck, window, |this, _, _: &Finished, window, cx| {
            this.deck = None;
            // The shell takes the keyboard back, as it has it at a normal start.
            window.focus(&this.shell.focus_handle(cx), cx);
            cx.notify();
        });
        self.deck = Some((deck, sub));
        cx.notify();
    }
}

impl Render for Main {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let front: AnyElement = match &self.deck {
            Some((deck, _)) => deck.clone().into_any_element(),
            None => self.shell.clone().into_any_element(),
        };
        gpui::div().size_full().child(front)
    }
}
