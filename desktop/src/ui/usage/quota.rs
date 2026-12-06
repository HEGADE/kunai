// The Quota card: how full each account's windows are, and when they free up.
//
// It is read in two seconds or it has failed, so it answers two questions and
// shapes itself around them: which account is fullest (said once, in the head)
// and when each one frees up (a short relative time beside every meter).
//
// - One row per account, two slim meters inline. The windows are named once,
//   above the columns, never on every row.
// - Accounts are grouped under the machine they run on, and the machine is a
//   small heading rather than a suffix repeated on every row.
// - A window is named by its LENGTH, not by the slot it arrived in: a ChatGPT
//   plan's single ~30-day window arrives as "weekly" and reads "Monthly".
// - An account with no numbers is one quiet line: two words for its state, the
//   fix beside them, the precise reason on hover. Never the raw error.
// - Clay only where it means something: a window past 75% wears it, past 90%
//   the deeper red. Everything else is the gray ramp.
// - An empty window draws an empty track, and 0.4% is "<1%", not "0%".

use super::{UsageView, card, now_ms};
use crate::api::wire::{Usage, UsageWindow};
use crate::assets::icon;
use crate::theme::{self, Theme};
use crate::ui::brand::{self, Brand};
use crate::ui::conversation::spinner::Spinner;
use crate::ui::tip::tip;
use gpui::{AnyElement, Div, FontWeight, IntoElement, Rgba, SharedString, div, prelude::*, px, rgb, svg};

/// One account's quota on one machine.
#[derive(Clone)]
pub(super) struct Quota {
    pub machine: String,
    pub account: String,
    pub brand: Brand,
    pub usage: Result<Usage, String>,
}

/// The name column, and the parts of a meter, so every row lines up.
const NAME_W: f32 = 196.;
const BAR_W: f32 = 112.;
const PCT_W: f32 = 40.;
const ROW_H: f32 = 34.;
/// The meter's empty track (the sidebar's quota track).
const TRACK: u32 = 0xece8e1;
/// A meter's fill while there is room: a mid gray, quieter than text.
const ROOM: u32 = 0xa39e94;

/// Past this a window wears clay, past `FULL` the deeper red.
const NEAR: f64 = 75.;
const FULL: f64 = 90.;

/// Why an account has no numbers, in the three registers the server sends.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Trouble {
    pub status: String,
    pub fix: String,
    pub detail: String,
}

/// The account's state when it has no windows. A current server classifies it;
/// an older one sent only a sentence, which is read here as best it can be
/// rather than printed whole.
pub(crate) fn trouble_of(u: &Usage) -> Trouble {
    if !u.status.is_empty() {
        let detail = if u.detail.is_empty() { u.unavailable.clone() } else { u.detail.clone() };
        return Trouble { status: u.status.clone(), fix: u.fix.clone(), detail };
    }
    let raw = u.unavailable.trim().to_string();
    let l = raw.to_lowercase();
    let out = ["sign in again", "could not be refreshed", "has expired", "no longer valid", "not signed in", "logged out"];
    if out.iter().any(|s| l.contains(s)) {
        let fix = if l.contains("grok") {
            "sign in to Grok again from Providers"
        } else if l.contains("codex") {
            "sign in to Codex again from Providers"
        } else {
            "sign in again from Accounts"
        };
        // The cause only: the tail ("-- sign in again to Grok ...") is
        // what the fix already says.
        let detail = raw.split(" -- ").next().unwrap_or(&raw).to_string();
        return Trouble { status: "Signed out".into(), fix: fix.into(), detail };
    }
    if l.contains("no usage in cli output") {
        // An older server's parser phrase. It was a signed-out account every
        // time it was looked into, but that is a guess, so it is not claimed.
        return Trouble {
            status: "Not read".into(),
            fix: String::new(),
            detail: "That machine's kunai could not read the account's /usage. Updating it will say why.".into(),
        };
    }
    if l.contains("publishes no") || l.contains("not available for this provider") {
        return Trouble { status: "No quota published".into(), fix: String::new(), detail: raw };
    }
    Trouble { status: "Unavailable".into(), fix: String::new(), detail: if raw.is_empty() { "no quota reported".into() } else { raw } }
}

