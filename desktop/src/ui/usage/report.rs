// What the work cost, sliced for the screen. A port of web/src/lib/usage.ts,
// and pure for the same reason that file is: the arithmetic is the part that
// can be quietly wrong, and a pure function can be tested without a window.
//
// The server sends the WHOLE history once; everything here slices it, so
// switching between 7, 30 and 90 days is instant and costs no round trip.

use crate::api::usage::{DayStat, ModelStat, UsageReport};
use jiff::civil::Date;
use std::collections::BTreeMap;

pub const PERIODS: [i64; 3] = [7, 30, 90];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Metric {
    Cost,
    Tokens,
}

/// Tokens the model actually processed, cached or not.
pub fn total_tokens(m: &ModelStat) -> f64 {
    m.input + m.w5 + m.w1 + m.r + m.out
}

/// All cache writes, whatever their TTL.
pub fn cache_write(m: &ModelStat) -> f64 {
    m.w5 + m.w1
}

fn empty(model: &str, agent: &str) -> ModelStat {
    ModelStat { model: model.into(), agent: agent.into(), priced: true, ..Default::default() }
}

fn add(into: &mut ModelStat, from: &ModelStat) {
    into.cost += from.cost;
    into.savings += from.savings;
    into.input += from.input;
    into.w5 += from.w5;
    into.w1 += from.w1;
    into.r += from.r;
    into.out += from.out;
    into.n += from.n;
    // Unpriced is contagious on purpose: a bucket holding even one unpriced
    // model has a cost that is a floor, not a total, and rolling it up as
    // fully priced would launder that.
    if !from.priced {
        into.priced = false;
    }
}

pub fn day_key(d: Date) -> String {
    format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day())
}

fn back(d: Date, days: i64) -> Date {
    d.checked_sub(jiff::Span::new().days(days)).unwrap_or(d)
}

/// Today in the machine's own time zone.
pub fn today() -> Date {
    jiff::Zoned::now().date()
}

/// The last `days` calendar days ending at `today`, oldest first, with a row
/// for every day including the ones nothing happened on. A chart with gaps
/// silently compresses time and makes an idle week look like a busy one.
pub fn window(report: Option<&UsageReport>, days: i64, today: Date) -> Vec<DayStat> {
    let by_day: BTreeMap<&str, &DayStat> =
        report.map(|r| r.days.iter().map(|d| (d.day.as_str(), d)).collect()).unwrap_or_default();
    (0..days)
        .rev()
        .map(|i| {
            let key = day_key(back(today, i));
            by_day.get(key.as_str()).map(|d| (*d).clone()).unwrap_or(DayStat { day: key, models: Vec::new() })
        })
        .collect()
}

fn by_cost(mut v: Vec<ModelStat>) -> Vec<ModelStat> {
    v.sort_by(|a, b| {
        b.cost.partial_cmp(&a.cost).unwrap_or(std::cmp::Ordering::Equal).then(
            total_tokens(b).partial_cmp(&total_tokens(a)).unwrap_or(std::cmp::Ordering::Equal),
        )
    });
    v
}

/// One row per model, biggest spender first.
pub fn by_model(days: &[DayStat]) -> Vec<ModelStat> {
    let mut acc: Vec<ModelStat> = Vec::new();
    for d in days {
        for m in &d.models {
            match acc.iter_mut().find(|x| x.model == m.model) {
                Some(cur) => add(cur, m),
                None => {
                    let mut cur = empty(&m.model, &m.agent);
                    add(&mut cur, m);
                    acc.push(cur);
                }
            }
        }
    }
    by_cost(acc)
}

/// One row per agent family (Claude / Codex / Grok), in the FIXED agent
/// order, never by size (see palette.rs). `model` holds the agent's name.
pub fn by_agent(days: &[DayStat]) -> Vec<ModelStat> {
    let mut acc: Vec<ModelStat> = Vec::new();
    for d in days {
        for m in &d.models {
            match acc.iter_mut().find(|x| x.agent == m.agent) {
                Some(cur) => add(cur, m),
                None => {
                    let mut cur = empty(&m.agent, &m.agent);
                    add(&mut cur, m);
                    acc.push(cur);
                }
            }
        }
    }
    acc.sort_by_key(|a| super::palette::agent_rank(&a.agent));
    acc
}

