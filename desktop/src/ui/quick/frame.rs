// The panel's frame: the card everything sits on, its footer of key hints,
// and moving it about.
//
// The panel is as tall as what it shows. A fixed 620px panel holding one
// session was mostly empty space. The list hugs its rows, an opened session
// gets room for its reply, and the height moves between the two on a spring
// from a fixed top edge, so the search field never jumps.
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

    /// How tall the panel is for what it shows now.
    fn panel_h(&self) -> f32 {
        match self.mode {
            Mode::Detail(_) => DETAIL_H,
            Mode::List => {
                let rows = self.visible().len().clamp(1, MAX_ROWS) as f32;
                // The two hairlines (header and footer) and the card's border.
                HEADER_H + 2. * LIST_PAD + rows * ROW_H + FOOTER_H + 2.
            }
        }
    }

    fn render_footer(&self, t: &Theme) -> AnyElement {
        let p = primary();
        let hints: Vec<AnyElement> = match &self.mode {
            Mode::List => vec![
                hint("\u{2191}\u{2193}", "choose", t).into_any_element(),
                hint("\u{21b5}", "open", t).into_any_element(),
                hint(&format!("{p}\u{21b5}"), "open in kunai", t).into_any_element(),
            ],
            Mode::Detail(_) => {
                let mut v = vec![hint("\u{21b5}", "send", t).into_any_element()];
                if self.focus.as_ref().is_some_and(|f| f.ask.is_some()) {
                    v.push(hint(&format!("{p}Y"), "allow", t).into_any_element());
                    v.push(hint(&format!("{p}N"), "deny", t).into_any_element());
                }
                if self.focus.as_ref().is_some_and(|f| f.state == Some(SessionState::Running)) {
                    v.push(hint(&format!("{p}."), "stop", t).into_any_element());
                }
                v.push(hint(&format!("{p}\u{21b5}"), "open in kunai", t).into_any_element());
                v
            }
        };
        let esc = match self.mode {
            Mode::List => "close",
            Mode::Detail(_) => "back",
        };
        div()
            .flex_none()
            .h(px(FOOTER_H))
            .px(px(16.))
            .flex()
            .items_center()
            .gap(px(16.))
            .bg(rgb(FOOTER_BG))
            // GPUI clips children to a rectangle, so the band rounds its own
            // corners to the card's (14, less the card's 1px border).
            .rounded_b(px(13.))
            .border_t_1()
            .border_color(t.line)
            .text_size(px(11.5))
            .children(hints)
            // Escape sits apart at the far end: it is the way out, not an action.
            .child(div().ml_auto().child(hint("esc", esc, t)))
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
        let height = self.panel_h();
        let top = (f32::from(window.viewport_size().height) / 2. - LIFT).max(PAD);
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
            .on_action(cx.listener(|this, _: &OpenInApp, _, cx| {
                if let Some(id) = this.selected_id() {
                    cx.emit(QuickEvent::OpenInApp(id));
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
            .w(px(PANEL_W))
            .flex_none()
            .bg(t.canvas)
            .rounded(px(14.))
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
            .with_spring("quick-h", gpui::SpringAnimation::new(motion::spring::TOGGLE).to(height), |d, h| d.h(px(h)));
        let panel = div()
            .flex_none()
            .child(panel)
            .with_animation(ElementId::NamedInteger("quick-in".into(), self.shown), motion::arrive(motion::SETTLE), |d, p| {
                d.opacity(p).relative().top(px(-motion::travel::DROP * 2. * (1. - p)))
            });
        // The rest of the window is transparent; a press there behaves as the
        // screen beside the panel would.
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(top))
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(QuickEvent::Dismiss("a press beside the panel"))))
            .child(panel)
    }
}
