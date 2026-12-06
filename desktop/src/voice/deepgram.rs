// Speech to text: Deepgram's live streaming API over a websocket.
//
// From their reference (developers.deepgram.com, /reference/speech-to-text/
// listen-streaming and the guides it links):
//   - wss://api.deepgram.com/v1/listen, authenticated with the header
//     "Authorization: Token <key>";
//   - raw audio must name its encoding and sample rate; we send linear16 at
//     16 kHz, one channel, as binary frames;
//   - interim_results=true sends a revised guess for the words since the last
//     final; is_final=true settles a segment (append it, then the next
//     interim starts after it); speech_final marks a pause and is not used
//     to build the text;
//   - endpointing is milliseconds of silence before a segment is finalised;
//   - {"type":"CloseStream"} makes the server finish what it has, send the
//     last results and a Metadata message, and close the socket.
//
// The transport is a trait so the session can be driven by a scripted fake.

use super::VoiceError;
use serde::Deserialize;
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;
use tungstenite::Message;
use tungstenite::client::IntoClientRequest;

const HOST: &str = "api.deepgram.com";

/// The listen URL with the options we use.
pub fn listen_url() -> String {
    format!(
        "wss://{HOST}/v1/listen?model=nova-3&language=en&encoding=linear16&sample_rate={}&channels=1\
         &interim_results=true&smart_format=true&punctuate=true&endpointing=300",
        super::audio::RATE
    )
}

/// One message from the server, reduced to what the box needs.
#[derive(Debug, PartialEq)]
pub enum Msg {
    /// Words for the current segment: settled when `is_final`.
    Words { text: String, is_final: bool },
    /// The summary sent last, after CloseStream.
    Metadata,
    /// The server could not use something we sent.
    Error(String),
    /// Anything else (SpeechStarted, UtteranceEnd, ...).
    Other,
}

#[derive(Deserialize)]
struct Raw {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    is_final: bool,
    channel: Option<Channel>,
    #[serde(default)]
    description: String,
}

#[derive(Deserialize)]
struct Channel {
    #[serde(default)]
    alternatives: Vec<Alternative>,
}

#[derive(Deserialize)]
struct Alternative {
    #[serde(default)]
    transcript: String,
}

pub fn parse(text: &str) -> Msg {
    let Ok(raw) = serde_json::from_str::<Raw>(text) else { return Msg::Other };
    match raw.kind.as_str() {
        "Results" => {
            let text = raw.channel.and_then(|c| c.alternatives.into_iter().next()).map(|a| a.transcript).unwrap_or_default();
            Msg::Words { text, is_final: raw.is_final }
        }
        "Metadata" => Msg::Metadata,
        "Error" => Msg::Error(raw.description),
        _ => Msg::Other,
    }
}

/// What a poll of the transport found.
#[derive(Debug, PartialEq)]
pub enum Polled {
    Message(String),
    /// Nothing yet.
    Idle,
    /// The server closed the stream.
    Closed,
}

pub trait Transport: Send {
    fn send_audio(&mut self, pcm: &[u8]) -> Result<(), VoiceError>;
    /// Asks the server to finish (CloseStream).
    fn finish(&mut self) -> Result<(), VoiceError>;
    /// Reads one message if one is waiting, without blocking for long.
    fn poll(&mut self) -> Result<Polled, VoiceError>;
}

/// Makes a connection; called on the session's thread.
pub type Connect = Box<dyn FnOnce() -> Result<Box<dyn Transport>, VoiceError> + Send>;

/// The real thing.
pub fn connect(key: String) -> Connect {
    Box::new(move || Ok(Box::new(Ws::open(&key, &listen_url())?) as Box<dyn Transport>))
}

struct Ws {
    ws: tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<TcpStream>>,
}

