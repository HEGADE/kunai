// Where kunai's background part runs from on this Mac, for Settings > App:
// learned by the launch check, and kept up to date by the sheet's own moves.
// Settings shows it and offers the way back (or in) through the sheet, so
// the sheet's footer, "Settings > App > Undo", names a real place.

use super::{View, count_working, on_thread, show};
use crate::local::handover::Kept;
use gpui::{App, AsyncApp, Global};

#[derive(Clone, Debug)]
pub enum RunsFrom {
    /// The app's own server. `kept` is the Terminal install a handover set
    /// aside, while moving back to it is still possible.
    App { kept: Option<Kept> },
    /// The install.sh server, which the app offers to take over.
    Terminal,
    /// The app's server, switched off in Login Items.
    Off,
}

/// None until the launch check has looked, and on a development build or a
/// Mac where kunai is somebody else's to run.
#[derive(Default)]
struct Background(Option<RunsFrom>);

impl Global for Background {}

pub(super) fn set(r: Option<RunsFrom>, cx: &mut App) {
    cx.set_global(Background(r));
    cx.refresh_windows();
}

pub fn runs_from(cx: &App) -> Option<RunsFrom> {
    cx.try_global::<Background>().and_then(|b| b.0.clone())
}

/// Settings > App > Undo: asks first, then moves back to the kept copy.
pub fn confirm_back(cx: &mut App) {
    let Some(RunsFrom::App { kept: Some(kept) }) = runs_from(cx) else { return };
    let Some(paths) = crate::local::paths().filter(|_| std::env::var_os("KUNAI_DESKTOP_SERVER_SHEET").is_none()) else {
        // A preview: the same sheet, with nothing behind it.
        let paths = crate::local::Paths { home: "/Users/me".into(), uid: 501, server_bin: None };
        show(View::ConfirmBack(kept), paths, false, cx);
        return;
    };
    let port = kept.old.port();
    let e = show(View::ConfirmBack(kept), paths, false, cx);
    cx.spawn(async move |cx: &mut AsyncApp| {
        let n = on_thread(move || count_working(port)).await;
        let _ = e.update(cx, |this, cx| {
            this.working = n;
            cx.notify();
        });
    })
    .detach();
}

/// Settings > App, when kunai still runs from the Terminal: the launch
/// check again, which offers the move. Asked for, so it always answers:
/// it used to do nothing at all whenever the look found anything but a
/// Terminal install to offer, which after a failed move read as a button
/// that did not work.
pub fn offer_again(cx: &mut App) {
    if std::env::var_os("KUNAI_DESKTOP_SERVER_SHEET").is_some() {
        return super::preview("offer", cx);
    }
    super::check(true, cx);
}
