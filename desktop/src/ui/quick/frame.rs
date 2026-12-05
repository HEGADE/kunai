// The panel's frame: the card everything sits on, its footer of key hints,
// and moving it about.
//
// The panel is a fixed size, filled by its sections rather than sized to
// them: a panel that hugged one session was a thin strip, and one stretched
// around it was an empty box. The footer is not a band of key hints but one
// pill naming what Enter and its companion will do to the selected row.
//
// It moves by its header and by any part of it that is not a control: a
// press there arms a drag, and the first movement with the button still down
// hands the move to the system (`start_window_move`), the same way the main
// window's top bar does. Controls (rows, buttons, the text fields) stop their
// press from reaching the card, so a click on them is still a click.

use super::*;
use gpui::MouseMoveEvent;

/// A press on the card that may become a move.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Drag {
    Idle,
    /// Pressed on an empty part of the card; a move starts on the first motion.
    Armed,
    /// Handed to the system, which is moving the window.
    Moving,
}

/// Stops a press from arming a drag, for anything that answers a click.
pub(super) fn control<E: InteractiveElement>(e: E) -> E {
    e.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

impl QuickPanel {
    /// Whether the system is moving the window for us. While it is, the
    /// window may briefly lose focus (an X11 window manager grabs the
    /// keyboard for the length of a move), which must not read as a click
    /// somewhere else.
    pub fn is_moving(&self) -> bool {
        self.drag == Drag::Moving
    }

    /// The window has the keyboard again, so any move is over.
    pub fn settle(&mut self) {
        self.drag = Drag::Idle;
    }

    /// Whether the panel has been dragged since it opened.
    pub fn was_moved(&self) -> bool {
        self.moved
    }

    fn on_card_move(&mut self, ev: &MouseMoveEvent, window: &mut Window, _: &mut Context<Self>) {
        match (self.drag, ev.pressed_button) {
            (Drag::Armed, Some(MouseButton::Left)) => {
                self.drag = Drag::Moving;
                self.moved = true;
                window.start_window_move();
            }
            (Drag::Armed, _) => self.drag = Drag::Idle,
            // The pointer is moving with no button held: the move is over.
            // Whether the keyboard came back with it is the host's question
            // (it is already watching, see shell/quick.rs), since the window
            // manager may hand focus back a moment after the button comes up.
            (Drag::Moving, None) => self.drag = Drag::Idle,
            _ => {}
        }
    }

    /// What Enter (and Cmd+Enter) will do, named for the selected row.
    fn footer_actions(&self) -> Vec<(String, String)> {
        let p = primary();
        let enter = "\u{21b5}".to_string();
        let in_app = format!("{p}\u{21b5}");
        match &self.mode {
            Mode::Detail(_) => {
                let mut v = Vec::new();
                if self.focus.as_ref().is_some_and(|f| f.state == Some(SessionState::Running)) {
                    v.push(("Stop".into(), format!("{p}.")));
                }
                v.push(("Send".into(), enter));
                v.push(("Open in kunai".into(), in_app));
                v
            }
            Mode::List => match self.items().get(self.sel) {
                Some(Item::Session(_)) => vec![("Open".into(), enter), ("Open in kunai".into(), in_app)],
                Some(Item::Recent(_)) => vec![("Resume in kunai".into(), enter)],
                Some(Item::Action(a)) => vec![(action_label(*a).into(), enter)],
                None => Vec::new(),
            },
        }
    }

    fn render_footer(&self, t: &Theme) -> AnyElement {
        let esc = match self.mode {
            Mode::List => "close",
            Mode::Detail(_) => "back",
        };
        let actions = self.footer_actions();
        let n = actions.len();
        let mut pill = div()
            .flex()
            .items_center()
            .h(px(34.))
            .pl(px(14.))
            .pr(px(5.))
            .gap(px(12.))
            .rounded(px(17.))
            .bg(t.box_bg)
            .border_1()
            .border_color(t.line)
            .shadow_xs()
            .text_size(px(13.));
        for (i, (label, keys)) in actions.into_iter().enumerate() {
            let first = i == 0;
            pill = pill.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .when(first, |d| d.font_weight(FontWeight::MEDIUM).text_color(t.text))
                            .when(!first, |d| d.text_color(t.text2))
                            .child(label),
                    )
                    .child(kbd(&keys, t)),
            );
            if i + 1 < n {
                pill = pill.child(div().w(px(1.)).h(px(16.)).bg(t.line));
            }
        }
        div()
            .flex_none()
            .h(px(FOOTER_H))
            .px(px(LIST_X + 4.))
            .flex()
            .items_center()
            .justify_between()
            .text_size(px(12.))
            // Escape sits apart at the near end: it is the way out, not an action.
            .child(hint("esc", esc, t))
            .when(n > 0, |d| d.child(pill))
            .into_any_element()
    }
}

