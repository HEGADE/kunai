// Presses a key combination at the X server itself, the way a keyboard would,
// so the app's global shortcut can be checked on a virtual display that has
// no keyboard. Linux only; a test tool, not part of the app.
//
//   DISPLAY=:99 cargo run --example xpress -- ctrl shift space
//
// It also drags, with the real pointer and the real left button, between two
// points on the screen, for checking that a window moves when dragged (with a
// window manager running to move it, such as examples/xwm.rs):
//
//   DISPLAY=:99 cargo run --example xpress -- drag 500 80 800 300
//
// To hold the keys down (a shortcut that acts while held, such as pointing
// at something), name how long first; and the pointer can be put somewhere:
//
//   DISPLAY=:99 cargo run --example xpress -- hold 4000 alt shift space
//   DISPLAY=:99 cargo run --example xpress -- move 420 260
//
// The right-hand modifiers are their own keys (ralt, rctrl, rshift,
// rsuper), for shortcuts that are a modifier alone; a tap is the default
// short press, and a hold names how long:
//
//   DISPLAY=:99 cargo run --example xpress -- ralt
//   DISPLAY=:99 cargo run --example xpress -- hold 600 ralt

#[cfg(target_os = "linux")]
fn main() {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{
        BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ConnectionExt as _, KEY_PRESS_EVENT, KEY_RELEASE_EVENT, MOTION_NOTIFY_EVENT,
    };
    use x11rb::protocol::xtest::ConnectionExt as _;

    let mut names: Vec<String> = std::env::args().skip(1).collect();
    let pause = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
    if names.first().map(String::as_str) == Some("move") {
        let v: Vec<i16> = names[1..].iter().filter_map(|s| s.parse().ok()).collect();
        let [x, y] = v[..] else { panic!("move takes x y") };
        let (conn, screen) = x11rb::connect(None).expect("connect to the X server");
        let root = conn.setup().roots[screen].root;
        conn.xtest_fake_input(MOTION_NOTIFY_EVENT, 0, 0, root, x, y, 0).unwrap();
        conn.get_input_focus().unwrap().reply().unwrap();
        println!("moved to {x},{y}");
        return;
    }
    let mut held = 80;
    if names.first().map(String::as_str) == Some("hold") {
        held = names.get(1).and_then(|v| v.parse().ok()).expect("hold takes milliseconds");
        names.drain(..2);
    }
    if names.first().map(String::as_str) == Some("drag") {
        let v: Vec<i16> = names[1..].iter().filter_map(|s| s.parse().ok()).collect();
        let [x1, y1, x2, y2] = v[..] else { panic!("drag takes x1 y1 x2 y2") };
        let (conn, screen) = x11rb::connect(None).expect("connect to the X server");
        let root = conn.setup().roots[screen].root;
        let to = |x: i16, y: i16| {
            conn.xtest_fake_input(MOTION_NOTIFY_EVENT, 0, 0, root, x, y, 0).unwrap();
            conn.flush().unwrap();
        };
        to(x1, y1);
        pause(120);
        conn.xtest_fake_input(BUTTON_PRESS_EVENT, 1, 0, root, 0, 0, 0).unwrap();
        conn.flush().unwrap();
        pause(120);
        // In steps, as a hand moves, so whatever follows the pointer sees each one.
        for n in 1..=20 {
            let f = n as f32 / 20.;
            to(x1 + ((x2 - x1) as f32 * f) as i16, y1 + ((y2 - y1) as f32 * f) as i16);
            pause(25);
        }
        pause(120);
        conn.xtest_fake_input(BUTTON_RELEASE_EVENT, 1, 0, root, 0, 0, 0).unwrap();
        conn.flush().unwrap();
        conn.get_input_focus().unwrap().reply().unwrap();
        println!("dragged {x1},{y1} to {x2},{y2}");
        return;
    }
    let keysym = |name: &str| -> u32 {
        match name {
            "ctrl" => 0xffe3,
            "shift" => 0xffe1,
            "alt" => 0xffe9,
            "super" => 0xffeb,
            "ralt" => 0xffea,
            "rctrl" => 0xffe4,
            "rshift" => 0xffe2,
            "rsuper" => 0xffec,
            f if f.len() > 1 && f.starts_with('f') && f[1..].parse::<u32>().is_ok_and(|n| (1..=12).contains(&n)) => {
                0xffbe + f[1..].parse::<u32>().unwrap() - 1
            }
            "space" => 0x0020,
            "escape" => 0xff1b,
            "enter" => 0xff0d,
            "down" => 0xff54,
            k if k.len() == 1 => k.chars().next().unwrap() as u32,
            other => panic!("unknown key {other}"),
        }
    };
    let (conn, screen) = x11rb::connect(None).expect("connect to the X server");
    let root = conn.setup().roots[screen].root;
    let setup = conn.setup();
    let (min, max) = (setup.min_keycode, setup.max_keycode);
    let map = conn.get_keyboard_mapping(min, max - min + 1).unwrap().reply().unwrap();
    let per = map.keysyms_per_keycode as usize;
    let code = |sym: u32| -> u8 {
        let i = map.keysyms.iter().position(|&s| s == sym).expect("keysym not on this keyboard");
        min + (i / per) as u8
    };
    let codes: Vec<u8> = names.iter().map(|n| code(keysym(n))).collect();
    // Paced like fingers: a key down, a short gap, the next, then a hold, then
    // release in reverse. A press and release in the same instant is not
    // something a keyboard produces, and some listeners rightly ignore it.
    for &c in &codes {
        conn.xtest_fake_input(KEY_PRESS_EVENT, c, 0, root, 0, 0, 0).unwrap();
        conn.flush().unwrap();
        pause(30);
    }
    pause(held);
    for &c in codes.iter().rev() {
        conn.xtest_fake_input(KEY_RELEASE_EVENT, c, 0, root, 0, 0, 0).unwrap();
        conn.flush().unwrap();
        pause(20);
    }
    conn.get_input_focus().unwrap().reply().unwrap();
    println!("pressed {}", names.join("+"));
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("xpress only runs on Linux (X11)");
}
