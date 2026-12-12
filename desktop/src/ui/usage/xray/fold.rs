// The X-ray arithmetic, pure so it can be tested without a window: folding
// several machines' reports into one, and counting.

use crate::api::xray::{Finding, Point, Rollup, SessionStat, ToolStat, XrayReport};

/// Several machines' reports as one. Findings and sessions keep the index of
/// the machine they came from, because a drill-down has to be asked of the
/// machine that holds the transcript.
#[derive(Clone, Debug, Default)]
pub struct Fleet {
    pub total: XrayReport,
    pub findings: Vec<(usize, Finding)>,
    pub sessions: Vec<(usize, SessionStat)>,
}

fn fold_rollups(into: &mut Vec<Rollup>, from: &[Rollup]) {
    for r in from {
        match into.iter_mut().find(|x| x.name == r.name) {
            Some(x) => {
                x.cost += r.cost;
                x.calls += r.calls;
                x.sessions += r.sessions;
            }
            None => into.push(r.clone()),
        }
    }
}

fn fold_tools(into: &mut Vec<ToolStat>, from: &[ToolStat]) {
    for r in from {
        match into.iter_mut().find(|x| x.name == r.name) {
            Some(x) => {
                x.calls += r.calls;
                x.errors += r.errors;
                x.result_tokens += r.result_tokens;
                x.carried += r.carried;
            }
            None => into.push(r.clone()),
        }
    }
}

fn desc(a: f64, b: f64) -> std::cmp::Ordering {
    b.partial_cmp(&a).unwrap_or(std::cmp::Ordering::Equal)
}

/// `reports` is (machine index, report). The sums are plain sums: each
/// machine scans only its own transcripts.
pub fn merge(reports: &[(usize, &XrayReport)]) -> Fleet {
    let mut f = Fleet::default();
    let t = &mut f.total;
    for (i, r) in reports {
        t.days = r.days;
        t.from = if t.from == 0 { r.from } else { t.from.min(r.from) };
        t.sessions += r.sessions;
        t.calls += r.calls;
        t.spend += r.spend;
        t.fresh += r.fresh;
        t.write += r.write;
        t.read += r.read;
        t.output += r.output;
        t.carried += r.carried;
        t.unpriced += r.unpriced;
        t.subagents += r.subagents;
        t.scanning |= r.scanning;
        t.scanned_at = t.scanned_at.max(r.scanned_at);
        t.scan_ms = t.scan_ms.max(r.scan_ms);
        fold_rollups(&mut t.by_project, &r.by_project);
        fold_rollups(&mut t.by_model, &r.by_model);
        fold_rollups(&mut t.by_kind, &r.by_kind);
        fold_tools(&mut t.by_tool, &r.by_tool);
        f.findings.extend(r.findings.iter().cloned().map(|x| (*i, x)));
        f.sessions.extend(r.top_sessions.iter().cloned().map(|x| (*i, x)));
    }
    for v in [&mut t.by_project, &mut t.by_model, &mut t.by_kind] {
        v.sort_by(|a, b| desc(a.cost, b.cost));
    }
    t.by_tool.sort_by(|a, b| desc(a.carried, b.carried));
    f.findings.sort_by(|a, b| desc(a.1.dollars, b.1.dollars));
    f.sessions.sort_by(|a, b| desc(a.1.cost, b.1.cost));
    f
}

/// A session's name on screen: its title, else the start of its id.
pub fn session_name(title: &str, id: &str) -> String {
    let t = title.trim();
    if !t.is_empty() {
        return t.to_string();
    }
    let short: String = id.chars().take(8).collect();
    if short.is_empty() { "Untitled session".into() } else { format!("Session {short}") }
}

/// Counts with no thousands noise at a glance: 19765 -> "19,765".
pub fn count(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

/// "1 call", "5,617 calls".
pub fn plural(n: i64, one: &str) -> String {
    format!("{} {one}{}", count(n), if n == 1 { "" } else { "s" })
}

/// How many points of the timeline carry a mark, by kind, for the legend.
pub fn marks(points: &[Point]) -> (usize, usize) {
    (points.iter().filter(|p| p.miss).count(), points.iter().filter(|p| p.compact).count())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rep(spend: f64, finding: f64, project: &str) -> XrayReport {
        XrayReport {
            days: 30,
            spend,
            read: spend / 2.,
            findings: vec![Finding { title: project.into(), dollars: finding, ..Default::default() }],
            by_project: vec![Rollup { name: project.into(), cost: spend, calls: 10, sessions: 1 }],
            by_tool: vec![ToolStat { name: "Read".into(), calls: 5, errors: 1, result_tokens: 100, carried: spend / 10. }],
            top_sessions: vec![SessionStat { id: project.into(), cost: spend, ..Default::default() }],
            ..Default::default()
        }
    }

    #[test]
    fn merges_machines_and_keeps_where_each_came_from() {
        let a = rep(100., 40., "kunai");
        let b = rep(300., 90., "kunai");
        let f = merge(&[(0, &a), (1, &b)]);
        assert_eq!(f.total.spend, 400.);
        assert_eq!(f.total.by_project.len(), 1);
        assert_eq!(f.total.by_project[0].sessions, 2);
        assert_eq!(f.total.by_tool[0].errors, 2);
        // Ranked by dollars across machines, each still naming its machine.
        assert_eq!(f.findings[0].0, 1);
        assert_eq!(f.findings[1].0, 0);
        assert_eq!(f.sessions[0].1.cost, 300.);
    }

    #[test]
    fn names_and_counts() {
        assert_eq!(session_name("  ", "34369e8e-2534"), "Session 34369e8e");
        assert_eq!(session_name("Fix it", "x"), "Fix it");
        assert_eq!(count(19765), "19,765");
        assert_eq!(count(976), "976");
        assert_eq!(plural(1, "call"), "1 call");
        assert_eq!(plural(2, "call"), "2 calls");
    }
}
