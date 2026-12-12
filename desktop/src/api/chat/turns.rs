// The conversation's turns, built from the session's items and kept between
// builds (see TurnCache). A streamed token changes only the streaming text, so
// the finished turns are built once per change to the items rather than once
// per token.

use super::{ChatState, Item, TurnStats, file_diffs, fmt_duration, footer, loop_divider, push_text};
use crate::model::{Block, Divider, FileChip, Turn, UserMessage};
use serde_json::Value;

/// The turns built from `items`, kept between builds. A streamed reply only
/// changes the streaming text, and rebuilding every finished turn (its steps,
/// diffs and footer) for each token made a token cost the whole session.
#[derive(Debug)]
pub(super) struct TurnCache {
    /// `ChatState::version` and the provider flag it was built at.
    pub(super) version: u64,
    pub(super) provider: bool,
    /// Every turn but the last, finished: nothing can change them while `version` holds.
    pub(super) done: Vec<Turn>,
    /// The last turn as built from the items, not yet finished, since the
    /// streaming text may join it and whether it is in flight is a property
    /// of the moment; with its edits and stats.
    pub(super) last: Option<(Turn, Vec<(String, Value)>, Option<TurnStats>)>,
    /// Whether that last turn can still take assistant text.
    pub(super) open: bool,
}