/// "41%", but never a claim the number does not make: a sliver is "<1%" and
/// 99.6% is "99%", because "100%" means the wall.
pub(crate) fn pct_label(p: f64) -> String {
    let p = p.clamp(0., 100.);
    if p <= 0. {
        "0%".into()
    } else if p < 1. {
        "<1%".into()
    } else if p < 100. && p >= 99. {
        "99%".into()
    } else {
        format!("{}%", p.round() as i64)
    }
}

/// What a window is called, from how long it is. `long` is the slot it came
/// in (the server's `weekly`), used only when an older server sent no length.
pub(crate) fn window_name(w: &UsageWindow, long: bool, now: i64) -> String {
    let secs = w.window_secs;
    if secs <= 0 {
        // An older server: the slot, unless the reset says otherwise (a reset
        // more than eight days out is not a week).
        if !long {
            return "5-hour".into();
        }
        return if w.resets_at - now > 8 * 86400 { "Monthly".into() } else { "Weekly".into() };
    }
    let (h, d) = (secs as f64 / 3600., secs as f64 / 86400.);
    if h <= 36. {
        format!("{}-hour", h.round() as i64)
    } else if (6.0..=8.0).contains(&d) {
        "Weekly".into()
    } else if (27.0..=32.0).contains(&d) {
        "Monthly".into()
    } else {
        format!("{}-day", d.round() as i64)
    }
}

/// "4h 48m", "5d 15h", "12m" until a unix-seconds instant; empty once past.
pub(super) fn left(at: i64, now: i64) -> String {
    let s = at - now;
    if s <= 0 {
        return String::new();
    }
    let (d, h, m) = (s / 86400, s % 86400 / 3600, s % 3600 / 60);
    if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{}m", m.max(1))
    }
}

/// "Sat Dec 6, 04:00", the reset as a time of day, for the hover.
fn when(at: i64) -> String {
    jiff::Timestamp::from_second(at)
        .map(|ts| ts.to_zoned(jiff::tz::TimeZone::system()).strftime("%a %b %-d, %H:%M").to_string())
        .unwrap_or_default()
}

fn fill(p: f64) -> Rgba {
    let t = theme::calm();
    if p >= FULL {
        t.del
    } else if p >= NEAR {
        t.accent
    } else {
        rgb(ROOM)
    }
}

/// The number's colour: the meter's warning colour once it has one.
fn ink(p: f64, t: &Theme) -> Rgba {
    if p >= NEAR { fill(p) } else { t.text }
}

/// The two windows of an account, short first, with the slot each came in.
fn windows(u: &Usage) -> [(Option<&UsageWindow>, bool); 2] {
    [(u.session.as_ref(), false), (u.weekly.as_ref(), true)]
}

fn has_windows(q: &Quota) -> bool {
    matches!(&q.usage, Ok(u) if u.session.is_some() || u.weekly.is_some())
}

/// The fullest window anywhere on the card: the one that stops somebody
/// first. Ties go to the sooner reset.
pub(super) fn fullest(quotas: &[Quota]) -> Option<(&Quota, &UsageWindow, bool)> {
    let mut best: Option<(&Quota, &UsageWindow, bool)> = None;
    for q in quotas {
        let Ok(u) = &q.usage else { continue };
        for (w, long) in windows(u) {
            let Some(w) = w else { continue };
            let better = match best {
                None => true,
                Some((_, b, _)) => w.percent > b.percent || (w.percent == b.percent && w.resets_at > 0 && (b.resets_at == 0 || w.resets_at < b.resets_at)),
            };
            if better {
                best = Some((q, w, long));
            }
        }
    }
    best
}

