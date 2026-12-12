// What X-ray says, pure so it can be tested: the number formats, and each
// finding phrased for the screen from its facts. A finding from a server too
// old to send facts keeps the server's own words; nothing here invents a
// number the facts do not carry.

use super::fold::count;
use crate::api::xray::{Facts, Finding};

/// Dollars with grouping and two decimals, four below a cent, and a bound
/// below what four decimals can show.
pub fn usd(n: f64) -> String {
    if n > 0. && n < 0.0001 {
        return "<$0.0001".into();
    }
    let places = if n > 0. && n < 0.01 { 4 } else { 2 };
    let s = format!("{:.*}", places, n.abs());
    let (whole, frac) = s.split_once('.').unwrap_or((&s, ""));
    let whole: i64 = whole.parse().unwrap_or(0);
    format!("{}${}.{frac}", if n < 0. { "-" } else { "" }, count(whole))
}

/// A share as a percentage: one decimal without trailing zeroes, and bounds
/// at both ends, because 99.95% printed as "100%" claims a completeness the
/// figure does not have.
pub fn pct(x: f64, total: f64) -> String {
    if total <= 0. {
        return "0%".into();
    }
    let p = x * 100. / total;
    if p > 0. && p < 0.1 {
        return "<0.1%".into();
    }
    if p > 99.9 && p < 100. {
        return ">99.9%".into();
    }
    let s = format!("{p:.1}");
    format!("{}%", s.strip_suffix(".0").unwrap_or(&s))
}

/// Tokens in thousands, rounded: 976,395 -> "976k".
pub fn short(n: i64) -> String {
    if n.abs() < 1000 {
        return n.to_string();
    }
    format!("{}k", (n as f64 / 1000.).round() as i64)
}

/// "Jul 14", or with `clock` "Dec 12, 14:55", in this computer's zone.
pub fn date(ms: i64, clock: bool) -> String {
    let fmt = if clock { "%b %-d, %H:%M" } else { "%b %-d" };
    jiff::Timestamp::from_millisecond(ms).map(|ts| ts.to_zoned(jiff::tz::TimeZone::system()).strftime(fmt).to_string()).unwrap_or_default()
}

/// "a" or "an" before a figure as it is read aloud: an 8k, an 11k, an 18k.
fn article(fig: &str) -> &'static str {
    let digits: String = fig.chars().take_while(|c| c.is_ascii_digit()).collect();
    let n: u64 = digits.parse().unwrap_or(0);
    let an = digits.starts_with('8') || n == 11 || n == 18 || (11_000..12_000).contains(&n) || (18_000..19_000).contains(&n);
    if an { "an" } else { "a" }
}

/// Fixes "A 8k-token ..." in a title from a server that predates the fix.
pub fn title(t: &str) -> String {
    match t.strip_prefix("A ") {
        Some(rest) if article(rest) == "an" => format!("An {rest}"),
        _ => t.to_string(),
    }
}

/// The tile a finding wears: an icon and a tint, named by role.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Azure,
    Violet,
    Sand,
    Mint,
    Neutral,
}

/// A finding as the summary shows it: the rank row and the preview.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub icon: &'static str,
    pub tone: Tone,
    /// The rank row's name and its second line.
    pub name: String,
    pub sub: String,
    /// The preview's heading (the action) and its paragraph (the fix).
    pub action: String,
    pub fix: String,
    /// Under the evidence: what the figure covers.
    pub proof: String,
}

fn base(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// "65 general-purpose, 2 fork and 1 web-fetch", most first.
pub fn types(t: &std::collections::BTreeMap<String, i64>) -> String {
    let mut v: Vec<(&String, &i64)> = t.iter().collect();
    v.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    let parts: Vec<String> = v.iter().map(|(k, n)| format!("{n} {k}")).collect();
    match parts.len() {
        0 => String::new(),
        1 => parts[0].clone(),
        n => format!("{} and {}", parts[..n - 1].join(", "), parts[n - 1]),
    }
}

fn plural(n: i64, one: &str, many: &str) -> String {
    format!("{} {}", count(n), if n == 1 { one } else { many })
}

/// What a result's tool should do instead, as a heading.
fn result_action(tool: &str, has_target: bool) -> &'static str {
    match tool {
        "Read" if has_target => "Read only the relevant lines",
        "Bash" => "Trim the command output",
        "Grep" => "Narrow the search",
        "Glob" => "Narrow the pattern",
        "Task" | "Agent" => "Ask for a shorter report",
        "WebFetch" | "WebSearch" => "Fetch only what you need",
        "ExitPlanMode" => "Shorten the plan output",
        _ => "Shorten the result",
    }
}

