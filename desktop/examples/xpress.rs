// Presses a key combination at the X server itself, the way a keyboard would,
// so the app's global shortcut can be checked on a virtual display that has
// no keyboard. Linux only; a test tool, not part of the app.
//
//   DISPLAY=:99 cargo run --example xpress -- ctrl shift space

#[cfg(target_os = "linux")]
fn main() {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConnectionExt as _, KEY_PRESS_EVENT, KEY_RELEASE_EVENT};
    use x11rb::protocol::xtest::ConnectionExt as _;

    let names: Vec<String> = std::env::args().skip(1).collect();
    let keysym = |name: &str| -> u32 {
        match name {
            "ctrl" => 0xffe3,
            "shift" => 0xffe1,
            "alt" => 0xffe9,
            "super" => 0xffeb,
            "space" => 0x0020,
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
    let pause = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
    for &c in &codes {
        conn.xtest_fake_input(KEY_PRESS_EVENT, c, 0, root, 0, 0, 0).unwrap();
        conn.flush().unwrap();
        pause(30);
    }
    pause(80);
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
