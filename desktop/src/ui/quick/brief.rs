// Making long things short enough for a panel read at a glance: what you
// asked, clamped to a few lines (a pasted terminal log must not take the
// panel over), and the live line, reduced to its verb and a target that fits
// on one line with both of its ends showing.
//
// Pure, so every rule is tested rather than eyeballed.

/// The live line as (verb, target, target is code). A command or a path is
/// set apart in mono; a phrase ("Writing the wrap-around test") stays whole.
pub(super) fn split_live(label: &str) -> (String, Option<String>) {
    const COMMANDS: [&str; 4] = ["Running", "Ran", "Testing", "Tested"];
    const OTHERS: [&str; 18] = [
        "Reading", "Read", "Searching", "Searched", "Listing", "Listed", "Editing", "Edited", "Writing", "Wrote", "Fetching",
        "Fetched", "Delegating", "Using", "Used", "Planning", "Planned", "Agent",
    ];
    let label = label.trim();
    for verb in COMMANDS.iter().chain(OTHERS.iter()) {
        let Some(rest) = label.strip_prefix(verb).and_then(|r| r.strip_prefix(' ')) else { continue };
        let rest = rest.trim();
        if rest.is_empty() {
            break;
        }
        let target = if COMMANDS.contains(verb) {
            short_command(rest)
        } else if looks_like_code(rest) {
            rest.to_string()
        } else {
            // A phrase, not a path: the label reads as one sentence.
            break;
        };
        return (verb.to_string(), Some(middle_ellipsis(&target, LIVE_TARGET)));
    }
    (label.to_string(), None)
}

/// How many characters of a live target fit beside its verb at the panel's
/// width in mono; the element's own ellipsis is the backstop.
pub(super) const LIVE_TARGET: usize = 64;

fn looks_like_code(s: &str) -> bool {
    !s.contains(' ') || s.contains('/') || s.contains('\\')
}

/// A shell command reduced to the part that says what it does: the agent's
/// `cd dir &&` and `d=/long/path;` set-up is dropped, and a long path keeps
/// only its last two parts.
pub(super) fn short_command(cmd: &str) -> String {
    let first = cmd.lines().next().unwrap_or("").trim();
    let parts: Vec<&str> = first
        .split("&&")
        .flat_map(|p| p.split(';'))
        .map(str::trim)
        .filter(|p| !p.is_empty() && !p.starts_with("cd ") && *p != "cd" && !p.split_whitespace().all(is_assignment))
        .collect();
    let kept = if parts.is_empty() { first.to_string() } else { parts.join(" && ") };
    kept.split_whitespace().map(short_path).collect::<Vec<_>>().join(" ")
}

fn is_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else { return false };
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !name.starts_with(|c: char| c.is_ascii_digit())
}

/// "/home/me/.cargo/git/checkouts/gpui/src" -> "…/gpui/src". A short path, or
/// a word that only contains a slash ("a/b"), is left alone.
fn short_path(word: &str) -> String {
    let (lead, path) = match word.find(['/', '~']) {
        Some(i) if word[i..].starts_with('/') || word[i..].starts_with("~/") => word.split_at(i),
        _ => return word.to_string(),
    };
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty() && *s != "~").collect();
    if segs.len() <= 3 {
        return word.to_string();
    }
    format!("{lead}\u{2026}/{}", segs[segs.len() - 2..].join("/"))
}

/// Cuts the middle out of `s` so it is at most `max` characters, keeping more
/// of the end (where a path names its file and a command its target).
pub(super) fn middle_ellipsis(s: &str, max: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max || max < 8 {
        return s.to_string();
    }
    let room = max - 3;
    let head = room * 2 / 5;
    let tail = room - head;
    let a: String = chars[..head].iter().collect();
    let b: String = chars[chars.len() - tail..].iter().collect();
    format!("{} \u{2026} {}", a.trim_end(), b.trim_start())
}

/// How many lines `text` takes at `cols` characters a line, counting each
/// hard line at least once.
pub(super) fn line_count(text: &str, cols: usize) -> usize {
    let cols = cols.max(1);
    text.trim().lines().map(|l| l.chars().count().div_ceil(cols).max(1)).sum()
}