/// The machines in the order they are shown (this one first), each with its
/// accounts: the ones with numbers first, the quiet lines after.
pub(super) fn groups(quotas: &[Quota]) -> Vec<(String, Vec<&Quota>)> {
    let mut out: Vec<(String, Vec<&Quota>)> = Vec::new();
    for q in quotas {
        match out.iter_mut().find(|(m, _)| *m == q.machine) {
            Some((_, rows)) => rows.push(q),
            None => out.push((q.machine.clone(), vec![q])),
        }
    }
    out.sort_by_key(|(m, _)| m != "this machine");
    for (_, rows) in out.iter_mut() {
        rows.sort_by_key(|q| !has_windows(q));
    }
    out
}

impl UsageView {
    /// The quota windows, the other half of the question: the numbers below
    /// say what was spent, these say whether you can keep going.
    pub(super) fn quota_card(&self, t: &Theme) -> impl IntoElement {
        let now = now_ms() / 1000;
        let groups = groups(&self.quotas);
        let many = groups.len() > 1;
        let mut body = div().flex().flex_col();
        if self.quotas.is_empty() {
            body = body.child(
                div()
                    .h(px(ROW_H))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.5))
                    .text_color(t.text3)
                    .child(Spinner::new("quota-loading", t.line, t.text3))
                    .child("Asking each account\u{2026}"),
            );
        }
        for (gi, (machine, rows)) in groups.iter().enumerate() {
            body = body.child(group_head(many.then_some(machine.as_str()), gi > 0, t));
            for (ri, q) in rows.iter().enumerate() {
                body = body.child(row(&format!("q{gi}-{ri}"), q, now, t));
            }
        }
        card(t).pb(px(10.)).child(head(&self.quotas, many, now, t)).child(body)
    }
}

/// "Quota", and on the right the one line worth reading first: who is
/// fullest, how full, and when it frees up.
fn head(quotas: &[Quota], many: bool, now: i64, t: &Theme) -> impl IntoElement {
    let mut summary = div().flex().items_baseline().gap(px(5.)).whitespace_nowrap().text_size(px(12.)).text_color(t.text3);
    match fullest(quotas) {
        Some((q, w, long)) if w.percent >= 1. => {
            let name = window_name(w, long, now);
            summary = summary
                .child("Fullest")
                .child(div().text_color(t.text).font_weight(FontWeight::MEDIUM).child(q.account.clone()))
                .when(many, |d| d.child(format!("on {}", q.machine)))
                .child(div().font_family(theme::MONO).text_color(ink(w.percent, t)).child(pct_label(w.percent)))
                .child(format!("of its {} window", name.to_lowercase()));
            let back = left(w.resets_at, now);
            if !back.is_empty() {
                summary = summary.child("\u{b7} frees in").child(div().font_family(theme::MONO).text_color(t.text2).child(back));
            }
        }
        Some(_) => summary = summary.child("Every account has room"),
        None => {}
    }
    let out = quotas.iter().filter(|q| matches!(&q.usage, Ok(u) if !has_windows(q) && trouble_of(u).status == "Signed out")).count();
    if out > 0 {
        summary = summary.child(format!("\u{b7} {out} signed out"));
    }
    div()
        .flex()
        .items_baseline()
        .gap(px(10.))
        .mb(px(6.))
        .child(div().flex_1().min_w_0().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.text2).child("Quota"))
        .child(summary)
}

/// A machine's heading. The first one also names the two columns, so the
/// windows are named once on the card rather than on every row; a later
/// machine sits under a hairline and lines up with the same columns.
fn group_head(machine: Option<&str>, rule: bool, t: &Theme) -> impl IntoElement {
    let first = !rule;
    let label = |s: &'static str| div().flex_1().min_w_0().text_size(px(11.)).text_color(t.text3).when(first, |d| d.child(s));
    div()
        .flex()
        .items_end()
        .h(px(26.))
        .pb(px(3.))
        .when(rule, |d| d.mt(px(6.)).border_t_1().border_color(t.line))
        .child(
            div()
                .w(px(NAME_W))
                .flex_none()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text3)
                .children(machine.map(|m| m.to_string())),
        )
        .child(label("5-hour"))
        .child(label("Weekly"))
}

