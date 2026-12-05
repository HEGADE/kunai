// The smallest window manager that can move a window, so dragging a window
// can be checked on a virtual display. A bare X server has no manager, and
// moving a window by its own content is a request to the manager
// (_NET_WM_MOVERESIZE), so with nobody to answer it a drag does nothing and
// proves nothing. Linux only; a test tool, not part of the app.
//
//   DISPLAY=:99 cargo run --example xwm
//
// It maps what asks to be mapped, grants what asks to be resized or placed,
// gives a newly mapped window the keyboard, gives the keyboard to a window
// that is clicked, and answers a move request by following the pointer until
// the button comes up. While it moves a window it also holds the keyboard,
// as desktop window managers do (so Escape can cancel a move), which is what
// makes the window being moved briefly lose focus. Nothing else: no frames,
// no stacking policy, no other hints.

#[cfg(target_os = "linux")]
fn main() {
    use x11rb::connection::Connection;
    use x11rb::protocol::Event;
    use x11rb::protocol::xproto::{
        Allow, ButtonIndex, ChangeWindowAttributesAux, ConfigureWindowAux, ConnectionExt as _, EventMask, GrabMode,
        InputFocus, ModMask,
    };

    let (conn, screen) = x11rb::connect(None).expect("connect to the X server");
    let root = conn.setup().roots[screen].root;
    conn.change_window_attributes(
        root,
        &ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY),
    )
    .unwrap()
    .check()
    .expect("another window manager is running");
    let moveresize = conn.intern_atom(false, b"_NET_WM_MOVERESIZE").unwrap().reply().unwrap().atom;
    conn.flush().unwrap();
    eprintln!("xwm: managing");

    // The window being moved: its id, where the pointer started, where the window started.
    let mut moving: Option<(u32, i32, i32, i32, i32)> = None;
    loop {
        let Ok(ev) = conn.wait_for_event() else { break };
        match ev {
            Event::MapRequest(e) => {
                let _ = conn.map_window(e.window);
                let _ = conn.set_input_focus(InputFocus::PARENT, e.window, x11rb::CURRENT_TIME);
                // Click to focus: a press on the window comes to us first,
                // then is handed on to it unchanged.
                let _ = conn.grab_button(
                    false,
                    e.window,
                    EventMask::BUTTON_PRESS,
                    GrabMode::SYNC,
                    GrabMode::ASYNC,
                    0u32,
                    0u32,
                    ButtonIndex::ANY,
                    ModMask::ANY,
                );
            }
            Event::ButtonPress(e) if moving.is_none() => {
                let _ = conn.set_input_focus(InputFocus::PARENT, e.event, x11rb::CURRENT_TIME);
                let _ = conn.allow_events(Allow::REPLAY_POINTER, x11rb::CURRENT_TIME);
                eprintln!("xwm: focus {:#x}", e.event);
            }
            Event::ConfigureRequest(e) => {
                let aux = ConfigureWindowAux::from_configure_request(&e);
                let _ = conn.configure_window(e.window, &aux);
            }
            Event::ClientMessage(e) if e.type_ == moveresize => {
                let d = e.data.as_data32();
                // 8 is _NET_WM_MOVERESIZE_MOVE; resizing is not needed here.
                if d[2] != 8 {
                    continue;
                }
                let Ok(at) = conn.translate_coordinates(e.window, root, 0, 0).unwrap().reply() else { continue };
                moving = Some((e.window, d[0] as i32, d[1] as i32, at.dst_x as i32, at.dst_y as i32));
                let mask = EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
                let _ = conn.grab_pointer(false, root, mask, GrabMode::ASYNC, GrabMode::ASYNC, 0u32, 0u32, x11rb::CURRENT_TIME);
                let _ = conn.grab_keyboard(false, root, x11rb::CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC);
                eprintln!("xwm: move {:#x} from {},{}", e.window, at.dst_x, at.dst_y);
            }
            Event::MotionNotify(e) => {
                if let Some((w, px, py, wx, wy)) = moving {
                    let x = wx + e.root_x as i32 - px;
                    let y = wy + e.root_y as i32 - py;
                    let _ = conn.configure_window(w, &ConfigureWindowAux::new().x(x).y(y));
                }
            }
            Event::ButtonRelease(e) => {
                if let Some((w, px, py, wx, wy)) = moving.take() {
                    let _ = conn.ungrab_pointer(x11rb::CURRENT_TIME);
                    let _ = conn.ungrab_keyboard(x11rb::CURRENT_TIME);
                    eprintln!("xwm: moved {:#x} to {},{}", w, wx + e.root_x as i32 - px, wy + e.root_y as i32 - py);
                }
            }
            _ => {}
        }
        let _ = conn.flush();
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("xwm only runs on Linux (X11)");
}
