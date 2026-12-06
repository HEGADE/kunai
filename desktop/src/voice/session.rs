// One hold of the mic, start to finish, on a thread of its own: open the
// microphone, connect, stream audio while held, then on release close the
// microphone, ask the server to finish, and wait briefly for the last words.
//
// The UI only ever sees `Event`s on a channel it drains on its own beat, and
// tells the thread what to do through `Hold::release` and `Hold::discard`.
// The microphone and the connection are both injectable, so the whole
// sequence runs in tests with a fake microphone and a scripted server.

use super::VoiceError;
use super::deepgram::{self, Connect, Msg, Polled, Transport};
use super::mic::{Capture, Source};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Debug, PartialEq)]
pub enum Event {
    /// The microphone is open and the server answered: words will come.
    Listening,
    /// How loud the last 50 ms were, 0..1.
    Level(f32),
    Interim(String),
    Final(String),
    Error(VoiceError),
    /// Nothing more will come.
    Done,
}

const RUN: u8 = 0;
const RELEASE: u8 = 1;
const DISCARD: u8 = 2;

/// How long to wait for the last words after release.
pub const FINISH_WAIT: Duration = Duration::from_millis(2000);
/// A microphone that has delivered nothing but exact zeros for this long is
/// one the system will not let us hear.
const SILENT_AFTER: Duration = Duration::from_millis(1500);

/// A running hold. Dropping it discards.
pub struct Hold {
    ctl: Arc<AtomicU8>,
    events: Receiver<Event>,
    thread: Option<JoinHandle<()>>,
}

impl Hold {
    pub fn start(source: Box<dyn Source>, connect: Connect) -> Hold {
        let ctl = Arc::new(AtomicU8::new(RUN));
        let (tx, events) = channel();
        let c = ctl.clone();
        let thread = std::thread::Builder::new().name("kunai-voice".into()).spawn(move || run(source, connect, c, tx)).ok();
        Hold { ctl, events, thread }
    }

    /// Stop listening and keep what was said.
    pub fn release(&self) {
        let _ = self.ctl.compare_exchange(RUN, RELEASE, Ordering::SeqCst, Ordering::SeqCst);
    }

    /// Stop listening and throw this hold away.
    pub fn discard(&self) {
        self.ctl.store(DISCARD, Ordering::SeqCst);
    }

    /// Everything that has happened since the last call.
    pub fn drain(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.discard();
        // The thread notices within one short read and exits on its own; it
        // is not joined here, so dropping never waits on the network.
        self.thread.take();
    }
}