/// One account: its mark and name, then two meters or one quiet line.
fn row(id: &str, q: &Quota, now: i64, t: &Theme) -> AnyElement {
    let ok = has_windows(q);
    let name = div()
        .w(px(NAME_W))
        .flex_none()
        .min_w_0()
        .pr(px(12.))
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().flex_none().when(!ok, |d| d.opacity(0.45)).child(brand::mark(q.brand, 14.)))
        .child(
            div()
                .min_w_0()
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .text_size(px(13.))
                .when(ok, |d| d.font_weight(FontWeight::MEDIUM))
                .when(!ok, |d| d.text_color(t.text2))
                .child(q.account.clone()),
        );
    let line = div().h(px(ROW_H)).flex().items_center().child(name);
    match &q.usage {
        Ok(u) if ok => {
            // The fuller window is the one that binds, so its number leads.
            let lead = windows(u).iter().filter_map(|(w, _)| *w).map(|w| w.percent).fold(f64::MIN, f64::max);
            let mut line = line;
            for (i, (w, long)) in windows(u).into_iter().enumerate() {
                line = line.child(meter(&format!("{id}-{i}"), w, long, lead, now, t));
            }
            line.into_any_element()
        }
        Ok(u) => line.child(quiet(id, &trouble_of(u), t)).into_any_element(),
        Err(e) => {
            let tr = Trouble { status: "No answer".into(), fix: String::new(), detail: e.clone() };
            line.child(quiet(id, &tr, t)).into_any_element()
        }
    }
}

/// One window: a slim bar, the number, and when it frees up. `lead` is the
/// fuller of the row's two, which gets the weight.
fn meter(id: &str, w: Option<&UsageWindow>, long: bool, lead: f64, now: i64, t: &Theme) -> AnyElement {
    let cell = div().id(SharedString::from(id.to_string())).flex_1().min_w_0().flex().items_center().gap(px(10.));
    let Some(w) = w else {
        // This plan has no window of this length: a short rule, not a 0%.
        let note: SharedString = if long { "No long window on this plan".into() } else { "No short window on this plan".into() };
        return cell
            .child(div().w(px(BAR_W)).flex().child(div().w(px(10.)).h(px(1.)).bg(t.line_strong)))
            .tooltip(move |_, cx| tip(note.clone(), None, cx))
            .into_any_element();
    };
    let p = w.percent.clamp(0., 100.);
    let name = window_name(w, long, now);
    let column = if long { "Weekly" } else { "5-hour" };
    let back = left(w.resets_at, now);
    // When it frees up. An unused window has no reset because nothing has
    // started its clock, which is not the same as not knowing it.
    let reset: Div = if w.resets_at > 0 && back.is_empty() {
        div().text_color(t.text3).child("resetting")
    } else if w.resets_at > 0 {
        div().font_family(theme::MONO).text_size(px(11.5)).text_color(t.text3).child(back.clone())
    } else if p > 0. {
        div().text_color(t.text3).child("reset unknown")
    } else {
        div().text_color(t.text3).child("not started")
    };
    let title: SharedString = format!("{} of the {} window used", pct_label(p), name.to_lowercase()).into();
    let note: SharedString = if w.resets_at > 0 {
        format!("Resets {}", when(w.resets_at)).into()
    } else if p > 0. {
        "The CLI gave no reset time".into()
    } else {
        "Nothing used yet, so its clock has not started".into()
    };
    let lead_here = p >= lead && p > 0.;
    cell.child(bar(p))
        .child(
            div()
                .w(px(PCT_W))
                .flex_none()
                .text_right()
                .font_family(theme::MONO)
                .text_size(px(12.5))
                .text_color(if lead_here || p >= NEAR { ink(p, t) } else { t.text2 })
                .when(lead_here, |d| d.font_weight(FontWeight::MEDIUM))
                .child(pct_label(p)),
        )
        .child(
            div()
                .min_w_0()
                .flex()
                .items_baseline()
                .gap(px(5.))
                .whitespace_nowrap()
                .overflow_hidden()
                .text_size(px(11.5))
                // Named only when it is not what the column says.
                .when(name != column, |d| d.child(div().text_color(t.text2).child(name.clone())))
                .child(reset),
        )
        .tooltip(move |_, cx| tip(title.clone(), Some(note.clone()), cx))
        .into_any_element()
}

