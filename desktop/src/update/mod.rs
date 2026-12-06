// The app updates itself: every few minutes it asks its own channel (stable or
// nightly) for the newest build of itself, downloads it, checks it, and puts it
// in place of the running copy, ready the next time it starts. Nothing here
// touches a kunai server's own update (that is still the server's Update
// button), except that the Mac app's bundled server is moved onto the new
// build once it is idle (macserver.rs).
//
//   version.rs   what this build is, and whether it may replace itself
//   release.rs   what the channel offers, read without GitHub's API
//   verify.rs    sha256, and on a Mac the signature and its team
//   install.rs   unpacking, staging next to the app, the swap
//   run.rs       one update start to finish, with no window
//   state.rs     the schedule and what the window shows
//   relaunch.rs  restarting into the new build
//   macserver.rs the bundled server, moved forward after an app update

pub mod install;
pub mod macserver;
pub mod relaunch;
pub mod release;
pub mod run;
pub mod state;
pub mod verify;
pub mod version;

pub use state::{Phase, Updater, check_now, on_activate, restart, start};
pub use version::{CHANNEL, VERSION};

/// `kunai-desktop --self-update`: one update from a terminal, saying what it
/// did. The exit code is 0 when up to date or updated, 1 when it failed, 2
/// when this copy does not update itself.
pub fn cli() -> i32 {
    println!("kunai desktop {VERSION} ({CHANNEL})");
    let t = match run::Target::current() {
        Ok(t) => t,
        Err(why) => {
            println!("does not update itself: {why}");
            return 2;
        }
    };
    install::cleanup(&t.plan);
    match run::check(&t) {
        Err(e) => {
            println!("could not check: {e:#}");
            1
        }
        Ok(run::Found::UpToDate) => {
            println!("up to date");
            0
        }
        Ok(run::Found::NotPublished) => {
            println!("the newest release has no build for this computer yet");
            0
        }
        Ok(run::Found::Newer(l)) => {
            println!("installing {} from {}", l.build, l.tag);
            match run::install(&t, &l) {
                Ok(()) => {
                    println!("installed {} at {}", l.build, t.plan.target().display());
                    0
                }
                Err(e) => {
                    println!("not installed: {e:#}");
                    1
                }
            }
        }
    }
}
