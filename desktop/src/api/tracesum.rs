// A subagent's trace, summarised for the "summary first" panel: what it is
// doing now, what it changed, what it read, what it ran (grouped by program),
// and its latest steps with what it said between them. Pure, so the panel is
// only drawing and every rule here is a test.

use super::chat::strip_cd;
use crate::model::{AgentTrace, TraceRow, TraceStep};

/// A file chip: the name, and the folder it sits in, shown dimmed.
#[derive(Clone, Debug, PartialEq)]
pub struct FileRef {
    pub path: String,
    pub name: String,
    pub dir: String,
    /// Written fresh rather than edited (+ rather than ~).
    pub new: bool,
}

/// A step's words: a lead ("Edited "), then the file's name in bold and its
/// folder dimmed; a Bash step is all lead.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StepText {
    pub lead: String,
    pub bold: String,
    pub dim: String,
}

impl StepText {
    pub fn plain(&self) -> String {
        let mut s = format!("{}{}", self.lead, self.bold);
        if !self.dim.is_empty() {
            s.push(' ');
            s.push_str(&self.dim);
        }
        s.trim().to_string()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Step {
        at_ms: Option<u64>,
        text: StepText,
        /// "bash", "read", "edit", "write", ...
        kind: String,
        running: bool,
        /// A failed step's error, first line only.
        error: Option<String>,
    },
    /// The agent's own words between steps.
    Prose(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Now {
    /// How long the running step has been going, when the times are known.
    pub for_ms: Option<u64>,
    pub text: String,
    /// Its command, condensed to one line; empty for a file tool.
    pub command: String,
    /// "In <chapter>, after <previous chapter>", from the agent's prose.
    pub chapter: Option<(String, Option<String>)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub changed: Vec<FileRef>,
    pub read: Vec<FileRef>,
    pub images: Vec<FileRef>,
    /// (program, times), most used first.
    pub ran: Vec<(String, usize)>,
    pub commands: usize,
    pub steps: usize,
    pub lines: Vec<Line>,
    pub now: Option<Now>,
}

const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "gif", "webp"];

pub fn summarize(tr: &AgentTrace) -> Summary {
    let mut out = Summary::default();
    let mut read_paths: Vec<String> = Vec::new();
    let mut prose: Vec<(usize, String)> = Vec::new(); // (index in lines, chapter)
    // Every row becomes exactly one line, so a line's index is its row's.
    let mut running_at: Option<usize> = None;
    for row in &tr.rows {
        match row {
            TraceRow::Text(t) => {
                if let Some(c) = chapter(t) {
                    prose.push((out.lines.len(), c));
                }
                out.lines.push(Line::Prose(first_sentence(t)));
            }
            TraceRow::Step(st) => {
                out.steps += 1;
                let tool = st.step.tool.as_str();
                match tool {
                    "Read" if !st.path.is_empty() => {
                        if !read_paths.contains(&st.path) {
                            read_paths.push(st.path.clone());
                            let f = file_ref(&st.path, false);
                            if is_image(&st.path) { out.images.push(f) } else { out.read.push(f) }
                        }
                    }
                    "Write" | "Edit" | "MultiEdit" | "NotebookEdit" if !st.path.is_empty() => {
                        let failed = st.step.output.as_ref().is_some_and(|o| o.is_error);
                        if !failed && !out.changed.iter().any(|f| f.path == st.path) {
                            // A Write over a file it had read is an edit, not a new file.
                            let new = tool == "Write" && !read_paths.contains(&st.path);
                            out.changed.push(file_ref(&st.path, new));
                        }
                    }
                    "Bash" => {
                        out.commands += 1;
                        let p = program(&st.command);
                        if !p.is_empty() {
                            match out.ran.iter_mut().find(|(n, _)| *n == p) {
                                Some((_, n)) => *n += 1,
                                None => out.ran.push((p, 1)),
                            }
                        }
                    }
                    _ => {}
                }
                let running = tr.running && st.step.output.is_none();
                if running {
                    running_at = Some(out.lines.len());
                }
                out.lines.push(Line::Step {
                    at_ms: st.at_ms,
                    text: step_text(st),
                    kind: kind_label(tool),
                    running,
                    error: st.step.output.as_ref().filter(|o| o.is_error).map(|o| first_line(&o.text)),
                });
            }
        }
    }
    // Most used first; a stable sort keeps first-seen order among equals.
    out.ran.sort_by(|a, b| b.1.cmp(&a.1));
    disambiguate(&mut out.read);
    disambiguate(&mut out.changed);
    if let Some(i) = running_at
        && let (Some(TraceRow::Step(st)), Line::Step { at_ms, text, .. }) = (tr.rows.get(i), &out.lines[i])
    {
        let before: Vec<&String> = prose.iter().filter(|(j, _)| *j < i).map(|(_, c)| c).collect();
        let chapter = before.last().map(|c| ((*c).clone(), before.len().checked_sub(2).map(|k| before[k].clone())));
        out.now = Some(Now {
            for_ms: at_ms.map(|a| tr.elapsed_ms.saturating_sub(a)),
            text: text.plain(),
            command: condense(&st.command),
            chapter,
        });
    }
    out
}

/// The window LATEST STEPS shows: from the `n`th step from the end, with the
/// prose between those steps. Prose ahead of the first shown step is dropped,
/// since it introduced a step that is not on screen.
pub fn latest(lines: &[Line], n: usize) -> &[Line] {
    let mut seen = 0;
    for (i, l) in lines.iter().enumerate().rev() {
        if matches!(l, Line::Step { .. }) {
            seen += 1;
            if seen == n {
                return &lines[i..];
            }
        }
    }
    let first = lines.iter().position(|l| matches!(l, Line::Step { .. })).unwrap_or(lines.len());
    &lines[first..]
}

/// A step in words: Bash's own description, else the command made readable;
/// a file tool's verb and the file.
pub fn step_text(st: &TraceStep) -> StepText {
    let tool = st.step.tool.as_str();
    if tool == "Bash" {
        let d = st.description.trim();
        let lead = if d.is_empty() { readable_command(&st.command) } else { d.to_string() };
        return StepText { lead, ..Default::default() };
    }
    if !st.path.is_empty() {
        let f = file_ref(&st.path, false);
        return StepText { lead: format!("{} ", st.step.verb), bold: f.name, dim: f.dir };
    }
    let target = st.step.target.trim();
    if target.is_empty() {
        StepText { lead: st.step.verb.clone(), ..Default::default() }
    } else {
        StepText { lead: format!("{} {target}", st.step.verb), ..Default::default() }
    }
}

/// A command with no description, made readable: the `cd dir &&` dropped and
/// only its first line.
pub fn readable_command(cmd: &str) -> String {
    let c = strip_cd(cmd);
    let line = first_line(&c);
    if line.is_empty() { "Ran a command".into() } else { line }
}

/// A command on one line: its first line, and its last when it has more.
pub fn condense(cmd: &str) -> String {
    let c = strip_cd(cmd);
    let lines: Vec<&str> = c.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    match lines.as_slice() {
        [] => String::new(),
        [one] => (*one).to_string(),
        [first, .., last] => format!("{first} \u{2026} {last}"),
    }
}

/// The program a command runs: the base name of its first word, past any
/// `VAR=value` settings and a leading `cd dir &&`.
pub fn program(cmd: &str) -> String {
    let c = strip_cd(cmd);
    let word = c
        .split_whitespace()
        .find(|w| !(w.contains('=') && !w.starts_with('=') && w.split('=').next().is_some_and(|k| k.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_'))))
        .unwrap_or("");
    let word = word.trim_matches(|ch| ch == '(' || ch == '"' || ch == '\'');
    word.rsplit('/').next().unwrap_or("").to_string()
}

pub fn kind_label(tool: &str) -> String {
    match tool {
        "MultiEdit" | "NotebookEdit" => "edit".into(),
        "WebFetch" => "fetch".into(),
        "WebSearch" => "search".into(),
        "TodoWrite" => "plan".into(),
        "Task" | "Agent" => "agent".into(),
        other => other.to_lowercase(),
    }
}

pub fn file_ref(path: &str, new: bool) -> FileRef {
    let (dir, name) = match path.rsplit_once('/') {
        Some((d, n)) => (format!("{}/", short_dir(d)), n.to_string()),
        None => (String::new(), path.to_string()),
    };
    FileRef { path: path.to_string(), name, dir, new }
}

/// The last two folders of a directory: enough to place a file without the
/// whole home path.
fn short_dir(d: &str) -> String {
    let parts: Vec<&str> = d.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() <= 2 {
        return d.trim_start_matches('/').to_string();
    }
    parts[parts.len() - 2..].join("/")
}

/// Two chips with the same name take their parent folder into the name
/// (`shell/mod.rs`), so they can be told apart.
fn disambiguate(files: &mut [FileRef]) {
    let names: Vec<String> = files.iter().map(|f| f.name.clone()).collect();
    for f in files.iter_mut() {
        if names.iter().filter(|n| **n == f.name).count() > 1
            && let Some(parent) = f.path.rsplit('/').nth(1).filter(|p| !p.is_empty())
        {
            f.name = format!("{parent}/{}", f.name);
        }
    }
}

pub fn is_image(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, e)| IMAGE_EXT.contains(&e.to_ascii_lowercase().as_str()))
}

fn first_line(s: &str) -> String {
    let l = s.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    clip(l, 160)
}

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() > n { s.chars().take(n).collect::<String>() + "\u{2026}" } else { s.to_string() }
}

/// Prose as one quiet line: its first sentence.
fn first_sentence(t: &str) -> String {
    let l = first_line(t);
    match l.find(". ") {
        Some(i) => l[..=i].to_string(),
        None => l,
    }
}

/// What a line of prose says the agent is about to do, as a chapter name:
/// "Now set up case 1: empty machine." is "Set up case 1: empty machine".
/// Prose that does not announce a step ("Found it.") is still a chapter; the
/// lead-ins are only trimmed.
pub fn chapter(t: &str) -> Option<String> {
    let mut s = first_sentence(t);
    for lead in ["Now ", "Next, ", "Next ", "Then ", "I'll ", "I will ", "Let me ", "Let's "] {
        if let Some(rest) = s.strip_prefix(lead) {
            s = rest.to_string();
        }
    }
    let s = s.trim().trim_end_matches(['.', ':', '!']).trim().to_string();
    if s.is_empty() {
        return None;
    }
    let mut c = s.chars();
    let first = c.next()?;
    Some(clip(&(first.to_uppercase().collect::<String>() + c.as_str()), 80))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Step, StepOutput};

    fn step(tool: &str, path: &str, cmd: &str, desc: &str, out: Option<(&str, bool)>) -> TraceRow {
        let verb = match tool {
            "Read" => "Read",
            "Write" => "Wrote",
            "Edit" => "Edited",
            _ => "Ran",
        };
        TraceRow::Step(TraceStep {
            step: Step {
                tool: tool.into(),
                verb: verb.into(),
                target: if cmd.is_empty() { path.into() } else { cmd.into() },
                output: out.map(|(t, e)| StepOutput { text: t.into(), is_error: e, ..Default::default() }),
                ..Default::default()
            },
            at_ms: Some(0),
            description: desc.into(),
            command: cmd.into(),
            path: path.into(),
        })
    }
    fn ok() -> Option<(&'static str, bool)> {
        Some(("", false))
    }

    #[test]
    fn commands_group_by_program() {
        let tr = AgentTrace {
            rows: vec![
                step("Bash", "", "sed -n 1,20p a.rs", "", ok()),
                step("Bash", "", "cd /x && grep -n foo b.rs", "", ok()),
                step("Bash", "", "sed -n 5p c.rs", "", ok()),
                step("Bash", "", "LIBRARY_PATH=/l CARGO_TARGET_DIR=/t ~/.cargo/bin/cargo build", "", ok()),
                step("Bash", "", "/tmp/fr/shot.sh out.png", "", ok()),
            ],
            ..Default::default()
        };
        let s = summarize(&tr);
        assert_eq!(s.commands, 5);
        assert_eq!(
            s.ran,
            vec![("sed".into(), 2), ("grep".into(), 1), ("cargo".into(), 1), ("shot.sh".into(), 1)]
        );
    }

    #[test]
    fn changed_and_read_sets() {
        let tr = AgentTrace {
            rows: vec![
                step("Read", "/r/internal/server/server.go", "", "", ok()),
                step("Read", "/r/internal/server/server.go", "", "", ok()),
                step("Read", "/tmp/fr/shots/c1.png", "", "", ok()),
                step("Read", "/r/desktop/src/ui/shell/mod.rs", "", "", ok()),
                step("Read", "/r/desktop/src/ui/mod.rs", "", "", ok()),
                step("Edit", "/r/internal/server/server.go", "", "", ok()),
                step("Write", "/r/internal/server/missingcli.go", "", "", ok()),
                step("Write", "/r/internal/server/missingcli.go", "", "", ok()),
                step("Write", "/r/internal/server/server.go", "", "", ok()),
                step("Edit", "/r/x.go", "", "", Some(("String not found", true))),
            ],
            ..Default::default()
        };
        let s = summarize(&tr);
        let changed: Vec<(&str, bool)> = s.changed.iter().map(|f| (f.name.as_str(), f.new)).collect();
        assert_eq!(changed, vec![("server.go", false), ("missingcli.go", true)]);
        assert_eq!(s.changed[0].dir, "internal/server/");
        let read: Vec<&str> = s.read.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(read, vec!["server.go", "shell/mod.rs", "ui/mod.rs"]);
        assert_eq!(s.images.len(), 1);
        assert_eq!(s.images[0].name, "c1.png");
    }

    #[test]
    fn latest_window_keeps_prose_between_its_steps() {
        let mut rows = Vec::new();
        for i in 0..10 {
            rows.push(TraceRow::Text(format!("Chapter {i}.")));
            rows.push(step("Bash", "", &format!("echo {i}"), "", ok()));
        }
        let s = summarize(&AgentTrace { rows, ..Default::default() });
        let w = latest(&s.lines, 3);
        assert_eq!(w.iter().filter(|l| matches!(l, Line::Step { .. })).count(), 3);
        // Starts on a step, so the prose that led into an unseen one is gone.
        assert!(matches!(w[0], Line::Step { .. }));
        assert_eq!(w.len(), 5);
        // Fewer steps than asked for: all of them, from the first step.
        let s2 = summarize(&AgentTrace { rows: vec![TraceRow::Text("Hi.".into()), step("Bash", "", "ls", "", ok())], ..Default::default() });
        assert_eq!(latest(&s2.lines, 7).len(), 1);
    }

    #[test]
    fn bash_leads_with_its_description_else_the_command() {
        let with = summarize(&AgentTrace { rows: vec![step("Bash", "", "grep -n x y", "Find claudeVersion cache vars", ok())], ..Default::default() });
        let Line::Step { text, kind, .. } = &with.lines[0] else { panic!() };
        assert_eq!(text.plain(), "Find claudeVersion cache vars");
        assert_eq!(kind, "bash");
        let without = summarize(&AgentTrace { rows: vec![step("Bash", "", "cd /repo && go vet ./...\necho done", "  ", ok())], ..Default::default() });
        let Line::Step { text, .. } = &without.lines[0] else { panic!() };
        assert_eq!(text.plain(), "go vet ./...");
        let file = summarize(&AgentTrace { rows: vec![step("Edit", "/r/internal/server/server.go", "", "", ok())], ..Default::default() });
        let Line::Step { text, .. } = &file.lines[0] else { panic!() };
        assert_eq!((text.lead.as_str(), text.bold.as_str(), text.dim.as_str()), ("Edited ", "server.go", "internal/server/"));
    }

    #[test]
    fn now_names_the_running_step_and_its_chapter() {
        let mut running = step("Bash", "", "python3 - <<'EOF'\nprint(1)\nEOF\ngo test ./internal/server/", "Build and test", None);
        if let TraceRow::Step(s) = &mut running {
            s.at_ms = Some(60_000);
        }
        let tr = AgentTrace {
            running: true,
            elapsed_ms: 88_000,
            rows: vec![
                TraceRow::Text("Now set up case 1: empty machine.".into()),
                step("Bash", "", "ls", "", ok()),
                step("Bash", "", "false", "Try it", Some(("exit status 1\nmore", true))),
                TraceRow::Text("I'll put missingCLI in a small new file with a test.".into()),
                running,
            ],
            ..Default::default()
        };
        let s = summarize(&tr);
        let now = s.now.expect("a running step");
        assert_eq!(now.for_ms, Some(28_000));
        assert_eq!(now.text, "Build and test");
        assert_eq!(now.command, "python3 - <<'EOF' \u{2026} go test ./internal/server/");
        assert_eq!(
            now.chapter,
            Some(("Put missingCLI in a small new file with a test".into(), Some("Set up case 1: empty machine".into())))
        );
        // Only the failure carries an error, and only its first line.
        let errs: Vec<_> = s.lines.iter().filter_map(|l| if let Line::Step { error, .. } = l { error.clone() } else { None }).collect();
        assert_eq!(errs, vec!["exit status 1".to_string()]);
        // A finished agent has no running step.
        assert!(summarize(&AgentTrace { running: false, ..tr }).now.is_none());
    }
}