/// A slim meter. Nothing used draws nothing; anything used draws at least a
/// sliver, so 1% is visibly not 0%.
fn bar(p: f64) -> Div {
    div()
        .w(px(BAR_W))
        .h(px(5.))
        .flex_none()
        .rounded(px(3.))
        .bg(rgb(TRACK))
        .when(p > 0., |d| {
            d.child(crate::ui::motion::fill("quota-fill", div().h_full().rounded(px(3.)).bg(fill(p)), ((p / 100.) as f32).max(0.03)))
        })
}

/// An account with no numbers: its state in two words, the fix beside it,
/// and the precise reason on hover.
fn quiet(id: &str, tr: &Trouble, t: &Theme) -> AnyElement {
    let title: SharedString = if tr.fix.is_empty() { tr.status.clone().into() } else { format!("{}: {}", tr.status, tr.fix).into() };
    let note: Option<SharedString> = (!tr.detail.is_empty()).then(|| tr.detail.clone().into());
    let has_note = note.is_some();
    div()
        .id(SharedString::from(format!("{id}-why")))
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(6.))
        .whitespace_nowrap()
        .overflow_hidden()
        .text_size(px(12.5))
        .child(div().flex_none().text_color(t.text2).child(tr.status.clone()))
        .when(!tr.fix.is_empty(), |d| {
            d.child(div().flex_none().text_color(t.text3).child("\u{b7}"))
                .child(div().min_w_0().overflow_hidden().text_ellipsis().text_color(t.text3).child(tr.fix.clone()))
        })
        .when(has_note, |d| d.child(svg().path(icon("info")).size(px(13.)).flex_none().text_color(t.text3)))
        .tooltip(move |_, cx| tip(title.clone(), note.clone(), cx))
        .into_any_element()
}

