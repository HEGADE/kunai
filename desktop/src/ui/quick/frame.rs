// The panel's frame: the glass card everything sits on, its footer, and
// moving it about.
//
// The panel is a fixed size, filled by its sections rather than sized to
// them: a panel that hugged one session was a thin strip, and one stretched
// around it was an empty box. The footer names, at its far end, what Enter
// and its companions will do to the selected row or the opened session.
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

    /// What the keys will do, named for the selected row or the opened
    /// session. The first is what Enter does.
    fn footer_actions(&self) -> Vec<(String, String)> {
        let p = primary();
        let enter = "\u{21b5}".to_string();
        let in_app = format!("{p}\u{21b5}");
        match &self.mode {
            Mode::Detail(_) => {
                let f = self.focus.as_ref();
                let mut v = Vec::new();
                if f.is_some_and(|f| f.ask.is_some()) {
                    v.push(("Allow".into(), format!("{p}Y")));
                    v.push(("Deny".into(), format!("{p}N")));
                } else {
                    v.push(("Send".into(), enter));
                    if f.is_some_and(|f| f.state == Some(SessionState::Running)) {
                        v.push(("Stop".into(), format!("{p}.")));
                    }
                }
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

    /// The footer: a hairline over a lighter band, the keys at the far end.
    fn render_footer(&self) -> AnyElement {
        let actions = self.footer_actions().into_iter().enumerate().map(|(i, (label, keys))| {
            div()
                .flex()
                .items_center()
                .gap(px(7.))
                .child(
                    div()
                        .when(i == 0, |d| d.font_weight(FontWeight::MEDIUM).text_color(glass::ink()))
                        .child(label),
                )
                .child(glass::kbd(&keys))
        });
        div()
            .flex_none()
            .h(px(FOOTER_H))
            .border_t_1()
            .border_color(glass::hairline())
            .bg(glass::band())
            // The card clips square, so the band rounds its own corners.
            .rounded_b(px(RADIUS - 0.5))
            .px(px(16.))
            .flex()
            .items_center()
            .justify_end()
            .gap(px(16.))
            .text_size(px(13.))
            .text_color(glass::soft())
            .children(actions)
            .into_any_element()
    }
}

impl Render for QuickPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Typing always lands in a field. If focus has gone nowhere (the
        // window was just made, or the system took it and gave it back), it
        // goes to the field the current view types into.
        if window.focused(cx).is_none() {
            self.focus_field(window, cx);
        }
        let content = match self.mode.clone() {
            Mode::List => self.render_list_view(cx),
            Mode::Detail(id) => self.render_detail(&id, cx),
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
        // Opening, what is on the glass settles in; the glass itself is
        // there at once. On a Mac the blur is the window's own and cannot
        // fade or move with the card, so the card holds still with it, and
        // the window being exactly the card leaves no room to move it in.
        let inner = div()
            .size_full()
            .flex()
            .flex_col()
            .child(content)
            .child(self.render_footer())
            .with_animation(ElementId::NamedInteger("quick-in".into(), self.shown), motion::arrive(motion::SETTLE), |d, p| {
                d.opacity(p).relative().top(px(-motion::travel::DROP * (1. - p)))
            });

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
            // Cmd+N denies an ask in a session; in the list, where there is
            // nothing to deny, it starts one, as the Start row says.
            .on_action(cx.listener(|this, _: &Deny, _, cx| {
                if this.mode == Mode::List {
                    return cx.emit(QuickEvent::Action(QuickAction::NewSession));
                }
                this.answer(false, cx)
            }))
            .on_action(cx.listener(|this, _: &StopTurn, _, cx| {
                if let Mode::Detail(id) = &this.mode {
                    cx.emit(QuickEvent::Stop(id.clone()));
                }
            }))
            .relative()
            .size_full()
            .bg(glass::card(self.glass))
            .rounded(px(RADIUS))
            .border(px(0.5))
            .border_color(glass::rim())
            // Where the window has room around the card (not a Mac, whose
            // window is the card and whose shadow is the system's), the card
            // casts its own: a tight one that seats it and a deep soft one
            // that lifts it off whatever is behind.
            .when(PAD > 0., |d| {
                d.shadow(vec![
                    BoxShadow { color: hsla(30. / 360., 0.6, 0.10, 0.10), offset: point(px(0.), px(1.)), blur_radius: px(3.), spread_radius: px(0.), inset: false },
                    BoxShadow { color: hsla(30. / 360., 0.6, 0.08, 0.30), offset: point(px(0.), px(16.)), blur_radius: px(36.), spread_radius: px(-10.), inset: false },
                ])
            })
            .overflow_hidden()
            .font_family(theme::SANS)
            .text_color(glass::ink())
            // The white pixel inside the rim, under everything on the glass.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .rounded(px(RADIUS - 0.5))
                    .border_1()
                    .border_color(glass::highlight()),
            )
            .child(inner);
        // Off a Mac the window is the card plus a margin for its shadow; a
        // press in that margin behaves as the screen beside the panel would.
        div()
            .size_full()
            .p(px(PAD))
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(QuickEvent::Dismiss("a press beside the panel"))))
            .child(panel)
    }
}
