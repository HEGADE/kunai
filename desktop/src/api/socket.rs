// One session's WebSocket, on a thread of its own.
//
// The thread owns the connection and the sequence bookkeeping: it remembers the
// last seq it delivered, reconnects with `?since=<seq>` after a drop (so a gap
// is replayed and nothing is duplicated), and backs off like the web client
// does. The UI never blocks on it: updates arrive on an async channel the shell
// awaits from `cx.spawn`, and commands go in on a std channel the thread drains
// between reads.

use super::rest::Client;
use super::wire::{AppEvent, Command};
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use std::collections::VecDeque;
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::Duration;
use tungstenite::Message;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnStatus {
    Connecting,
    Online,
    /// Cannot reach it right now; retrying.
    Offline,
    /// The session does not exist on the server any more (404); not retrying.
    Gone,
}

pub enum SocketUpdate {
    Status(ConnStatus),
    Event(Box<AppEvent>),
}

/// A handle to a session's socket thread. Dropping it closes the socket.
pub struct SessionSocket {
    cmds: Sender<Command>,
    stop: Arc<AtomicBool>,
}

impl SessionSocket {
    pub fn open(client: &Client, id: &str) -> (SessionSocket, UnboundedReceiver<SocketUpdate>) {
        let (cmd_tx, cmd_rx) = channel();
        let (up_tx, up_rx) = unbounded();
        let stop = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            client: client.clone(),
            id: id.to_string(),
            cmds: cmd_rx,
            out: up_tx,
            stop: stop.clone(),
            last_seq: 0,
            epoch: String::new(),
            outbox: VecDeque::new(),
        };
        std::thread::Builder::new()
            .name(format!("kunai-ws-{id}"))
            .spawn(move || worker.run())
            .expect("spawn socket thread");
        (SessionSocket { cmds: cmd_tx, stop }, up_rx)
    }

    /// Queue a command. Sent at once when connected, else on reconnect.
    pub fn send(&self, cmd: Command) {
        let _ = self.cmds.send(cmd);
    }
}

impl Drop for SessionSocket {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

struct Worker {
    client: Client,
    id: String,
    cmds: Receiver<Command>,
    out: UnboundedSender<SocketUpdate>,
    stop: Arc<AtomicBool>,
    last_seq: u64,
    epoch: String,
    outbox: VecDeque<Command>,
}

enum Ended {
    /// Reconnect after a backoff.
    Dropped,
    /// Stop for good (closed by the app, or the session is gone).
    Stop,
}

const READ_SLICE: Duration = Duration::from_millis(80);

impl Worker {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || self.out.is_closed()
    }

    fn emit(&self, u: SocketUpdate) {
        let _ = self.out.unbounded_send(u);
    }

    /// Moves pending commands into the outbox. False when the handle is gone.
    fn drain_commands(&mut self) -> bool {
        loop {
            match self.cmds.try_recv() {
                Ok(c) => self.outbox.push_back(c),
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
    }

    fn run(mut self) {
        let mut retries: u32 = 0;
        loop {
            if self.stopped() {
                return;
            }
            self.emit(SocketUpdate::Status(if retries == 0 { ConnStatus::Connecting } else { ConnStatus::Offline }));
            match self.session(&mut retries) {
                Ended::Stop => return,
                Ended::Dropped => {}
            }
            self.emit(SocketUpdate::Status(ConnStatus::Offline));
            retries = retries.saturating_add(1);
            // The web client's backoff: 2s, 4s, 8s, capped at 12s.
            let delay = Duration::from_millis((1000u64 << retries.min(4)).min(12_000));
            let mut waited = Duration::ZERO;
            while waited < delay {
                if self.stopped() || !self.drain_commands() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
                waited += Duration::from_millis(100);
            }
        }
    }

    fn connect(&self) -> Result<(tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<TcpStream>>, TcpStream), Ended> {
        let url = self.client.socket_url(&self.id, self.last_seq);
        let authority = url.split("://").nth(1).and_then(|r| r.split('/').next()).unwrap_or("");
        let default_port = if url.starts_with("wss://") { 443 } else { 80 };
        let addr = if authority.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok()) {
            authority.to_string()
        } else {
            format!("{authority}:{default_port}")
        };
        let Some(sock) = addr.to_socket_addrs().ok().and_then(|mut a| a.next()) else {
            return Err(Ended::Dropped);
        };
        let tcp = TcpStream::connect_timeout(&sock, Duration::from_secs(8)).map_err(|_| Ended::Dropped)?;
        let _ = tcp.set_nodelay(true);
        let handle = tcp.try_clone().map_err(|_| Ended::Dropped)?;
        // The handshake is bounded too, or a server that accepts and never
        // answers would wedge this thread.
        let _ = handle.set_read_timeout(Some(Duration::from_secs(15)));
        match tungstenite::client_tls_with_config(url.as_str(), tcp, None, None) {
            Ok((ws, _)) => Ok((ws, handle)),
            Err(tungstenite::HandshakeError::Failure(tungstenite::Error::Http(res))) if res.status().as_u16() == 404 => {
                self.emit(SocketUpdate::Status(ConnStatus::Gone));
                Err(Ended::Stop)
            }
            Err(_) => Err(Ended::Dropped),
        }
    }

    fn session(&mut self, retries: &mut u32) -> Ended {
        let (mut ws, handle) = match self.connect() {
            Ok(c) => c,
            Err(e) => return e,
        };
        // Short reads let this one thread also send: between reads it drains
        // the command channel.
        let _ = handle.set_read_timeout(Some(READ_SLICE));
        *retries = 0;
        self.emit(SocketUpdate::Status(ConnStatus::Online));
        loop {
            if self.stopped() || !self.drain_commands() {
                let _ = ws.close(None);
                let _ = ws.flush();
                return Ended::Stop;
            }
            while let Some(cmd) = self.outbox.front() {
                let Ok(json) = serde_json::to_string(cmd) else {
                    self.outbox.pop_front();
                    continue;
                };
                if ws.send(Message::text(json)).is_err() {
                    return Ended::Dropped;
                }
                self.outbox.pop_front();
            }
            match ws.read() {
                Ok(Message::Text(t)) => {
                    let Ok(ev) = AppEvent::parse(t.as_str()) else { continue };
                    if ev.t == "hello" && !ev.epoch.is_empty() {
                        // A respawn restarts numbering at 1: what we hold belongs
                        // to the previous process, so forget its seqs.
                        if !self.epoch.is_empty() && self.epoch != ev.epoch {
                            self.last_seq = 0;
                        }
                        self.epoch = ev.epoch.clone();
                    }
                    // Replayed backlog can overlap what was already delivered.
                    if ev.seq != 0 {
                        if ev.seq <= self.last_seq {
                            continue;
                        }
                        self.last_seq = ev.seq;
                    }
                    self.emit(SocketUpdate::Event(Box::new(ev)));
                }
                Ok(Message::Close(_)) => return Ended::Dropped,
                Ok(_) => {}
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(_) => return Ended::Dropped,
            }
        }
    }
}
