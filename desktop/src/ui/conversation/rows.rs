// How a conversation becomes the list's rows: what each row is, who it is (for
// animating arrivals), and a signature of its content (for remeasuring only
// what changed).

use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum RowKind {
    /// Older turns are on disk: loads them, by itself at the top or on a click.
    Older,
    /// A session with nothing in it yet.
    Empty,
    Divider(usize),
    User(usize),
    Block { turn: usize, block: usize, first: bool },
    /// A turn's changed files, blocks `from..to` (all diffs, adjacent), as one
    /// list rather than a card each (changes.rs).
    Changes { turn: usize, from: usize, to: usize, first: bool },
    Footer(usize),
    /// The model's reasoning while it streams.
    Thinking,
    /// `avatar` when the running turn has no reply blocks yet.
    Live { avatar: bool },
    Queued(usize),
    /// The oldest ask waiting for you; the rest are counted on its card.
    Permission,
    End,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Row {
    pub(super) kind: RowKind,
    /// A hash of the content that sets the row's height, without its position,
    /// so rows that only moved (older turns paged in above) keep their
    /// measurement.
    pub(super) sig: u64,
}

/// Who a row is, as opposed to what it shows: the same reply stays the same
/// row while its text streams in, so it eases in once rather than on every
/// token. None for rows that should never animate.
pub(super) fn row_identity(c: &Conversation, kind: RowKind) -> Option<u64> {
    let turn_key = |i: usize| c.turns.get(i).map(|t| t.key);
    let id = match kind {
        RowKind::Older | RowKind::Empty | RowKind::End => return None,
        RowKind::Divider(i) => hash_of(|h| (1u8, turn_key(i)).hash(h)),
        RowKind::User(i) => hash_of(|h| (2u8, turn_key(i)).hash(h)),
        RowKind::Block { turn, block, .. } => hash_of(|h| (3u8, turn_key(turn), block).hash(h)),
        RowKind::Changes { turn, from, .. } => hash_of(|h| (10u8, turn_key(turn), from).hash(h)),
        RowKind::Footer(i) => hash_of(|h| (4u8, turn_key(i)).hash(h)),
        RowKind::Thinking => hash_of(|h| 5u8.hash(h)),
        RowKind::Live { .. } => hash_of(|h| 6u8.hash(h)),
        RowKind::Queued(i) => hash_of(|h| (8u8, c.queued.get(i).map(|q| q.id.clone())).hash(h)),
        RowKind::Permission => hash_of(|h| (9u8, c.pending.first().map(|p| p.id.clone())).hash(h)),
    };
    Some(id)
}

pub(super) fn hash_of(f: impl FnOnce(&mut DefaultHasher)) -> u64 {
    let mut h = DefaultHasher::new();
    f(&mut h);
    h.finish()
}

pub(super) fn block_sig(b: &Block, h: &mut DefaultHasher) {
    match b {
        Block::Text(s) => {
            0u8.hash(h);
            s.hash(h);
        }
        Block::Steps { summary, steps } => {
            1u8.hash(h);
            summary.hash(h);
            for s in steps {
                (s.kind, &s.verb, &s.target, &s.note, s.ok, &s.output).hash(h);
            }
        }
        Block::Diff(d) => {
            2u8.hash(h);
            (&d.path, d.added, d.removed, d.lines.len()).hash(h);
            for l in d.lines.iter().take(INLINE_DIFF) {
                l.hash(h);
            }
        }
        Block::Thinking(s) => {
            3u8.hash(h);
            s.hash(h);
        }
        Block::Chart(c) => {
            4u8.hash(h);
            (&c.id, &c.json).hash(h);
        }
        Block::Delegate(c) => {
            5u8.hash(h);
            c.hash(h);
        }
    }
}

/// The variant of a row kind, without the indices that locate it.
pub(super) fn kind_tag(k: &RowKind) -> u8 {
    match k {
        RowKind::Older => 0,
        RowKind::Empty => 1,
        RowKind::Divider(_) => 2,
        RowKind::User(_) => 3,
        RowKind::Block { first: true, .. } => 4,
        RowKind::Block { first: false, .. } => 5,
        RowKind::Footer(_) => 6,
        RowKind::Thinking => 7,
        RowKind::Live { avatar: true } => 8,
        RowKind::Live { avatar: false } => 9,
        RowKind::Queued(_) => 11,
        RowKind::Permission => 12,
        RowKind::End => 13,
        RowKind::Changes { first: true, .. } => 14,
        RowKind::Changes { first: false, .. } => 15,
    }
}

pub(super) fn build_rows(c: &Conversation) -> Vec<Row> {
    let mut rows = Vec::new();
    let row = |kind: RowKind, f: &dyn Fn(&mut DefaultHasher)| Row {
        kind,
        sig: hash_of(|h| {
            kind_tag(&kind).hash(h);
            f(h);
        }),
    };
    if c.more_history {
        rows.push(row(RowKind::Older, &|h| c.loading_older.hash(h)));
    }
    // A session that has nothing in it says where it is; only once the socket
    // has spoken (the cwd arrives with it), or a session still loading would
    // claim to be empty.
    if c.turns.is_empty() && !c.running && !c.cwd.is_empty() && c.pending.is_empty() {
        rows.push(row(RowKind::Empty, &|h| c.cwd.hash(h)));
    }
    for (ti, turn) in c.turns.iter().enumerate() {
        if let Some(d) = &turn.divider {
            rows.push(row(RowKind::Divider(ti), &|h| d.hash(h)));
        }
        if let Some(u) = &turn.user {
            rows.push(row(RowKind::User(ti), &|h| (&u.text, &u.attachments).hash(h)));
        }
        let mut bi = 0;
        while bi < turn.blocks.len() {
            // The files a turn changed come as a run of diffs: one row for
            // the run, so they read as one list.
            let to = bi + turn.blocks[bi..].iter().take_while(|b| matches!(b, Block::Diff(_))).count();
            if to > bi {
                let run = &turn.blocks[bi..to];
                rows.push(row(RowKind::Changes { turn: ti, from: bi, to, first: bi == 0 }, &|h| {
                    turn.key.hash(h);
                    for b in run {
                        block_sig(b, h);
                    }
                }));
                bi = to;
                continue;
            }
            let b = &turn.blocks[bi];
            rows.push(row(RowKind::Block { turn: ti, block: bi, first: bi == 0 }, &|h| {
                turn.key.hash(h);
                block_sig(b, h)
            }));
            bi += 1;
        }
        if let Some(f) = &turn.footer {
            rows.push(row(RowKind::Footer(ti), &|h| (turn.key, f, turn.seq).hash(h)));
        }
    }
    if let Some(th) = &c.thinking {
        rows.push(row(RowKind::Thinking, &|h| th.hash(h)));
    }
    if let Some(live) = &c.live {
        let avatar = c.turns.last().is_none_or(|t| t.blocks.is_empty());
        rows.push(row(RowKind::Live { avatar }, &|h| (&live.label, live.settled, live.done).hash(h)));
    }
    for (qi, q) in c.queued.iter().enumerate() {
        rows.push(row(RowKind::Queued(qi), &|h| q.text.hash(h)));
    }
    if let Some(p) = c.pending.first() {
        rows.push(row(RowKind::Permission, &|h| (&p.id, &p.title, &p.detail, c.pending.len()).hash(h)));
    }
    rows.push(row(RowKind::End, &|_| {}));
    rows
}