impl Ws {
    fn open(key: &str, url: &str) -> Result<Ws, VoiceError> {
        let addr = (HOST, 443)
            .to_socket_addrs()
            .map_err(|e| VoiceError::Network(e.to_string()))?
            .next()
            .ok_or_else(|| VoiceError::Network("no address for the speech service".into()))?;
        let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(6)).map_err(|e| VoiceError::Network(e.to_string()))?;
        let _ = tcp.set_nodelay(true);
        let handle = tcp.try_clone().map_err(|e| VoiceError::Network(e.to_string()))?;
        let _ = handle.set_read_timeout(Some(Duration::from_secs(8)));
        let _ = handle.set_write_timeout(Some(Duration::from_secs(8)));
        let mut req = url.into_client_request().map_err(|e| VoiceError::Other(e.to_string()))?;
        let auth = format!("Token {}", key.trim()).parse().map_err(|_| VoiceError::BadKey)?;
        req.headers_mut().insert("Authorization", auth);
        let ws = match tungstenite::client_tls_with_config(req, tcp, None, None) {
            Ok((ws, _)) => ws,
            Err(tungstenite::HandshakeError::Failure(tungstenite::Error::Http(res))) => return Err(refusal(res.status().as_u16())),
            Err(tungstenite::HandshakeError::Failure(e)) => return Err(VoiceError::Network(e.to_string())),
            Err(tungstenite::HandshakeError::Interrupted(_)) => return Err(VoiceError::Network("the connection stalled".into())),
        };
        // Short reads, so the one session thread can also send audio.
        let _ = handle.set_read_timeout(Some(Duration::from_millis(5)));
        Ok(Ws { ws })
    }
}

/// What an HTTP refusal of the handshake means for the person.
pub fn refusal(status: u16) -> VoiceError {
    match status {
        401 | 403 => VoiceError::BadKey,
        402 => VoiceError::Other("Deepgram says the account is out of credit".into()),
        429 => VoiceError::Other("Deepgram is limiting requests; try again in a moment".into()),
        s if s >= 500 => VoiceError::Network(format!("Deepgram answered {s}")),
        s => VoiceError::Other(format!("Deepgram answered {s}")),
    }
}

fn io(e: tungstenite::Error) -> VoiceError {
    VoiceError::Network(e.to_string())
}

impl Transport for Ws {
    fn send_audio(&mut self, pcm: &[u8]) -> Result<(), VoiceError> {
        self.ws.send(Message::binary(pcm.to_vec())).map_err(io)
    }