fn run(source: Box<dyn Source>, connect: Connect, ctl: Arc<AtomicU8>, tx: Sender<Event>) {
    let send = |e: Event| {
        let _ = tx.send(e);
    };
    // The microphone first: speech while the connection is being made waits
    // in the (bounded) queue instead of being lost.
    let (mut capture, chunks) = match Capture::start(source) {
        Ok(c) => c,
        Err(e) => {
            send(Event::Error(e));
            return send(Event::Done);
        }
    };
    let mut transport = match connect() {
        Ok(t) => t,
        Err(e) => {
            capture.stop();
            send(Event::Error(e));
            return send(Event::Done);
        }
    };
    if ctl.load(Ordering::SeqCst) == DISCARD {
        return send(Event::Done);
    }
    send(Event::Listening);

    let started = Instant::now();
    let mut heard_sound = false;
    loop {
        let state = ctl.load(Ordering::SeqCst);
        if state == DISCARD {
            capture.stop();
            return send(Event::Done);
        }
        if state == RELEASE {
            break;
        }
        match chunks.recv_timeout(Duration::from_millis(10)) {
            Ok(chunk) => {
                heard_sound |= !chunk.zero;
                send(Event::Level(chunk.level));
                if let Err(e) = transport.send_audio(&chunk.pcm) {
                    capture.stop();
                    send(Event::Error(e));
                    return send(Event::Done);
                }
                // `chunk` is dropped here: audio is never kept once sent.
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if !heard_sound && started.elapsed() >= SILENT_AFTER {
            capture.stop();
            send(Event::Error(VoiceError::MicSilent));
            return send(Event::Done);
        }
        if let Err(e) = read_all(transport.as_mut(), &send) {
            capture.stop();
            send(Event::Error(e));
            return send(Event::Done);
        }
    }

    // Released: close the microphone, send what it still held, and ask the
    // server for the rest.
    capture.stop();
    for chunk in chunks.try_iter() {
        if transport.send_audio(&chunk.pcm).is_err() {
            break;
        }
    }
    if transport.finish().is_ok() {
        let deadline = Instant::now() + FINISH_WAIT;
        while Instant::now() < deadline && ctl.load(Ordering::SeqCst) != DISCARD {
            match transport.poll() {
                Ok(Polled::Message(m)) => {
                    if !deliver(&m, &send) {
                        break;
                    }
                }
                Ok(Polled::Idle) => {}
                Ok(Polled::Closed) | Err(_) => break,
            }
        }
    }
    send(Event::Done);
}

/// Reads every message waiting. Errors only on a broken connection.
fn read_all(t: &mut dyn Transport, send: &impl Fn(Event)) -> Result<(), VoiceError> {
    loop {
        match t.poll()? {
            Polled::Message(m) => {
                deliver(&m, send);
            }
            Polled::Idle => return Ok(()),
            Polled::Closed => return Err(VoiceError::Network("the speech service closed the connection".into())),
        }
    }
}

/// Passes a server message on. False once the stream is complete.
fn deliver(m: &str, send: &impl Fn(Event)) -> bool {
    match deepgram::parse(m) {
        Msg::Words { text, is_final: true } => send(Event::Final(text)),
        Msg::Words { text, is_final: false } => send(Event::Interim(text)),
        Msg::Metadata => return false,
        Msg::Error(e) => eprintln!("kunai: voice: the speech service refused a message: {e}"),
        Msg::Other => {}
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::deepgram::{Scripted, results_json};
    use crate::voice::mic::Fake;
    use std::sync::Mutex;

    fn wait_done(h: &Hold, limit: Duration) -> Vec<Event> {
        let until = Instant::now() + limit;
        let mut all = Vec::new();
        while Instant::now() < until {
            let got = h.drain();
            let done = got.contains(&Event::Done);
            all.extend(got);
            if done {
                return all;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the hold never finished: {all:?}");
    }

    fn words(evs: &[Event]) -> Vec<&Event> {
        evs.iter().filter(|e| matches!(e, Event::Interim(_) | Event::Final(_))).collect()
    }

    #[test]
    fn a_hold_streams_then_finishes_with_the_last_words() {
        let script = vec![(0, results_json("hello", false)), (0, results_json("hello there", true))];
        let after = vec![results_json("general", true)];
        let connect: Connect = Box::new(move || Ok(Box::new(Scripted::new(script, after)) as Box<dyn Transport>));
        let h = Hold::start(Box::new(Fake { silent: false, realtime: true, limit_secs: None }), connect);
        std::thread::sleep(Duration::from_millis(300));
        h.release();
        let evs = wait_done(&h, Duration::from_secs(5));
        assert_eq!(evs.first(), Some(&Event::Listening));
        assert!(evs.iter().any(|e| matches!(e, Event::Level(l) if *l > 0.)));
        assert_eq!(
            words(&evs),
            vec![&Event::Interim("hello".into()), &Event::Final("hello there".into()), &Event::Final("general".into())]
        );
    }

    #[test]
    fn a_failed_connection_is_one_error_and_the_mic_is_closed() {
        let connect: Connect = Box::new(|| Err(VoiceError::BadKey));
        let h = Hold::start(Box::new(Fake { silent: false, realtime: true, limit_secs: None }), connect);
        let evs = wait_done(&h, Duration::from_secs(5));
        assert_eq!(evs, vec![Event::Error(VoiceError::BadKey), Event::Done]);
    }

    #[test]
    fn a_microphone_that_only_gives_silence_is_reported() {
        let connect: Connect = Box::new(|| Ok(Box::new(Scripted::new(vec![], vec![])) as Box<dyn Transport>));
        let h = Hold::start(Box::new(Fake { silent: true, realtime: true, limit_secs: None }), connect);
        let evs = wait_done(&h, Duration::from_secs(5));
        assert!(evs.contains(&Event::Error(VoiceError::MicSilent)), "{evs:?}");
    }

    #[test]
    fn discard_stops_without_waiting_for_the_server() {
        let connect: Connect = Box::new(|| Ok(Box::new(Scripted::new(vec![], vec![results_json("late", true)])) as Box<dyn Transport>));
        let h = Hold::start(Box::new(Fake { silent: false, realtime: true, limit_secs: None }), connect);
        std::thread::sleep(Duration::from_millis(100));
        h.discard();
        let evs = wait_done(&h, Duration::from_secs(2));
        assert!(words(&evs).is_empty(), "{evs:?}");
    }

    /// A server that counts what it was sent, shared with the test.
    struct Counting(Arc<Mutex<(usize, usize)>>, bool);
    impl Transport for Counting {
        fn send_audio(&mut self, pcm: &[u8]) -> Result<(), VoiceError> {
            let mut g = self.0.lock().unwrap();
            g.0 += 1;
            g.1 += pcm.len();
            Ok(())
        }
        fn finish(&mut self) -> Result<(), VoiceError> {
            self.1 = true;
            Ok(())
        }
        fn poll(&mut self) -> Result<Polled, VoiceError> {
            Ok(if self.1 { Polled::Closed } else { Polled::Idle })
        }
    }

    #[test]
    fn thirty_seconds_of_audio_streams_through_without_piling_up() {
        // Thirty seconds of audio pushed as fast as it can go: every chunk is
        // 50 ms and is sent, and nothing accumulates (the queue is bounded and
        // a sent chunk is dropped), so the whole 30 s arrives at the server.
        let seen = Arc::new(Mutex::new((0usize, 0usize)));
        let s = seen.clone();
        let connect: Connect = Box::new(move || Ok(Box::new(Counting(s, false)) as Box<dyn Transport>));
        let h = Hold::start(Box::new(Fake { silent: false, realtime: false, limit_secs: Some(30.) }), connect);
        // The fake microphone stops by itself at 30 s, which ends the hold
        // without a release, so Done can arrive inside this loop: keep what
        // is drained rather than throwing it away, or the wait below waits
        // for an event that already came.
        let until = Instant::now() + Duration::from_secs(20);
        let mut done = false;
        while !done && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
            done = h.drain().contains(&Event::Done);
        }
        if !done {
            h.release();
            wait_done(&h, Duration::from_secs(5));
        }
        let (frames, bytes) = *seen.lock().unwrap();
        assert_eq!(bytes, 30 * 32_000, "30 s of 16 kHz linear16");
        assert_eq!(frames, 600, "in 50 ms frames");
    }
}