/// Every state the card can show, for the reference screen: two machines, a
/// near-full account, a signed-out one, an unused window, a missing reset, a
/// 30-day plan and a dead provider login.
pub(super) fn fixture(now: i64) -> Vec<Quota> {
    let w = |percent: f64, resets_in: i64, secs: i64| UsageWindow { percent, resets_at: if resets_in > 0 { now + resets_in } else { 0 }, window_secs: secs };
    let (h5, d7) = (5 * 3600, 7 * 86400);
    type Answer = Result<Usage, String>;
    let ok = |session: Option<UsageWindow>, weekly: Option<UsageWindow>| -> Answer { Ok(Usage { session, weekly, ..Default::default() }) };
    let signed_out = |fix: &str, detail: &str| -> Answer {
        Ok(Usage { status: "Signed out".into(), fix: fix.into(), detail: detail.into(), ..Default::default() })
    };
    let q = |machine: &str, account: &str, brand: Brand, usage: Answer| Quota { machine: machine.into(), account: account.into(), brand, usage };
    vec![
        q("this machine", "Claude", Brand::Claude, ok(Some(w(5., 2 * 3600 + 600, h5)), Some(w(6., 5 * 86400 + 7200, d7)))),
        q("this machine", "work", Brand::Claude, signed_out("sign in again from Accounts", "the CLI reports this account is not signed in")),
        q("linux", "Claude", Brand::Claude, signed_out("sign in again from Accounts", "the CLI reports this account is not signed in")),
        q("linux", "work", Brand::Claude, ok(Some(w(65., 3600 + 720, h5)), Some(w(48., 5 * 86400 + 15 * 3600, d7)))),
        q("linux", "personal", Brand::Claude, ok(Some(w(0., 0, h5)), Some(w(92., 86400 + 16 * 3600, d7)))),
        q("linux", "team", Brand::Claude, ok(Some(w(3., 0, h5)), Some(w(78., 4 * 86400 + 9 * 3600, d7)))),
        q(
            "linux",
            "Grok",
            Brand::Xai,
            signed_out(
                "sign in to Grok again from Providers",
                "grok login could not be refreshed (Invalid or unknown refresh token)",
            ),
        ),
        q("linux", "Codex", Brand::OpenAi, ok(None, Some(w(0.4, 29 * 86400 + 23 * 3600, 30 * 86400)))),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_never_overclaims() {
        assert_eq!(pct_label(0.), "0%");
        assert_eq!(pct_label(0.4), "<1%");
        assert_eq!(pct_label(41.5), "42%");
        assert_eq!(pct_label(99.6), "99%");
        assert_eq!(pct_label(100.), "100%");
        assert_eq!(pct_label(140.), "100%");
    }

    #[test]
    fn a_window_is_named_by_its_length() {
        let now = 1_000_000;
        let w = |secs, resets_in| UsageWindow { percent: 1., resets_at: now + resets_in, window_secs: secs };
        assert_eq!(window_name(&w(5 * 3600, 3600), false, now), "5-hour");
        assert_eq!(window_name(&w(24 * 3600, 3600), false, now), "24-hour");
        assert_eq!(window_name(&w(7 * 86400, 3600), true, now), "Weekly");
        assert_eq!(window_name(&w(30 * 86400, 3600), true, now), "Monthly");
        assert_eq!(window_name(&w(14 * 86400, 3600), true, now), "14-day");
        // An older server sends no length: a reset a month out is not a week.
        assert_eq!(window_name(&w(0, 29 * 86400), true, now), "Monthly");
        assert_eq!(window_name(&w(0, 5 * 86400), true, now), "Weekly");
        assert_eq!(window_name(&w(0, 3600), false, now), "5-hour");
    }

    #[test]
    fn an_older_servers_sentence_is_read_not_printed() {
        let old = |s: &str| trouble_of(&Usage { unavailable: s.into(), ..Default::default() });
        let g = old("grok login could not be refreshed (Invalid or unknown refresh token) -- run `grok` on this machine to sign in again");
        assert_eq!(g.status, "Signed out");
        assert!(g.fix.contains("Grok"));
        assert!(g.detail.contains("Invalid or unknown refresh token"));
        let p = old("no usage in CLI output");
        assert_ne!(p.status, "no usage in CLI output");
        assert!(!p.detail.contains("CLI output"));
        // A current server's classification is taken as given.
        let cur = trouble_of(&Usage { status: "API key".into(), unavailable: "billed per token".into(), ..Default::default() });
        assert_eq!(cur, Trouble { status: "API key".into(), fix: String::new(), detail: "billed per token".into() });
    }

    #[test]
    fn the_fullest_window_leads_and_this_machine_comes_first() {
        let qs = fixture(1_000_000);
        let (q, w, _) = fullest(&qs).unwrap();
        assert_eq!((q.account.as_str(), q.machine.as_str(), w.percent), ("personal", "linux", 92.));
        let g = groups(&qs);
        assert_eq!(g[0].0, "this machine");
        // Within a machine, the accounts with numbers come before the quiet lines.
        let linux: Vec<&str> = g[1].1.iter().map(|q| q.account.as_str()).collect();
        assert_eq!(linux, ["work", "personal", "team", "Codex", "Claude", "Grok"]);
    }

    #[test]
    fn left_is_short() {
        assert_eq!(left(1000 + 4 * 3600 + 48 * 60, 1000), "4h 48m");
        assert_eq!(left(1000 + 5 * 86400 + 15 * 3600, 1000), "5d 15h");
        assert_eq!(left(1000 + 30, 1000), "1m");
        assert_eq!(left(900, 1000), "");
    }
}