/// Fold several machines' reports into one. Each machine scans only its own
/// transcripts, so summing is correct unless `~/.claude` is synced between
/// them; the Machine breakdown is where that would show. A report that could
/// not be fetched is simply absent here, and the CALLER must say so: a fleet
/// total missing a machine is a floor, not a total.
pub fn merge(reports: &[&UsageReport]) -> UsageReport {
    let mut by_day: BTreeMap<String, Vec<ModelStat>> = BTreeMap::new();
    for r in reports {
        for d in &r.days {
            let bucket = by_day.entry(d.day.clone()).or_default();
            for m in &d.models {
                match bucket.iter_mut().find(|x| x.model == m.model) {
                    Some(cur) => add(cur, m),
                    None => {
                        let mut cur = empty(&m.model, &m.agent);
                        add(&mut cur, m);
                        bucket.push(cur);
                    }
                }
            }
        }
    }
    let days: Vec<DayStat> = by_day.into_iter().map(|(day, models)| DayStat { day, models }).collect();
    UsageReport {
        models: by_model(&days),
        days,
        files: reports.iter().map(|r| r.files).sum(),
        scanned_at: reports.iter().map(|r| r.scanned_at).max().unwrap_or(0),
        // Any machine still scanning means the total is still growing.
        scanning: reports.iter().any(|r| r.scanning),
    }
}

/// One total for the window.
pub fn totals(days: &[DayStat]) -> ModelStat {
    let mut t = empty("", "");
    for d in days {
        for m in &d.models {
            add(&mut t, m);
        }
    }
    t
}

/// What fraction of the window's tokens could be priced.
pub fn priced_share(days: &[DayStat]) -> f64 {
    let (mut priced, mut all) = (0.0, 0.0);
    for d in days {
        for m in &d.models {
            let t = total_tokens(m);
            all += t;
            if m.priced {
                priced += t;
            }
        }
    }
    if all == 0.0 { 1.0 } else { priced / all }
}