impl Render for QuickPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::calm();
        // Typing always lands in a field. If focus has gone nowhere (the
        // window was just made, or the system took it and gave it back), it
        // goes to the field the current view types into.
        if window.focused(cx).is_none() {
            self.focus_field(window, cx);
        }
        let content = match self.mode.clone() {
            Mode::List => self.render_list_view(&t, cx),
            Mode::Detail(id) => self.render_detail(&id, &t, cx),
        };
        // Changing mode slides the new content in a few pixels as it fades.
        let since = self.mode_changed.elapsed().as_secs_f32() / motion::SETTLE.as_secs_f32();
        let p = if since < 1. { Some(motion::ease_out(since)) } else { None };
        if p.is_some() {
            window.request_animation_frame();
        }
        let content = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .when_some(p, |d, p| d.relative().top(px(motion::travel::RISE * (1. - p))).opacity(p))
            .child(content);

        // Two layers: a tight one that seats the card, and a deep soft one
        // that lifts it off whatever is behind, a video included.
        let shadow = vec![
            BoxShadow { color: hsla(30. / 360., 0.25, 0.10, 0.12), offset: point(px(0.), px(1.)), blur_radius: px(3.), spread_radius: px(0.), inset: false },
            BoxShadow { color: hsla(30. / 360., 0.25, 0.08, 0.26), offset: point(px(0.), px(16.)), blur_radius: px(36.), spread_radius: px(-10.), inset: false },
        ];

        let panel = div()
            .id("quick-panel")
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            // A press on the card (not on a control) may become a move; either
            // way it stays on the card rather than reading as a click beside it.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.drag = Drag::Armed;
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(Self::on_card_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    if this.drag == Drag::Armed {
                        this.drag = Drag::Idle;
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &Back, window, cx| this.escape(window, cx)))
            .on_action(cx.listener(|this, _: &OpenInApp, window, cx| {
                if this.mode == Mode::List {
                    return this.activate(true, window, cx);
                }
                if let Mode::Detail(id) = &this.mode {
                    cx.emit(QuickEvent::OpenInApp(id.clone()));
                }
            }))
            // The shortcut that opened the panel closes it again.
            .on_action(cx.listener(|_, _: &crate::app::ToggleQuick, _, cx| cx.emit(QuickEvent::Dismiss("the shortcut again"))))
            .on_action(cx.listener(|this, _: &Allow, _, cx| this.answer(true, cx)))
            .on_action(cx.listener(|this, _: &Deny, _, cx| this.answer(false, cx)))
            .on_action(cx.listener(|this, _: &StopTurn, _, cx| {
                if let Mode::Detail(id) = &this.mode {
                    cx.emit(QuickEvent::Stop(id.clone()));
                }
            }))
            .size_full()
            .bg(t.canvas)
            .rounded(px(16.))
            .border_1()
            .border_color(t.line_strong)
            .shadow(shadow)
            .overflow_hidden()
            .font_family(theme::SANS)
            .text_color(t.text)
            .flex()
            .flex_col()
            .child(content)
            .child(self.render_footer(&t))
            .with_animation(ElementId::NamedInteger("quick-in".into(), self.shown), motion::arrive(motion::SETTLE), |d, p| {
                d.opacity(p).relative().top(px(-motion::travel::DROP * 2. * (1. - p)))
            });
        // The window is the card plus a margin for its shadow; a press in
        // that margin behaves as the screen beside the panel would.
        div()
            .size_full()
            .p(px(PAD))
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(QuickEvent::Dismiss("a press beside the panel"))))
            .child(panel)
    }
}
