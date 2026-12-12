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

/// How long to wait before the next round after `failures` failed in a row.
/// A machine that is down is asked less and less often, never less than every
/// `RETRY_MAX`, so one that comes back is seen within that; a kick (a session
/// started, the window refocused) asks at once regardless.
const RETRY_MAX: Duration = Duration::from_secs(15);

pub fn retry_after(failures: u32) -> Duration {
    if failures == 0 {
        return SESSIONS_EVERY;
    }
    let doubled = SESSIONS_EVERY.saturating_mul(1u32 << failures.min(8).saturating_sub(1));
    doubled.min(RETRY_MAX)
}

/// The slow lists' clocks, carried from one round to the next.
struct Clocks {
    history: Instant,
    stats: Instant,
    usage: Instant,
}

/// One round: the live list, and whichever slow list is due. Whether the
/// server answered.
fn round(client: &Client, tx: &futures::channel::mpsc::UnboundedSender<ListUpdate>, at: &mut Clocks) -> bool {
    match client.sessions() {
        Ok(s) => {
            let _ = tx.unbounded_send(ListUpdate::Sessions(s));
            if at.history.elapsed() >= HISTORY_EVERY {
                if let Ok(h) = client.history(60) {
                    let _ = tx.unbounded_send(ListUpdate::History(h));
                }
                at.history = Instant::now();
            }
            if at.stats.elapsed() >= STATS_EVERY {
                if let Ok(st) = client.stats() {
                    let _ = tx.unbounded_send(ListUpdate::Stats(st));
                }
                at.stats = Instant::now();
            }
            if at.usage.elapsed() >= USAGE_EVERY {
                // Slow on the server (it shells `claude /usage`), and
                // cached there for a minute.
                if let Ok(u) = client.usage() {
                    let _ = tx.unbounded_send(ListUpdate::Usage(u));
                }
                at.usage = Instant::now();
            }
            true
        }
        Err(e) => {
            let _ = tx.unbounded_send(ListUpdate::Offline(format!("{e:#}")));
            false
        }
    }
}

/// Starts polling. It stops by itself once the receiver is dropped, and for
/// nothing else: a machine that does not answer is asked again, backing off
/// (`retry_after`), for as long as the app wants it. `refresh` asks for an
/// immediate round (after creating or resuming a session).
pub fn start(client: Client) -> (UnboundedReceiver<ListUpdate>, std::sync::mpsc::Sender<()>) {
    let (tx, rx) = unbounded();
    let (kick_tx, kick_rx) = std::sync::mpsc::channel::<()>();
    std::thread::Builder::new()
        .name("kunai-poll".into())
        .spawn(move || {
            let long_ago = Instant::now() - Duration::from_secs(3600);
            let mut at = Clocks { history: long_ago, stats: long_ago, usage: long_ago };
            let mut failures: u32 = 0;
            loop {
                if tx.is_closed() {
                    return;
                }
                // A round that panics (a reply nobody expected) counts as a
                // failed one rather than ending the thread: a dead poller is
                // a machine that is never heard from again.
                let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| round(&client, &tx, &mut at)));
                if ok.unwrap_or(false) {
                    failures = 0;
                } else {
                    failures = failures.saturating_add(1);
                }
                // A kick refreshes everything except the slow quota read.
                let wait = retry_after(failures);
                match kick_rx.recv_timeout(wait) {
                    Ok(()) => {
                        while kick_rx.try_recv().is_ok() {}
                        at.history = long_ago;
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    // Nobody can kick any more; keep the pace rather than spin.
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => std::thread::sleep(wait),
                }
            }
        })
        .expect("spawn poll thread");
    (rx, kick_tx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answering_machine_is_asked_on_the_usual_beat() {
        assert_eq!(retry_after(0), SESSIONS_EVERY);
    }

    #[test]
    fn a_machine_that_does_not_answer_is_asked_less_often_but_never_given_up_on() {
        let waits: Vec<u64> = (1..=6).map(|n| retry_after(n).as_secs()).collect();
        assert_eq!(waits, vec![2, 4, 8, 15, 15, 15]);
        assert_eq!(retry_after(u32::MAX), RETRY_MAX, "a machine down for days is still asked");
    }

    #[test]
    fn a_poller_against_nothing_keeps_reporting_offline() {
        // Nothing listens on port 9 of loopback: every round fails at once.
        let (mut rx, kick) = start(Client::new("http://127.0.0.1:9"));
        for _ in 0..3 {
            let _ = kick.send(());
            let got = futures::executor::block_on(futures::StreamExt::next(&mut rx));
            assert!(matches!(got, Some(ListUpdate::Offline(_))), "the poller stopped reporting");
        }
    }
}