fn result_fix(tool: &str, has_target: bool) -> &'static str {
    if tool == "Read" && has_target {
        "Search first, then use offset and limit to read just the lines you need. Each later call pays to reread the file until compaction."
    } else {
        "Keep the result short at the source. Each later call pays to reread it until the next compaction."
    }
}

fn kind_name(kind: &str) -> &'static str {
    match kind {
        "long_context" => "Long context",
        "fanout" => "Subagent fan-out",
        "cache_miss" => "Cache rebuilds",
        "overhead" => "Prompt overhead",
        "compacts_often" => "Frequent compactions",
        "repeat_read" => "Repeated reads",
        "big_result" => "Large result",
        _ => "Finding",
    }
}

fn kind_look(kind: &str) -> (&'static str, Tone) {
    match kind {
        "long_context" => ("x-layers", Tone::Azure),
        "fanout" => ("x-agents", Tone::Violet),
        "cache_miss" => ("x-cache", Tone::Sand),
        "overhead" => ("a-auto", Tone::Neutral),
        "repeat_read" => ("x-file", Tone::Mint),
        "compacts_often" => ("x-layers", Tone::Neutral),
        _ => ("x-terminal", Tone::Neutral),
    }
}

/// The finding phrased for the summary. `days` is the period it covers.
pub fn card(f: &Finding, days: i64) -> Card {
    let (icon, tone) = kind_look(&f.kind);
    let Some(x) = f.facts.as_ref() else {
        // A server without facts: the kind's own name, and its words.
        return Card {
            icon,
            tone,
            name: kind_name(&f.kind).into(),
            sub: title(&f.title),
            action: title(&f.title),
            fix: f.fix.clone(),
            proof: f.evidence.clone(),
        };
    };
    let period = |calls: i64| {
        if calls > 0 { format!("{} in the last {days} days. ", plural(calls, "call", "calls")) } else { String::new() }
    };
    match f.kind.as_str() {
        "long_context" => Card {
            icon,
            tone,
            name: "Long context".into(),
            sub: format!("Up to {} tokens", short(x.tokens)),
            action: "Compact earlier".into(),
            fix: format!(
                "Start a fresh session for each task or compact at a natural break. Each call pays to reread the context, which grew to {} tokens.",
                short(x.tokens)
            ),
            proof: format!("{}This cost covers rereads above {} tokens.", period(x.calls), short(threshold(x))),
        },
        "fanout" => Card {
            icon,
            tone,
            name: "Subagent fan-out".into(),
            sub: plural(x.n, "subagent", "subagents"),
            action: "Narrow each assignment".into(),
            fix: "Each agent starts with a fresh context. Give each one a single question and avoid sending multiple agents to read the same files.".into(),
            proof: if x.types.is_empty() { String::new() } else { format!("{}.", types(&x.types)) },
        },
        "cache_miss" => Card {
            icon,
            tone,
            name: "Cache rebuilds".into(),
            sub: format!("{} mid-session rebuild{}", count(x.n), if x.n == 1 { "" } else { "s" }),
            action: "Compact before a break".into(),
            fix:
                "An idle cache expires. Resuming, restarting or changing the model, effort or tools can invalidate a warm cache. Limit switches during a task."
                    .into(),
            proof: rebuild_split(x, false),
        },
        "overhead" => Card {
            icon,
            tone,
            name: "Prompt overhead".into(),
            sub: format!("~{} tokens per call", short(x.tokens)),
            action: "Trim the starting prompt".into(),
            fix: format!(
                "Review CLAUDE.md, memory and tool definitions. Remove unused MCP servers and skills. Cutting 10k tokens here saves about {} at API rates.",
                usd(x.per_10k)
            ),
            proof: format!("{}{}", period(x.calls), overhead_seen(f, x)),
        },
        "big_result" => {
            let has = !f.target.is_empty();
            let tool = if x.tool.is_empty() { "Read" } else { x.tool.as_str() };
            Card {
                icon: if has { "x-file" } else { "x-terminal" },
                tone: if has { Tone::Mint } else { Tone::Neutral },
                name: if has { base(&f.target).to_string() } else { tool.to_string() },
                sub: format!("{} tokens \u{b7} {} reread{}", short(x.tokens), count(x.n), if x.n == 1 { "" } else { "s" }),
                action: result_action(tool, has).into(),
                fix: result_fix(tool, has).into(),
                proof: format!(
                    "{}{} \u{b7} {} tokens on call {}.",
                    tool,
                    if has { format!(" {}", f.target) } else { String::new() },
                    count(x.tokens),
                    count(f.call + 1)
                ),
            }
        }
        "repeat_read" => Card {
            icon,
            tone,
            name: base(&f.target).to_string(),
            sub: format!("{} \u{b7} {} while in context", plural(x.n, "read", "reads"), count(x.repeats)),
            action: "Stop rereading the file".into(),
            fix: f.fix.clone(),
            proof: f.target.clone(),
        },
        "compacts_often" => Card {
            icon,
            tone,
            name: "Frequent compactions".into(),
            sub: plural(x.n, "compaction", "compactions"),
            action: "Read less per call".into(),
            fix: f.fix.clone(),
            proof: f.evidence.clone(),
        },
        _ => Card { icon, tone, name: kind_name(&f.kind).into(), sub: title(&f.title), action: title(&f.title), fix: f.fix.clone(), proof: f.evidence.clone() },
    }
}