pub fn value_of(m: &ModelStat, metric: Metric) -> f64 {
    match metric {
        Metric::Cost => m.cost,
        Metric::Tokens => total_tokens(m),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DayStack {
    pub day: String,
    pub total: f64,
    /// Only the agents that worked that day, in the fixed agent order, so a
    /// segment never moves between columns.
    pub parts: Vec<(String, f64)>,
}

/// The daily chart: one column per day, split by agent.
pub fn stack(days: &[DayStat], metric: Metric) -> Vec<DayStack> {
    days.iter()
        .map(|d| {
            let mut parts: Vec<(String, f64)> = Vec::new();
            for m in &d.models {
                let v = value_of(m, metric);
                match parts.iter_mut().find(|p| p.0 == m.agent) {
                    Some(p) => p.1 += v,
                    None => parts.push((m.agent.clone(), v)),
                }
            }
            parts.retain(|p| p.1 > 0.0);
            parts.sort_by_key(|p| super::palette::agent_rank(&p.0));
            DayStack { day: d.day.clone(), total: parts.iter().map(|p| p.1).sum(), parts }
        })
        .collect()
}

/// The window immediately before the one on screen, same length.
pub fn prior_window(report: Option<&UsageReport>, days: i64, today: Date) -> Vec<DayStat> {
    window(report, days, back(today, days))
}

/// The top of the chart's scale: the peak rounded up to a number a person
/// would have chosen, on a fine ladder so the tallest bar is not half air.
pub fn nice_max(peak: f64) -> f64 {
    if !(peak > 0.0) {
        return 1.0;
    }
    let mag = 10f64.powf(peak.log10().floor());
    let n = peak / mag;
    let steps = [1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0];
    steps.iter().find(|s| n <= **s + 1e-12).copied().unwrap_or(10.0) * mag
}

/// Relative change, or None on a zero baseline: "first activity in this
/// window" is a different statement from "up 100%".
pub fn delta_pct(now: f64, before: f64) -> Option<f64> {
    if before <= 0.0 { None } else { Some((now - before) / before) }
}

/// "+24%" / "-8%" / "155x" / "no change". Past a ten-fold rise a percentage
/// stops being read, so it becomes a multiplier.
pub fn signed_pct(f: f64) -> String {
    let p = f * 100.0;
    if p.abs() < 0.5 {
        return "no change".into();
    }
    if f >= 10.0 {
        let x = 1.0 + f;
        return if x >= 100.0 { format!("{x:.0}x") } else { format!("{x:.1}x") };
    }
    let s = if p.abs() >= 10.0 { format!("{:.0}", p.abs()) } else { format!("{:.1}", p.abs()) };
    format!("{}{s}%", if p > 0.0 { "+" } else { "-" })
}

/// The earliest day the report has anything for.
pub fn first_day(report: Option<&UsageReport>) -> Option<String> {
    report?.days.iter().map(|d| d.day.clone()).min()
}

/// Whether comparing against the preceding period is honest. It is not when
/// the records do not reach back that far: a window straddling the day kunai
/// started recording is compared against a period that is empty because
/// nothing was WRITTEN then, which once reported a 155-fold rise on a machine
/// whose habits had not changed. Withheld rather than qualified.
pub fn comparable(report: Option<&UsageReport>, days: i64, today: Date) -> bool {
    let Some(first) = first_day(report) else { return false };
    let prior = prior_window(report, days, today);
    prior.first().is_some_and(|p| first <= p.day)
}

fn thousands(n: f64) -> String {
    let s = format!("{:.0}", n.abs());
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0.0 { format!("-{out}") } else { out }
}

/// Money legible at any magnitude: $0.04 and $12,500 on one screen.
pub fn money(n: f64) -> String {
    if !n.is_finite() {
        return "$0".into();
    }
    let abs = n.abs();
    if abs >= 1000.0 {
        return format!("${}", thousands(n));
    }
    if abs >= 1.0 {
        return format!("${n:.2}");
    }
    if abs == 0.0 {
        return "$0".into();
    }
    if abs >= 0.01 { format!("${n:.2}") } else { format!("${n:.4}") }
}

/// A bucket's cost as it may honestly be printed. A bucket holding an
/// unpriced model has a cost that is a FLOOR, so it carries a "+"; one with
/// nothing priced at all is "not priced", never "$0" (which would read as
/// free). The web printed "not priced" for the whole Claude family the moment
/// one Claude model lacked a rate, hiding thousands of priced dollars behind
/// a single unpriced haiku.
pub fn cost_label(m: &ModelStat) -> String {
    if m.priced {
        money(m.cost)
    } else if m.cost > 0.0 {
        format!("{}+", money(m.cost))
    } else {
        "not priced".into()
    }
}

/// The chart's ruler: round marks in one notation.
pub fn tick(v: f64, metric: Metric) -> String {
    match metric {
        Metric::Tokens => compact(v),
        Metric::Cost if v >= 1.0 => format!("${}", thousands(v.round())),
        Metric::Cost => money(v),
    }
}

/// 130M, 10.6B, 4K.
pub fn compact(n: f64) -> String {
    let abs = n.abs();
    if abs >= 1e9 {
        return if abs >= 1e10 { format!("{:.1}B", n / 1e9) } else { format!("{:.2}B", n / 1e9) };
    }
    if abs >= 1e6 {
        return if abs >= 1e7 { format!("{:.0}M", n / 1e6) } else { format!("{:.1}M", n / 1e6) };
    }
    if abs >= 1e3 {
        return format!("{:.0}K", n / 1e3);
    }
    format!("{}", n.round() as i64)
}

/// A share, clamped at BOTH ends: 99.93% printed as "100%" beside its own
/// complement as "<0.1%" claims exactly the completeness being audited.
pub fn percent(f: f64) -> String {
    let p = f * 100.0;
    if p == 0.0 {
        return "0%".into();
    }
    if p > 0.0 && p < 0.1 {
        return "<0.1%".into();
    }
    if p < 100.0 && p > 99.9 {
        return ">99.9%".into();
    }
    if p >= 10.0 { format!("{p:.0}%") } else { format!("{p:.1}%") }
}

/// "Jul 14".
pub fn day_label(day: &str) -> String {
    match day.parse::<Date>() {
        Ok(d) => d.strftime("%b %-d").to_string(),
        Err(_) => day.to_string(),
    }
}

/// The sentence naming the machines a fleet total is missing, or None when
/// none is. Each is (name, runs an older kunai): one that answered with a page
/// or a 404 is not unreachable, it predates the route, and saying "did not
/// answer" about it sends somebody chasing a network fault on a machine that
/// only needs updating.
pub fn missing_note(missing: &[(&str, bool)]) -> Option<String> {
    let silent: Vec<&str> = missing.iter().filter(|m| !m.1).map(|m| m.0).collect();
    let older: Vec<&str> = missing.iter().filter(|m| m.1).map(|m| m.0).collect();
    let older_clause = |v: &[&str]| format!("{} {} an older kunai", v.join(", "), if v.len() == 1 { "runs" } else { "run" });
    let (what, update) = match (silent.is_empty(), older.is_empty()) {
        (true, true) => return None,
        (false, true) => (format!("{} did not answer", silent.join(", ")), ""),
        (true, false) => (older_clause(&older), if older.len() == 1 { " Update it in Settings." } else { " Update them in Settings." }),
        (false, false) => (format!("{} did not answer and {}", silent.join(", "), older_clause(&older)), " Update in Settings."),
    };
    let who = if missing.len() == 1 { "it" } else { "they" };
    Some(format!("{what}, so nothing {who} ran is counted below.{update} These totals are a floor."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_machine_is_named_for_why_it_is_missing() {
        assert_eq!(missing_note(&[]), None);
        assert_eq!(
            missing_note(&[("ubuntu", false)]).unwrap(),
            "ubuntu did not answer, so nothing it ran is counted below. These totals are a floor."
        );
        assert_eq!(
            missing_note(&[("linux", true)]).unwrap(),
            "linux runs an older kunai, so nothing it ran is counted below. Update it in Settings. These totals are a floor."
        );
        assert_eq!(
            missing_note(&[("ubuntu", false), ("linux", true)]).unwrap(),
            "ubuntu did not answer and linux runs an older kunai, so nothing they ran is counted below. Update in Settings. These totals are a floor."
        );
    }

    fn m(model: &str, agent: &str, priced: bool, cost: f64, tokens: f64) -> ModelStat {
        ModelStat { model: model.into(), agent: agent.into(), priced, cost, input: tokens, n: 1.0, ..Default::default() }
    }

    fn report(days: &[(&str, Vec<ModelStat>)]) -> UsageReport {
        UsageReport { days: days.iter().map(|(d, ms)| DayStat { day: d.to_string(), models: ms.clone() }).collect(), ..Default::default() }
    }

    fn date(s: &str) -> Date {
        s.parse().unwrap()
    }

    #[test]
    fn percent_clamps_both_ends() {
        assert_eq!(percent(0.0), "0%");
        assert_eq!(percent(0.0004), "<0.1%");
        assert_eq!(percent(0.9993), ">99.9%");
        assert_eq!(percent(1.0), "100%");
        assert_eq!(percent(0.5), "50%");
        assert_eq!(percent(0.034), "3.4%");
    }

    #[test]
    fn a_tenfold_rise_is_a_multiplier() {
        assert_eq!(signed_pct(0.24), "+24%");
        assert_eq!(signed_pct(-0.08), "-8.0%");
        assert_eq!(signed_pct(0.001), "no change");
        assert_eq!(signed_pct(154.18), "155x");
        assert_eq!(signed_pct(11.0), "12.0x");
        assert_eq!(delta_pct(5.0, 0.0), None);
    }

    #[test]
    fn comparison_is_withheld_until_the_records_reach_back() {
        let today = date("2026-07-30");
        // Records begin inside the prior 7-day window's span: not comparable.
        let r = report(&[("2026-07-20", vec![m("a", "Claude", true, 1.0, 10.0)])]);
        assert!(!comparable(Some(&r), 7, today));
        // Records reach back through the whole prior window: comparable.
        let r = report(&[("2026-07-17", vec![m("a", "Claude", true, 1.0, 10.0)])]);
        assert!(comparable(Some(&r), 7, today));
        assert!(!comparable(None, 7, today));
    }

    #[test]
    fn the_window_has_every_day_and_unpriced_is_contagious() {
        let today = date("2026-07-30");
        let r = report(&[
            ("2026-07-29", vec![m("opus", "Claude", true, 2.0, 100.0), m("gpt-9", "Codex", false, 0.0, 300.0)]),
            ("2026-07-27", vec![m("opus", "Claude", true, 1.0, 100.0)]),
        ]);
        let w = window(Some(&r), 7, today);
        assert_eq!(w.len(), 7);
        assert_eq!(w[0].day, "2026-07-24");
        assert_eq!(w[6].day, "2026-07-30");
        let t = totals(&w);
        assert_eq!(t.cost, 3.0);
        assert!(!t.priced);
        assert!((priced_share(&w) - 0.4).abs() < 1e-9);
        let agents = by_agent(&w);
        assert_eq!(agents.iter().map(|a| a.agent.as_str()).collect::<Vec<_>>(), ["Claude", "Codex"]);
    }

    #[test]
    fn the_stack_keeps_the_fixed_agent_order_whatever_the_size() {
        let d = vec![DayStat {
            day: "x".into(),
            models: vec![m("grok-4", "Grok", true, 9.0, 1.0), m("opus", "Claude", true, 1.0, 1.0), m("q", "Mystery", true, 5.0, 1.0)],
        }];
        let s = stack(&d, Metric::Cost);
        assert_eq!(s[0].parts.iter().map(|p| p.0.as_str()).collect::<Vec<_>>(), ["Claude", "Grok", "Mystery"]);
        assert_eq!(s[0].total, 15.0);
    }

    #[test]
    fn merging_sums_the_fleet_and_keeps_scanning() {
        let a = report(&[("2026-07-01", vec![m("opus", "Claude", true, 1.0, 10.0)])]);
        let mut b = report(&[("2026-07-01", vec![m("opus", "Claude", true, 2.0, 5.0)]), ("2026-07-02", vec![])]);
        b.scanning = true;
        let r = merge(&[&a, &b]);
        assert_eq!(r.days.len(), 2);
        assert_eq!(r.days[0].models[0].cost, 3.0);
        assert!(r.scanning);
    }

    #[test]
    fn formatting() {
        assert_eq!(money(12500.4), "$12,500");
        assert_eq!(money(3.456), "$3.46");
        assert_eq!(money(0.004), "$0.0040");
        assert_eq!(money(0.0), "$0");
        assert_eq!(compact(1.13e9), "1.13B");
        assert_eq!(compact(10.6e9), "10.6B");
        assert_eq!(compact(130e6), "130M");
        assert_eq!(compact(4200.0), "4K");
        assert_eq!(nice_max(47.13), 50.0);
        assert_eq!(nice_max(1.13e9), 1.5e9);
        assert_eq!(tick(1000.0, Metric::Cost), "$1,000");
        assert_eq!(day_label("2026-07-14"), "Jul 14");
    }

    #[test]
    fn an_unpriced_bucket_is_a_floor_or_not_priced_never_free() {
        assert_eq!(cost_label(&m("opus", "Claude", true, 12.5, 1.0)), "$12.50");
        assert_eq!(cost_label(&m("opus", "Claude", true, 0.0, 1.0)), "$0");
        assert_eq!(cost_label(&m("haiku", "Claude", false, 0.0, 1.0)), "not priced");
        let mut family = m("opus", "Claude", true, 8518.0, 1.0);
        add(&mut family, &m("haiku", "Claude", false, 0.0, 1.0));
        assert!(!family.priced);
        assert_eq!(cost_label(&family), "$8,518+");
    }
}