    fn finish(&mut self) -> Result<(), VoiceError> {
        self.ws.send(Message::text(r#"{"type":"CloseStream"}"#)).map_err(io)
    }

    fn poll(&mut self) -> Result<Polled, VoiceError> {
        match self.ws.read() {
            Ok(Message::Text(t)) => Ok(Polled::Message(t.as_str().to_string())),
            Ok(Message::Close(_)) => Ok(Polled::Closed),
            Ok(_) => Ok(Polled::Idle),
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => Ok(Polled::Idle),
            Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => Ok(Polled::Closed),
            Err(e) => Err(io(e)),
        }
    }
}

/// Settings' Test: whether Deepgram accepts the key, by opening a real
/// stream and closing it at once (nothing is sent, so nothing is billed).
pub fn check_key(key: &str) -> Result<(), VoiceError> {
    let mut ws = Ws::open(key, &listen_url())?;
    ws.finish()?;
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < deadline {
        match ws.poll() {
            Ok(Polled::Closed) | Err(_) => break,
            _ => {}
        }
    }
    Ok(())
}

/// A scripted server for tests and screenshots: messages released at their
/// time after connecting, and on finish the rest of the script at once.
pub struct Scripted {
    pub script: Vec<(u64, String)>,
    pub after_finish: Vec<String>,
    pub started: std::time::Instant,
    pub finished: bool,
    pub closed: bool,
    pub audio_bytes: usize,
}

impl Scripted {
    pub fn new(script: Vec<(u64, String)>, after_finish: Vec<String>) -> Self {
        Scripted { script, after_finish, started: std::time::Instant::now(), finished: false, closed: false, audio_bytes: 0 }
    }
}

/// A Results message as the server sends it.
pub fn results_json(text: &str, is_final: bool) -> String {
    serde_json::json!({
        "type": "Results",
        "channel_index": [0, 1],
        "duration": 1.0,
        "start": 0.0,
        "is_final": is_final,
        "speech_final": is_final,
        "channel": {"alternatives": [{"transcript": text, "confidence": 0.98, "words": []}]},
        "metadata": {"request_id": "r", "model_info": {"name": "general-nova-3", "version": "x", "arch": "nova-3"}, "model_uuid": "u"},
        "from_finalize": false
    })
    .to_string()
}

impl Transport for Scripted {
    fn send_audio(&mut self, pcm: &[u8]) -> Result<(), VoiceError> {
        self.audio_bytes += pcm.len();
        Ok(())
    }

    fn finish(&mut self) -> Result<(), VoiceError> {
        self.finished = true;
        Ok(())
    }

    fn poll(&mut self) -> Result<Polled, VoiceError> {
        if self.closed {
            return Ok(Polled::Closed);
        }
        if self.finished {
            if !self.after_finish.is_empty() {
                return Ok(Polled::Message(self.after_finish.remove(0)));
            }
            self.closed = true;
            return Ok(Polled::Message(r#"{"type":"Metadata","request_id":"r","duration":0.0,"channels":0}"#.into()));
        }
        let now = self.started.elapsed().as_millis() as u64;
        if self.script.first().is_some_and(|(at, _)| *at <= now) {
            return Ok(Polled::Message(self.script.remove(0).1));
        }
        std::thread::sleep(Duration::from_millis(5));
        Ok(Polled::Idle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_url_asks_for_what_we_send() {
        let u = listen_url();
        assert!(u.starts_with("wss://api.deepgram.com/v1/listen?"));
        for p in ["model=nova-3", "encoding=linear16", "sample_rate=16000", "channels=1", "interim_results=true", "smart_format=true", "punctuate=true"] {
            assert!(u.contains(p), "{p} missing from {u}");
        }
        assert!(!u.contains(' '));
    }

    #[test]
    fn results_parse_into_words() {
        // The documented shape of a live Results message.
        let interim = r#"{"type":"Results","channel_index":[0,1],"duration":1.98,"start":5.99,"is_final":false,"speech_final":false,
            "channel":{"alternatives":[{"transcript":"the first dial","confidence":0.92,"words":[
              {"word":"the","start":6.1,"end":6.2,"confidence":0.99,"punctuated_word":"the"}]}]},
            "metadata":{"request_id":"52cc0efe","model_info":{"name":"general-nova-3","version":"2024","arch":"nova-3"},"model_uuid":"e443"},
            "from_finalize":false}"#;
        assert_eq!(parse(interim), Msg::Words { text: "the first dial".into(), is_final: false });
        assert_eq!(parse(&results_json("Settled.", true)), Msg::Words { text: "Settled.".into(), is_final: true });
    }

    #[test]
    fn other_messages_are_recognised_or_ignored() {
        assert_eq!(parse(r#"{"type":"Metadata","request_id":"a","sha256":"b","created":"c","duration":0.0,"channels":0}"#), Msg::Metadata);
        assert_eq!(parse(r#"{"type":"SpeechStarted","channel":[0],"timestamp":9.54}"#), Msg::Other);
        assert_eq!(parse(r#"{"type":"UtteranceEnd","channel":[0,1],"last_word_end":2.39}"#), Msg::Other);
        assert_eq!(parse(r#"{"type":"Error","variant":"SchemaError","description":"bad message","message":"{}"}"#), Msg::Error("bad message".into()));
        assert_eq!(parse("not json"), Msg::Other);
        // A Results message with no alternatives is empty words, not a crash.
        assert_eq!(parse(r#"{"type":"Results","is_final":true,"channel":{"alternatives":[]}}"#), Msg::Words { text: String::new(), is_final: true });
    }

    #[test]
    fn handshake_refusals_say_what_to_fix() {
        assert_eq!(refusal(401), VoiceError::BadKey);
        assert_eq!(refusal(403), VoiceError::BadKey);
        assert!(matches!(refusal(503), VoiceError::Network(_)));
        assert!(matches!(refusal(402), VoiceError::Other(_)));
    }
}