fn threshold(x: &Facts) -> i64 {
    if x.threshold > 0 { x.threshold } else { 150_000 }
}

/// How the rebuilds split between an expired cache and a warm one. `trace`
/// is the trace's caption, which says it the other way round.
pub fn rebuild_split(x: &Facts, trace: bool) -> String {
    let warm = x.n - x.idle;
    match (x.idle, warm) {
        (0, _) => format!("None of the {} followed a long pause. The cache was warm for all of them.", count(x.n)),
        (_, w) if w <= 0 => format!("All {} rebuilds followed a long pause.", count(x.n)),
        (i, w) if trace => format!("{} followed a long pause. The other {} happened while the cache was warm.", plural(i, "rebuild", "rebuilds"), count(w)),
        (i, w) => format!("{} followed a long pause. The cache was still warm for {}.", plural(i, "rebuild", "rebuilds"), count(w)),
    }
}

fn overhead_seen(f: &Finding, x: &Facts) -> String {
    let proj = if f.project.is_empty() { "this project".to_string() } else { f.project.clone() };
    if x.n <= 1 {
        format!("The first call in {proj} already carried {} tokens.", short(x.tokens))
    } else {
        format!("The first call of each {proj} session already carried {} tokens on average.", short(x.tokens))
    }
}

/// The finding as the session page expands it: what was seen and the fix.
/// `period` is what the same finding cost in the summary's period, when that
/// differs from the whole-session figure.
pub fn detail(f: &Finding, period: Option<(f64, i64)>) -> (String, String) {
    let Some(x) = f.facts.as_ref() else {
        return (with_period(f.evidence.clone(), period), f.fix.clone());
    };
    let (seen, fix) = match f.kind.as_str() {
        "long_context" => (
            format!(
                "{} in {}. This cost covers rereads above {} tokens.",
                plural(x.compactions, "compaction", "compactions"),
                plural(x.calls, "call", "calls"),
                short(threshold(x))
            ),
            "Compact at a natural break or start a fresh session per task so each call has less context to reread.".to_string(),
        ),
        "cache_miss" => (
            format!(
                "{} rewrote most of the context. The largest rewrite was {} tokens at call {}.",
                plural(x.n, "call", "calls"),
                short(x.tokens),
                count(f.call + 1)
            ),
            "Compact before a long pause so less context needs rewriting when the cache expires. Keep the model, effort and tools stable. Resuming or restarting can also change the prompt and invalidate a warm cache.".to_string(),
        ),
        "fanout" => (
            if x.types.is_empty() {
                "Each agent started with a fresh context.".to_string()
            } else {
                format!("Each agent started with a fresh context. There were {} agents.", types(&x.types))
            },
            "Give each agent one narrow question. Avoid sending two agents to read the same files.".to_string(),
        ),
        "overhead" => (
            {
                let proj = if f.project.is_empty() { "this project" } else { f.project.as_str() };
                let calls = plural(x.calls, "call", "calls");
                if x.n <= 1 {
                    format!("The first call carried {} tokens in the only {proj} session. The session made {calls} in the period.", short(x.tokens))
                } else {
                    format!(
                        "The first call of each of the {} {proj} sessions carried {} tokens on average. They made {calls} in the period.",
                        x.n,
                        short(x.tokens)
                    )
                }
            },
            format!(
                "Trim CLAUDE.md, memory, unused MCP servers and skills to reduce the system prompt and tool definitions. Removing 10k tokens would save about {} at API prices.",
                usd(x.per_10k)
            ),
        ),
        "big_result" => {
            let has = !f.target.is_empty();
            let tool = if x.tool.is_empty() { "Read" } else { x.tool.as_str() };
            (
                format!("Call {} returned {} tokens from {tool}{}.", count(f.call + 1), count(x.tokens), if has { format!(" {}", f.target) } else { String::new() }),
                result_fix(tool, has).to_string(),
            )
        }
        _ => (f.evidence.clone(), f.fix.clone()),
    };
    (with_period(seen, period), fix)
}

