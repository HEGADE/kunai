// A window app on Windows, not a console one: without this every launch from
// Explorer opens an empty terminal beside the window.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    kunai_desktop::app::run();
}