impl ChatState {
    /// The turns the items make, every one but the last finished (see TurnCache).
    pub(super) fn build_turns(&self, provider: bool) -> TurnCache {
        let mut turns: Vec<Turn> = Vec::new();
        let mut edits: Vec<Vec<(String, Value)>> = Vec::new();
        let mut stats: Vec<Option<TurnStats>> = Vec::new();
        // Whether the last turn can still take assistant messages: a divider
        // closes it, so what Claude says next is a turn of its own.
        let mut open = false;
        for item in &self.items {
            match item {
                Item::User { key, text, attachments, seq } => {
                    turns.push(Turn {
                        user: Some(UserMessage {
                            text: text.clone(),
                            attachments: attachments
                                .iter()
                                .map(|a| FileChip {
                                    name: if a.name.is_empty() { a.id.clone() } else { a.name.clone() },
                                    media_type: a.media_type.clone(),
                                })
                                .collect(),
                        }),
                        key: *key,
                        seq: (*seq > 0).then_some(*seq),
                        ..Default::default()
                    });
                    edits.push(Vec::new());
                    stats.push(None);
                    open = true;
                }
                Item::Assistant { key, blocks, stats: st } => {
                    if !open {
                        turns.push(Turn { key: *key, ..Default::default() });
                        edits.push(Vec::new());
                        stats.push(None);
                        open = true;
                    }
                    let turn = turns.last_mut().unwrap();
                    let turn_edits = edits.last_mut().unwrap();
                    if let Some(st) = st {
                        turn.duration_ms = st.duration_ms;
                        *stats.last_mut().unwrap() = Some(st.clone());
                    }
                    for b in blocks {
                        match b.kind.as_str() {
                            "text" if !b.text.trim().is_empty() => push_text(&mut turn.blocks, &b.text),
                            "thinking" if !b.text.trim().is_empty() => turn.blocks.push(Block::Thinking(b.text.trim().to_string())),
                            "tool_use" => {
                                let input = b.input.clone().unwrap_or(Value::Null);
                                // A chart that rendered is part of the reply, at
                                // the place it was drawn; one in flight or refused
                                // stays an ordinary step.
                                if let Some(chart) = self.chart(&b.name, &input, &b.id) {
                                    turn.blocks.push(Block::Chart(chart));
                                    continue;
                                }
                                if let Some(card) = self.delegate(&b.name, &input, &b.id) {
                                    turn.blocks.push(Block::Delegate(card));
                                    continue;
                                }
                                let step = self.step(&b.name, &input, &b.id);
                                if matches!(b.name.as_str(), "Edit" | "MultiEdit" | "Write") {
                                    turn_edits.push((b.name.clone(), input));
                                }
                                match turn.blocks.last_mut() {
                                    Some(Block::Steps { steps, .. }) => steps.push(step),
                                    _ => turn.blocks.push(Block::Steps { summary: String::new(), steps: vec![step] }),
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Item::Compact { key, pre, post, trigger } => {
                    turns.push(Turn {
                        key: *key,
                        divider: Some(Divider::Compact { pre: *pre, post: *post, auto: trigger == "auto" }),
                        ..Default::default()
                    });
                    edits.push(Vec::new());
                    stats.push(None);
                    open = false;
                }
                Item::Loop { key, status } => {
                    turns.push(Turn { key: *key, divider: Some(loop_divider(status)), ..Default::default() });
                    edits.push(Vec::new());
                    stats.push(None);
                    open = false;
                }
                Item::Project { key, info } => {
                    turns.push(Turn {
                        key: *key,
                        divider: Some(Divider::Project { name: info.name.clone(), path: info.path.clone() }),
                        ..Default::default()
                    });
                    edits.push(Vec::new());
                    stats.push(None);
                    open = false;
                }
            }
        }
        let last = match (turns.pop(), edits.pop(), stats.pop()) {
            (Some(t), Some(e), Some(st)) => Some((t, e, st)),
            _ => None,
        };
        // A turn before the last is never in flight, whatever arrives next.
        for ((turn, turn_edits), st) in turns.iter_mut().zip(edits).zip(stats) {
            finish_turn(turn, turn_edits, st, false, provider);
        }
        TurnCache { version: self.version, provider, done: turns, last, open }
    }
}

/// Names a turn's step groups, and once it is over adds what it changed and
/// its footer.
pub(super) fn finish_turn(turn: &mut Turn, turn_edits: Vec<(String, Value)>, st: Option<TurnStats>, in_flight: bool, provider: bool) {
    let groups = turn.blocks.iter().filter(|b| matches!(b, Block::Steps { .. })).count();
    let n_blocks = turn.blocks.len();
    for (j, b) in turn.blocks.iter_mut().enumerate() {
        if let Block::Steps { summary, .. } = b {
            *summary = if in_flight && j + 1 == n_blocks {
                "Working".into()
            } else if let (Some(d), 1) = (turn.duration_ms, groups) {
                format!("Worked for {}", fmt_duration(d))
            } else {
                "Worked".into()
            };
        }
    }
    // What this turn changed, after the reply: the web's TurnChanges card,
    // fed from the turn's own Edit/Write inputs.
    if !in_flight {
        turn.blocks.extend(file_diffs(&turn_edits).into_iter().map(Block::Diff));
        if turn.divider.is_none() && !turn.blocks.is_empty() {
            turn.footer = footer(&turn.blocks, st.as_ref(), provider);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::ev;
    use crate::api::chat::ChatState;
    use std::collections::HashMap;

    // The finished turns are kept between builds so a token does not rebuild
    // the whole session. Whatever arrives, the kept turns must read exactly as
    // a build from scratch would, or the cache is a bug that shows old state.
    #[test]
    fn the_kept_turns_match_a_fresh_build_at_every_step() {
        let mut c = ChatState::new("s1");
        let fresh = |c: &ChatState| {
            *c.turn_cache.borrow_mut() = None;
            format!("{:?}", c.conversation(9_000, &HashMap::new()))
        };
        let steps = [
            r#"{"seq":0,"t":"hello","state":"idle","model":"claude-opus-4-8","high_seq":0}"#,
            r#"{"seq":1,"t":"user","text":"fix it"}"#,
            r#"{"seq":2,"t":"state","state":"running"}"#,
            r#"{"seq":0,"t":"delta","text":"Look"}"#,
            r#"{"seq":0,"t":"delta","text":"ing at it"}"#,
            r#"{"seq":3,"t":"assistant","blocks":[{"type":"tool_use","id":"t1","name":"Edit","input":{"file_path":"a.go","old_string":"a","new_string":"b"}}]}"#,
            r#"{"seq":4,"t":"tool_result","tool_use_id":"t1","content":"ok"}"#,
            r#"{"seq":0,"t":"delta","text":"Done"}"#,
            r#"{"seq":5,"t":"assistant","blocks":[{"type":"text","text":"Done."}]}"#,
            r#"{"seq":6,"t":"result","duration_ms":2000,"cost_usd":0.1}"#,
            r#"{"seq":7,"t":"state","state":"idle"}"#,
            r#"{"seq":8,"t":"compact","pre_tokens":9,"post_tokens":3}"#,
            r#"{"seq":0,"t":"delta","text":"After the boundary"}"#,
            r#"{"seq":9,"t":"user","text":"again"}"#,
        ];
        for json in steps {
            c.apply(ev(json), 9_000);
            let kept = format!("{:?}", c.conversation(9_000, &HashMap::new()));
            // Built twice from the same cache, then from nothing.
            let again = format!("{:?}", c.conversation(9_000, &HashMap::new()));
            assert_eq!(kept, again, "after {json}");
            assert_eq!(kept, fresh(&c), "after {json}");
        }
        // A model change can turn the footers' prices off: not a stale cache.
        c.model = "gpt-5.5".into();
        let kept = format!("{:?}", c.conversation(9_000, &HashMap::new()));
        assert_eq!(kept, fresh(&c));
    }
}
