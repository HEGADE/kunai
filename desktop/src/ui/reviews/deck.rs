// Working through a review: what is active, what has been decided, what will
// be sent. A port of web/src/lib/reviewDeck.ts, pure and out of the view for
// the reason that file gives: these numbers choose what lands publicly on
// somebody's pull request under a shared bot identity, and that is not a
// thing to leave spread across rendering code where the only check is a click.
//
// The vocabulary is ACCEPT and DISMISS, and a finding nobody has looked at yet
// is UNDECIDED. The rule worth stating: an undecided finding is SENT. Silence
// is not a dismissal, and a reviewer that quietly dropped everything you had
// not got to would be worse than one that posted too much.

use crate::api::reviews::{ReviewEdit, ReviewFinding};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    Accept,
    Dismiss,
}

/// Decisions so far, by finding index.
pub type Verdicts = HashMap<usize, Verdict>;

/// The reader's rewrite of a finding: words and severity only.
#[derive(Clone, Debug, PartialEq)]
pub struct FindingEdit {
    pub title: String,
    pub body: String,
    pub severity: String,
}

pub type Edits = HashMap<usize, FindingEdit>;

pub const SEVERITIES: [&str; 3] = ["blocker", "major", "minor"];

/// Worst first; an unrecognised severity sorts last (severity.go).
pub fn severity_rank(s: &str) -> usize {
    match s {
        "blocker" => 0,
        "major" => 1,
        "minor" => 2,
        _ => 3,
    }
}

/// The severity a finding will be posted at, after any overrule.
pub fn effective_severity<'a>(f: &'a ReviewFinding, edits: &'a Edits) -> &'a str {
    edits.get(&f.index).map(|e| e.severity.as_str()).unwrap_or(&f.severity)
}

pub fn title_of<'a>(f: &'a ReviewFinding, edits: &'a Edits) -> &'a str {
    edits.get(&f.index).map(|e| e.title.as_str()).unwrap_or(&f.title)
}

pub fn body_of<'a>(f: &'a ReviewFinding, edits: &'a Edits) -> &'a str {
    edits.get(&f.index).map(|e| e.body.as_str()).unwrap_or(&f.body)
}

