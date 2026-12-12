// A delegate tool call (internal/delegate) as the conversation draws it: where
// the task went and how it is going, read from the call's input and the
// server's result text. The twin of web/src/lib/delegate.ts; the result
// sentences are the server's own (internal/delegate Report).

use crate::model::{DelegateCard, DelegatePhase};
use crate::api::wire::DelegateTag;
use serde_json::Value;

/// kunai's delegate tool, as the CLI names it.
pub const TOOL: &str = "mcp__kunai__delegate";

/// The card for one call. `result` is the tool result's text and whether it
/// was an error, once it has come back.
pub fn card(id: &str, input: &Value, result: Option<(&str, bool)>) -> DelegateCard {
    let s = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let mut c = DelegateCard {
        tool_id: id.to_string(),
        account: s("account"),
        model: s("model"),
        task: s("task"),
        edit: input.get("mode").and_then(Value::as_str) == Some("edit"),
        status: "Starting".into(),
        ..Default::default()
    };
    let Some((text, is_error)) = result else { return c };
    let head = text.lines().next().unwrap_or("");
    if is_error {
        if head.contains(" was stopped ") {
            (c.phase, c.status) = (DelegatePhase::Failed, "Stopped".into());
        } else if head.starts_with("Delegate ") {
            (c.phase, c.status) = (DelegatePhase::Failed, "Failed".into());
        } else {
            (c.phase, c.status) = (DelegatePhase::Refused, "Not sent".into());
        }
        c.reason = match head.find(": ") {
            Some(i) if head.starts_with("Delegate ") => head[i + 2..].to_string(),
            _ => head.to_string(),
        };
        return c;
    }
    if head.starts_with("Started delegate ") || head.contains(" is still running") {
        (c.phase, c.status) = (DelegatePhase::Detached, "Running on its own".into());
        return c;
    }
    c.phase = DelegatePhase::Answered;
    c.status = match head.find("answered in ") {
        Some(i) => {
            let rest = &head[i + "answered in ".len()..];
            let end = rest.find(['(', '.']).unwrap_or(rest.len());
            format!("Answered in {}", rest[..end].trim())
        }
        None => "Answered".into(),
    };
    if let Some(i) = head.find("(cost $") {
        let rest = &head[i + "(cost $".len()..];
        let n: String = rest.chars().take_while(|ch| ch.is_ascii_digit() || *ch == '.').collect();
        if !n.is_empty() {
            c.cost = Some(format!("${n}"));
        }
    }
    if let Some(i) = text.find("\nIts reply:\n\n") {
        c.reply = text[i + "\nIts reply:\n\n".len()..].to_string();
    }
    c
}

/// Fold in what the live list knows about the child: it wins while the child
/// runs, since a call that did not wait has said nothing since.
pub fn with_child(c: &mut DelegateCard, child: &str, tag: &DelegateTag, turn_started_ms: Option<i64>) {
    c.child = Some(child.into());
    if !tag.model.is_empty() {
        c.model = tag.model.clone();
    }
    c.branch = tag.branch.clone();
    match tag.state.as_str() {
        "running" => {
            c.phase = DelegatePhase::Working;
            c.status = "Working".into();
            c.since_ms = turn_started_ms;
        }
        "done" if matches!(c.phase, DelegatePhase::Detached | DelegatePhase::Starting) => {
            c.phase = DelegatePhase::Answered;
            c.status = "Answered".into();
        }
        "failed" | "stopped" if matches!(c.phase, DelegatePhase::Detached | DelegatePhase::Starting) => {
            c.phase = DelegatePhase::Failed;
            c.status = if tag.state == "failed" { "Failed".into() } else { "Stopped".into() };
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_the_servers_sentences() {
        let input = json!({"account": "Codex", "model": "gpt-6.3-astra", "task": "Read calc.py", "mode": "read"});
        let c = card("t1", &input, None);
        assert_eq!((c.phase, c.status.as_str(), c.edit), (DelegatePhase::Starting, "Starting", false));

        let ok = "Delegate d25 (Codex · gpt-6.3-astra, read) answered in 13s (cost $0.12; tokens 22.7k new, 0 cached, 340 out).\n\nIts reply:\n\nAll three functions raise.";
        let c = card("t1", &input, Some((ok, false)));
        assert_eq!((c.phase, c.status.as_str(), c.cost.as_deref(), c.reply.as_str()), (DelegatePhase::Answered, "Answered in 13s", Some("$0.12"), "All three functions raise."));

        let c = card("t1", &input, Some(("Delegate d (Codex, read) answered in 1m 4s.\n\nIts reply:\n\nok", false)));
        assert_eq!(c.status, "Answered in 1m 4s");

        let c = card("t1", &input, Some(("Codex is out of quota until Dec 12 18:00. Pick another account, or wait.", true)));
        assert_eq!((c.phase, c.status.as_str()), (DelegatePhase::Refused, "Not sent"));
        assert!(c.reason.starts_with("Codex is out of quota"));

        let c = card("t1", &input, Some(("Delegate d (Codex, read) was stopped after 4s: the session that asked for it was stopped.", true)));
        assert_eq!((c.status.as_str(), c.reason.as_str()), ("Stopped", "the session that asked for it was stopped."));

        let mut c = card("t1", &input, Some(("Started delegate d (Codex, read). It is working now; call delegate_status with this id to collect the answer.", false)));
        assert_eq!(c.phase, DelegatePhase::Detached);
        let tag = DelegateTag { account: "Codex".into(), model: "gpt-6.3-astra".into(), mode: "read".into(), state: "running".into(), ..Default::default() };
        with_child(&mut c, "child-1", &tag, Some(1000));
        assert_eq!((c.phase, c.since_ms, c.child.as_deref()), (DelegatePhase::Working, Some(1000), Some("child-1")));
    }
}
