// The reference subagent for --fixture: a running general-purpose agent about
// forty steps in, fed through ChatState as the wire frames a real one sends,
// so the panel drawn without a server is built by the same code as a live
// one. It reads real images from this checkout so its thumbnails draw.

use super::chat::ChatState;
use super::wire::AppEvent;
use crate::model::AgentTrace;
use serde_json::{Value, json};

const START: i64 = 1_780_000_000_000;

fn bash(desc: &str, cmd: &str) -> (&'static str, Value) {
    if desc.is_empty() { ("Bash", json!({ "command": cmd })) } else { ("Bash", json!({ "command": cmd, "description": desc })) }
}

pub fn trace(tool_use_id: &str) -> Option<AgentTrace> {
    if tool_use_id != "t-a1" {
        return None;
    }
    let repo = "/home/ninja/coding/kunai";
    let assets = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");
    let shots = [
        format!("{assets}/dmg/background.png"),
        format!("{assets}/dmg/background@2x.png"),
        format!("{assets}/AppIcon.iconset/icon_256x256.png"),
        format!("{assets}/AppIcon.iconset/icon_128x128.png"),
        format!("{assets}/AppIcon.iconset/icon_512x512.png"),
    ];
    // (tool, input) or prose, with its second from the agent's start.
    enum S {
        Say(&'static str),
        Do(&'static str, Value, Option<&'static str>),
    }
    let read = |p: &str| S::Do("Read", json!({ "file_path": p }), None);
    let run = |d: &str, c: &str| {
        let (t, v) = bash(d, c);
        S::Do(t, v, None)
    };
    let mut script = vec![
        S::Say("I'll start by reading how the desktop app finds a server on first run."),
        run("Fetch the latest nightly", "git fetch origin refs/heads/nightly:refs/remotes/origin/nightly"),
        run("List the desktop sources", "ls desktop desktop/src desktop/src/ui desktop/scripts"),
        read(&format!("{repo}/desktop/src/ui/conversation/cards.rs")),
        read(&format!("{repo}/desktop/src/ui/shell/sessions.rs")),
        read(&format!("{repo}/desktop/src/ui/shell/mod.rs")),
        read(&format!("{repo}/desktop/src/app.rs")),
        run("", "sed -n 80,250p README.md"),
        run("Show the local mode module", "sed -n 1,120p src/local/mod.rs"),
        run("Find the onboarding entry points", "grep -n \"fn run\\|onboard\" src/app.rs"),
        read(&format!("{repo}/desktop/src/drive.rs")),
        run("Check the build cache size", "du -sh desktop/target-switcher"),
        run("Build the desktop app", "LIBRARY_PATH=/home/ninja/apps/gpui-libs cargo build"),
        run("Build the server", "mkdir -p /tmp/fr && go build -o /tmp/fr/kunai ./cmd/kunai"),
        run("Which tools are on PATH", "which claude tailscale"),
        S::Say("Now set up case 1: empty machine."),
        run("Make a home with nothing installed", "mkdir -p /tmp/fr/home1 /tmp/fr/shots"),
        run("Write the screenshot helper", "cat > /tmp/fr/shot.sh <<'EOF'\nset -eu\nEOF"),
        run("Screenshot the first launch", "/tmp/fr/shot.sh /tmp/fr/home1 c1-01-launch.png"),
        read(&shots[0]),
        run("Screenshot after Continue", "/tmp/fr/shot.sh /tmp/fr/home1 c1-02.png"),
        read(&shots[1]),
        run("Screenshot the server step", "/tmp/fr/shot.sh /tmp/fr/home1 c1-03.png"),
        read(&shots[2]),
        run("Look for the missing CLI message", "grep -rn \"claude was not found\" internal/server"),
        run("Read the stats handler", "sed -n 1,80p internal/server/stats.go"),
        read(&format!("{repo}/internal/server/stats.go")),
        read(&format!("{repo}/internal/server/server.go")),
        run("Check the version probe", "grep -n claudeVersion internal/server/*.go"),
        run("Screenshot the error state", "/tmp/fr/shot.sh /tmp/fr/home1 c1-04.png"),
        read(&shots[3]),
        run("Ask the server what it sees", "curl -s http://127.0.0.1:18901/api/stats"),
        run("Show the probe's cache", "sed -n 200,240p internal/server/stats.go"),
        S::Do("Edit", json!({ "file_path": format!("{repo}/internal/server/server.go"), "old_string": "a", "new_string": "b" }), Some("String to replace not found in file.\nString: claudeVersion()")),
        S::Do("Edit", json!({ "file_path": format!("{repo}/internal/server/server.go"), "old_string": "v := claudeVersion()", "new_string": "v := claudeVersion()\nif v == \"\" {" }), None),
        run("Check server.go imports", "sed -n 1,30p internal/server/server.go"),
        S::Say("I'll put missingCLI in a small new file with a test."),
        S::Do("Write", json!({ "file_path": format!("{repo}/internal/server/missingcli.go"), "content": "package server\n" }), None),
        S::Do("Write", json!({ "file_path": format!("{repo}/internal/server/missingcli_test.go"), "content": "package server\n" }), None),
        run("Find claudeVersion cache vars", "grep -n \"versionCache\\|versionAt\" internal/server/*.go"),
        read(&shots[4]),
        run("Read cache var block", "sed -n 40,70p internal/server/stats.go"),
        run(
            "Make claudeVersion retry failures; build and test",
            "python3 - <<'EOF'\nimport re\nEOF\ngo test ./internal/server/ -run TestMissingCLI",
        ),
    ];
    let n = script.len() as i64;
    let mut c = ChatState::new("fixture");
    let ev = |v: Value| AppEvent::parse(&v.to_string()).ok();
    let elapsed = 471_000;
    let board = json!({ "seq": 1, "t": "hello", "high_seq": 0, "state": "running", "agents": [{
        "id": "a1", "tool_use_id": tool_use_id, "title": "Fresh-install first-run audit", "kind": "general-purpose",
        "elapsed_ms": elapsed, "started_at": START, "running": true, "tools": 0 }] });
    c.apply(ev(board)?, 0);
    let mut seq = 2;
    for (i, step) in script.drain(..).enumerate() {
        // Spread the steps over the run, the last one 28s before now.
        let at = START + 6_000 + (i as i64) * (elapsed - 34_000) / (n - 1);
        let ctx = 40_000 + (i as i64) * 3_200;
        match step {
            S::Say(text) => {
                c.apply(ev(json!({ "seq": seq, "t": "assistant", "parent_tool_use_id": tool_use_id, "at": at, "context_tokens": ctx,
                    "blocks": [{ "type": "text", "text": text }] }))?, 0);
            }
            S::Do(name, input, err) => {
                let id = format!("n{i}");
                c.apply(ev(json!({ "seq": seq, "t": "assistant", "parent_tool_use_id": tool_use_id, "at": at, "context_tokens": ctx,
                    "blocks": [{ "type": "tool_use", "id": id, "name": name, "input": input }] }))?, 0);
                if i + 1 < n as usize {
                    seq += 1;
                    let (content, is_error) = match err {
                        Some(e) => (e.to_string(), true),
                        None => ("ok".to_string(), false),
                    };
                    c.apply(ev(json!({ "seq": seq, "t": "tool_result", "tool_use_id": id, "parent_tool_use_id": tool_use_id,
                        "content": content, "is_error": is_error }))?, 0);
                }
            }
        }
        seq += 1;
    }
    c.agent_trace(tool_use_id)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_fixture_agent_is_running_with_a_summary() {
        let tr = super::trace("t-a1").expect("fixture trace");
        assert!(tr.running);
        let s = crate::api::tracesum::summarize(&tr);
        assert!(s.steps >= 40, "{} steps", s.steps);
        assert!(s.now.is_some());
        assert_eq!(s.changed.len(), 3);
        assert!(!s.images.is_empty());
        assert!(tr.context_tokens > 100_000);
    }
}
