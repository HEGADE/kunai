// Polls the server's lists on a background thread: live sessions every couple
// of seconds (a session's state and turn clock live there), Recent, stats and
// the account's quota less often. The web client polls the same endpoints.

use super::rest::Client;
use super::wire::{HistoryEntry, Meta, Stats, Usage};
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use std::time::{Duration, Instant};

pub enum ListUpdate {
    Sessions(Vec<Meta>),
    History(Vec<HistoryEntry>),
    Stats(Stats),
    Usage(Usage),
    /// The server could not be reached; the string says why.
    Offline(String),
}

const SESSIONS_EVERY: Duration = Duration::from_secs(2);
const HISTORY_EVERY: Duration = Duration::from_secs(20);
const STATS_EVERY: Duration = Duration::from_secs(60);
const USAGE_EVERY: Duration = Duration::from_secs(60);

/// Starts polling. It stops by itself once the receiver is dropped. `refresh`
/// asks for an immediate round (after creating or resuming a session).
pub fn start(client: Client) -> (UnboundedReceiver<ListUpdate>, std::sync::mpsc::Sender<()>) {
    let (tx, rx) = unbounded();
    let (kick_tx, kick_rx) = std::sync::mpsc::channel::<()>();
    std::thread::Builder::new()
        .name("kunai-poll".into())
        .spawn(move || {
            let long_ago = Instant::now() - Duration::from_secs(3600);
            let (mut history_at, mut stats_at, mut usage_at) = (long_ago, long_ago, long_ago);
            loop {
                if tx.is_closed() {
                    return;
                }
                match client.sessions() {
                    Ok(s) => {
                        let _ = tx.unbounded_send(ListUpdate::Sessions(s));
                        if history_at.elapsed() >= HISTORY_EVERY {
                            if let Ok(h) = client.history(60) {
                                let _ = tx.unbounded_send(ListUpdate::History(h));
                            }
                            history_at = Instant::now();
                        }
                        if stats_at.elapsed() >= STATS_EVERY {
                            if let Ok(st) = client.stats() {
                                let _ = tx.unbounded_send(ListUpdate::Stats(st));
                            }
                            stats_at = Instant::now();
                        }
                        if usage_at.elapsed() >= USAGE_EVERY {
                            // Slow on the server (it shells `claude /usage`), and
                            // cached there for a minute.
                            if let Ok(u) = client.usage() {
                                let _ = tx.unbounded_send(ListUpdate::Usage(u));
                            }
                            usage_at = Instant::now();
                        }
                    }
                    Err(e) => {
                        let _ = tx.unbounded_send(ListUpdate::Offline(format!("{e:#}")));
                    }
                }
                // A kick refreshes everything except the slow quota read.
                if kick_rx.recv_timeout(SESSIONS_EVERY).is_ok() {
                    while kick_rx.try_recv().is_ok() {}
                    history_at = long_ago;
                }
            }
        })
        .expect("spawn poll thread");
    (rx, kick_tx)
}