/// The first `lines` lines of `text` at `cols` a line, and whether anything
/// was cut. What is cut ends in an ellipsis, so a clamped quote says so.
pub(super) fn clamp_lines(text: &str, lines: usize, cols: usize) -> (String, bool) {
    let text = text.trim();
    if line_count(text, cols) <= lines {
        return (text.to_string(), false);
    }
    // Clamped, a blank line spends one of the few lines on nothing.
    let mut out = String::new();
    let mut left = lines;
    for l in text.lines().filter(|l| !l.trim().is_empty()) {
        if left == 0 {
            break;
        }
        let n = l.chars().count().div_ceil(cols.max(1)).max(1);
        if !out.is_empty() {
            out.push('\n');
        }
        if n <= left {
            out.push_str(l);
            left -= n;
        } else {
            out.extend(l.chars().take(left * cols));
            left = 0;
        }
    }
    (format!("{}\u{2026}", out.trim_end()), true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_set_apart_from_its_verb() {
        assert_eq!(split_live("Running npm test -- table.spec.ts"), ("Running".into(), Some("npm test -- table.spec.ts".into())));
        assert_eq!(split_live("Tested go test ./..."), ("Tested".into(), Some("go test ./...".into())));
        assert_eq!(split_live("Reading src/ui/quick/detail.rs"), ("Reading".into(), Some("src/ui/quick/detail.rs".into())));
        // A phrase, a verb alone, or one that only starts a longer word, is left whole.
        assert_eq!(split_live("Writing the wrap-around test"), ("Writing the wrap-around test".into(), None));
        assert_eq!(split_live("Running"), ("Running".into(), None));
        assert_eq!(split_live("Ranking the rows"), ("Ranking the rows".into(), None));
    }

    #[test]
    fn set_up_is_dropped_from_a_command() {
        let cmd = "d=/home/ninja/.cargo/git/checkouts/zed-a70e/fff0cda/crates; grep -rn \"on_reopen\" $d/gpui/src";
        assert_eq!(short_command(cmd), "grep -rn \"on_reopen\" $d/gpui/src");
        assert_eq!(short_command("cd /tmp/x && go test ./..."), "go test ./...");
        // A long path keeps its last two parts; a short one stays.
        assert_eq!(short_command("cat /home/ninja/coding/kunai/desktop/Cargo.toml"), "cat \u{2026}/desktop/Cargo.toml");
        assert_eq!(short_command("ls src/ui"), "ls src/ui");
        // Nothing but set-up is still shown rather than nothing.
        assert_eq!(short_command("X=1"), "X=1");
        // Only the first line of a multi-line command.
        assert_eq!(short_command("echo a\necho b"), "echo a");
    }

    #[test]
    fn a_long_target_keeps_both_ends() {
        let s = "grep -rn \"on_reopen\" crates/gpui/src/platform/mac/window.rs crates/gpui/src/app.rs";
        let m = middle_ellipsis(s, 40);
        assert!(m.chars().count() <= 40, "{m}");
        assert!(m.starts_with("grep -rn"), "{m}");
        assert!(m.ends_with("gpui/src/app.rs"), "{m}");
        assert!(m.contains('\u{2026}'));
        assert_eq!(middle_ellipsis("short", 40), "short");
    }

    #[test]
    fn a_pasted_log_is_clamped_to_three_lines() {
        let log = "$ cargo build\n\n   Compiling a v1\n   Compiling b v1\n   Compiling c v1\nerror[E0599]: no method";
        let (shown, cut) = clamp_lines(log, 3, 80);
        assert!(cut);
        assert_eq!(shown, "$ cargo build\n   Compiling a v1\n   Compiling b v1\u{2026}");
        // One long line wraps, and is cut at the third wrapped line.
        let long = "x".repeat(500);
        let (shown, cut) = clamp_lines(&long, 3, 80);
        assert!(cut);
        assert_eq!(shown.chars().count(), 241);
        // A short question is shown whole.
        assert_eq!(clamp_lines("Paginate the table.", 3, 80), ("Paginate the table.".into(), false));
        assert_eq!(line_count("a\n\nb", 80), 3);
    }
}