/// Findings worst first, at the EDITED severity, so an overrule moves the row
/// at once (the server does not hear about it until the review is posted).
/// Stable, so equal severities keep the server's order.
pub fn ordered(findings: &[ReviewFinding], edits: &Edits) -> Vec<ReviewFinding> {
    let mut v = findings.to_vec();
    v.sort_by_key(|f| severity_rank(effective_severity(f, edits)));
    v
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tally {
    pub total: usize,
    pub accepted: usize,
    pub dismissed: usize,
    /// Decided either way.
    pub resolved: usize,
    /// Never looked at. These are POSTED.
    pub undecided: usize,
    /// Accepted plus undecided: everything that goes to GitHub.
    pub sending: usize,
    pub blocker: usize,
    pub major: usize,
    pub minor: usize,
}

pub fn tally(findings: &[ReviewFinding], verdicts: &Verdicts, edits: &Edits) -> Tally {
    let mut t = Tally { total: findings.len(), ..Default::default() };
    for f in findings {
        match verdicts.get(&f.index) {
            Some(Verdict::Accept) => t.accepted += 1,
            Some(Verdict::Dismiss) => {
                t.dismissed += 1;
                continue;
            }
            None => {}
        }
        match effective_severity(f, edits) {
            "blocker" => t.blocker += 1,
            "major" => t.major += 1,
            _ => t.minor += 1,
        }
    }
    t.resolved = t.accepted + t.dismissed;
    t.undecided = t.total - t.resolved;
    t.sending = t.total - t.dismissed;
    t
}

/// The indices sent as `keep`: everything not dismissed, undecided included.
pub fn keep(findings: &[ReviewFinding], verdicts: &Verdicts) -> Vec<usize> {
    let mut k: Vec<usize> =
        findings.iter().filter(|f| verdicts.get(&f.index) != Some(&Verdict::Dismiss)).map(|f| f.index).collect();
    k.sort_unstable();
    k
}

/// The edits as the server takes them, in index order.
pub fn edit_payload(edits: &Edits) -> Vec<ReviewEdit> {
    let mut v: Vec<ReviewEdit> = edits
        .iter()
        .map(|(i, e)| ReviewEdit { index: *i, title: e.title.clone(), body: e.body.clone(), severity: e.severity.clone() })
        .collect();
    v.sort_by_key(|e| e.index);
    v
}

/// What the send control promises.
pub fn send_label(t: &Tally, posting: bool) -> String {
    if posting {
        return "Posting".into();
    }
    if t.sending == 0 {
        return "Post the summary".into();
    }
    format!("Post {} finding{}", t.sending, if t.sending == 1 { "" } else { "s" })
}

fn word(n: usize) -> String {
    ["", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine"].get(n).map(|s| s.to_string()).unwrap_or(n.to_string())
}

/// The review's headline: a sentence, because three numbers is a puzzle.
pub fn headline(t: &Tally) -> String {
    if t.total == 0 {
        return "Nothing worth reporting".into();
    }
    if t.blocker > 0 {
        return if t.blocker == 1 {
            "One thing should block this merge".into()
        } else {
            format!("{} things should block this merge", word(t.blocker))
        };
    }
    if t.major > 0 {
        return if t.major == 1 { "One thing worth fixing".into() } else { format!("{} things worth fixing", word(t.major)) };
    }
    if t.minor == 1 { "One small thing".into() } else { format!("{} small things", word(t.minor)) }
}

/// What to call a review posting no findings. "Nothing worth reporting" is
/// only true when there was nothing to report; three candidates refuted by the
/// check is a different statement, and the one a reader must not misread as
/// "I looked and it is fine".
pub fn empty_headline(dropped: usize) -> String {
    match dropped {
        0 => "Nothing worth reporting".into(),
        1 => "One thing was considered, and it did not hold up".into(),
        n => format!("{} things were considered, and none held up", word(n)),
    }
}

/// What to change, in whatever form the record supports: a patch, the
/// suggestion as text when the server could not make it a diff, or nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum Fix {
    Patch,
    Text(String),
    None,
}

pub fn fix_of(f: &ReviewFinding) -> Fix {
    if f.patch.as_ref().is_some_and(|p| !p.lines.is_empty()) {
        return Fix::Patch;
    }
    let text = dedent(&f.suggestion);
    if text.is_empty() { Fix::None } else { Fix::Text(text) }
}

/// Drops the indentation every line shares, compared character by character
/// so a tab is never taken for a space; a blank line does not veto the rest.
pub fn dedent(s: &str) -> String {
    let body = s.trim_end();
    if body.trim().is_empty() {
        return String::new();
    }
    let lines: Vec<&str> = body.split('\n').collect();
    let mut prefix: Option<&str> = None;
    for l in &lines {
        if l.trim().is_empty() {
            continue;
        }
        let lead = &l[..l.len() - l.trim_start().len()];
        prefix = Some(match prefix {
            None => lead,
            Some(p) => {
                let n = p.chars().zip(lead.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum();
                &p[..n]
            }
        });
        if prefix == Some("") {
            break;
        }
    }
    match prefix {
        Some(p) if !p.is_empty() => lines.iter().map(|l| l.strip_prefix(p).unwrap_or(l)).collect::<Vec<_>>().join("\n"),
        _ => body.to_string(),
    }
}

/// What checked a claim, as labelled rows, and never an empty panel: whether
/// an independent pass tried to refute it, and the finding's own confidence,
/// are always available even when the reviewer recorded no grounds.
pub fn check_rows(f: &ReviewFinding) -> Vec<(String, String)> {
    let mut rows: Vec<(String, String)> = f
        .grounds
        .iter()
        .filter(|g| !g.key.is_empty() && !g.value.is_empty())
        .map(|g| (g.key.to_uppercase(), g.value.clone()))
        .collect();
    rows.push((
        "CHECKED".into(),
        if f.verified {
            "A separate pass tried to refute this and could not".into()
        } else {
            "Claimed by the finder, not independently checked".into()
        },
    ));
    let conf = match f.confidence.as_str() {
        "" => None,
        "high" => Some("High: the reviewer says it can demonstrate this"),
        "low" => Some("Low: the reviewer is unsure and says so"),
        _ => Some("Medium: plausible, worth your own look"),
    };
    if let Some(c) = conf {
        rows.push(("CONFIDENCE".into(), c.into()));
    }
    rows
}

/// Two-digit row numbers, so the queue's gutter never reflows at ten.
pub fn pad(n: usize) -> String {
    format!("{n:02}")
}

/// Moves the cursor without falling off either end.
pub fn step(active: usize, by: i64, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    (active as i64 + by).clamp(0, len as i64 - 1) as usize
}

/// "In ~4m" style durations for the running screen: "42s", "3m 5s", "1h 2m".
pub fn clock(ms: i64) -> String {
    if ms <= 0 {
        return String::new();
    }
    let s = ms / 1000;
    if s < 60 {
        return format!("{s}s");
    }
    let m = s / 60;
    if m < 60 { format!("{m}m {}s", s % 60) } else { format!("{}h {}m", m / 60, m % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::reviews::{Ground, Patch, PatchLine};

    fn f(index: usize, severity: &str) -> ReviewFinding {
        ReviewFinding { index, severity: severity.into(), title: format!("t{index}"), ..Default::default() }
    }

    #[test]
    fn undecided_findings_are_sent() {
        let fs = vec![f(0, "major"), f(1, "minor"), f(2, "blocker")];
        let mut v = Verdicts::new();
        v.insert(1, Verdict::Dismiss);
        v.insert(2, Verdict::Accept);
        let t = tally(&fs, &v, &Edits::new());
        assert_eq!((t.total, t.accepted, t.dismissed, t.resolved, t.undecided, t.sending), (3, 1, 1, 2, 1, 2));
        assert_eq!(keep(&fs, &v), vec![0, 2]);
        assert_eq!(send_label(&t, false), "Post 2 findings");
        // Everything dismissed: an empty keep list and the summary alone.
        let all: Verdicts = (0..3).map(|i| (i, Verdict::Dismiss)).collect();
        assert!(keep(&fs, &all).is_empty());
        assert_eq!(send_label(&tally(&fs, &all, &Edits::new()), false), "Post the summary");
    }

    #[test]
    fn the_headline_counts_the_edited_severity() {
        let fs = vec![f(0, "blocker"), f(1, "minor")];
        assert_eq!(headline(&tally(&fs, &Verdicts::new(), &Edits::new())), "One thing should block this merge");
        // Overruling the only blocker must not still announce a blocker.
        let mut e = Edits::new();
        e.insert(0, FindingEdit { title: "t0".into(), body: String::new(), severity: "minor".into() });
        assert_eq!(headline(&tally(&fs, &Verdicts::new(), &e)), "Two small things");
        // And the overrule reorders at once.
        let fs = vec![f(0, "minor"), f(1, "major")];
        let mut e = Edits::new();
        e.insert(0, FindingEdit { title: "t0".into(), body: String::new(), severity: "blocker".into() });
        assert_eq!(ordered(&fs, &e).iter().map(|x| x.index).collect::<Vec<_>>(), vec![0, 1]);
        assert_eq!(ordered(&fs, &Edits::new()).iter().map(|x| x.index).collect::<Vec<_>>(), vec![1, 0]);
        assert_eq!(edit_payload(&e)[0].severity, "blocker");
    }

    #[test]
    fn an_empty_review_says_what_was_refuted() {
        assert_eq!(empty_headline(0), "Nothing worth reporting");
        assert_eq!(empty_headline(1), "One thing was considered, and it did not hold up");
        assert_eq!(empty_headline(3), "Three things were considered, and none held up");
    }

    #[test]
    fn a_fix_is_a_patch_then_text_then_nothing() {
        let mut x = f(0, "major");
        assert_eq!(fix_of(&x), Fix::None);
        x.suggestion = "\t\tif a {\n\t\t\tb()\n\n\t\t}\n".into();
        assert_eq!(fix_of(&x), Fix::Text("if a {\n\tb()\n\n}".into()));
        x.patch = Some(Patch { title: "p".into(), lines: vec![PatchLine { sign: "+".into(), text: "x".into() }] });
        assert_eq!(fix_of(&x), Fix::Patch);
        // A tab is never taken for a space.
        assert_eq!(dedent("\tx\n    y"), "\tx\n    y");
    }

    #[test]
    fn checks_always_say_whether_it_was_verified() {
        let mut x = f(0, "major");
        x.grounds = vec![Ground { key: "trace".into(), value: "a -> b".into() }, Ground { key: "".into(), value: "x".into() }];
        x.confidence = "low".into();
        let rows = check_rows(&x);
        assert_eq!(rows[0], ("TRACE".into(), "a -> b".into()));
        assert_eq!(rows[1].1, "Claimed by the finder, not independently checked");
        assert_eq!(rows[2].1, "Low: the reviewer is unsure and says so");
        assert_eq!(rows.len(), 3);
    }

    #[test]
    fn small_helpers() {
        assert_eq!(pad(3), "03");
        assert_eq!(step(0, -1, 4), 0);
        assert_eq!(step(3, 1, 4), 3);
        assert_eq!(step(1, 1, 0), 0);
        assert_eq!(clock(185_000), "3m 5s");
        assert_eq!(severity_rank("weird"), 3);
    }
}