fn with_period(mut seen: String, period: Option<(f64, i64)>) -> String {
    if let Some((dollars, days)) = period {
        if !seen.is_empty() && !seen.ends_with('.') {
            seen.push('.');
        }
        seen.push_str(&format!(" In the last {days} days, this cost {}.", usd(dollars)));
    }
    seen.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(kind: &str, facts: Facts) -> Finding {
        Finding { kind: kind.into(), title: "t".into(), session: "s".into(), project: "kunai".into(), call: -1, facts: Some(facts), ..Default::default() }
    }

    #[test]
    fn formats_money_and_shares_honestly() {
        assert_eq!(usd(2210.0500567), "$2,210.05");
        assert_eq!(usd(6.0956), "$6.10");
        assert_eq!(usd(0.0012), "$0.0012");
        assert_eq!(usd(0.00004), "<$0.0001");
        assert_eq!(usd(0.), "$0.00");
        assert_eq!(pct(825.6956, 2210.05), "37.4%");
        assert_eq!(pct(2.316, 2210.05), "0.1%");
        assert_eq!(pct(0.0001, 2210.05), "<0.1%");
        assert_eq!(pct(2209.99, 2210.), ">99.9%");
        assert_eq!(pct(5., 5.), "100%");
        assert_eq!(pct(1., 0.), "0%");
        assert_eq!(short(976_395), "976k");
        assert_eq!(short(27_210), "27k");
        assert_eq!(short(512), "512");
    }

    #[test]
    fn fixes_the_article_on_old_titles() {
        assert_eq!(title("A 8k-token Read result"), "An 8k-token Read result");
        assert_eq!(title("A 16k-token Read result"), "A 16k-token Read result");
        assert_eq!(title("A 11k-token Bash result"), "An 11k-token Bash result");
    }

    #[test]
    fn phrases_each_kind_from_its_facts() {
        let lc = f("long_context", Facts { tokens: 976_395, calls: 4185, compactions: 33, threshold: 150_000, ..Default::default() });
        let c = card(&lc, 30);
        assert_eq!(c.sub, "Up to 976k tokens");
        assert_eq!(c.proof, "4,185 calls in the last 30 days. This cost covers rereads above 150k tokens.");

        let mut types = std::collections::BTreeMap::new();
        types.insert("fork".to_string(), 2);
        types.insert("general-purpose".to_string(), 65);
        types.insert("web-fetch".to_string(), 1);
        let fan = card(&f("fanout", Facts { n: 68, types, ..Default::default() }), 30);
        assert_eq!(fan.sub, "68 subagents");
        assert_eq!(fan.proof, "65 general-purpose, 2 fork and 1 web-fetch.");

        let miss = f("cache_miss", Facts { n: 286, idle: 80, tokens: 946_812, ..Default::default() });
        assert_eq!(card(&miss, 30).proof, "80 rebuilds followed a long pause. The cache was still warm for 206.");
        assert_eq!(rebuild_split(miss.facts.as_ref().unwrap(), true), "80 rebuilds followed a long pause. The other 206 happened while the cache was warm.");

        let mut big = f("big_result", Facts { n: 669, tokens: 16_247, tool: "Read".into(), ..Default::default() });
        big.target = "web/src/components/Sidebar.svelte".into();
        big.call = 9899;
        let c = card(&big, 30);
        assert_eq!((c.name.as_str(), c.sub.as_str(), c.icon), ("Sidebar.svelte", "16k tokens \u{b7} 669 rereads", "x-file"));
        let (seen, _) = detail(&big, None);
        assert_eq!(seen, "Call 9,900 returned 16,247 tokens from Read web/src/components/Sidebar.svelte.");
    }

    #[test]
    fn a_period_figure_rides_on_the_whole_session_one() {
        let lc = f("long_context", Facts { tokens: 976_395, calls: 20_137, compactions: 33, threshold: 150_000, ..Default::default() });
        let (seen, _) = detail(&lc, Some((825.6956, 30)));
        assert_eq!(seen, "33 compactions in 20,137 calls. This cost covers rereads above 150k tokens. In the last 30 days, this cost $825.70.");
    }

    #[test]
    fn without_facts_the_servers_words_stand() {
        let old =
            Finding { kind: "cache_miss".into(), title: "The cache was rebuilt 3 times".into(), evidence: "e".into(), fix: "x".into(), ..Default::default() };
        let c = card(&old, 30);
        assert_eq!((c.name.as_str(), c.sub.as_str(), c.fix.as_str(), c.proof.as_str()), ("Cache rebuilds", "The cache was rebuilt 3 times", "x", "e"));
        assert_eq!(detail(&old, None), ("e".to_string(), "x".to_string()));
    }
}
