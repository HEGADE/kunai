// The microphone, open only while the mic is held.
//
// A source runs on a thread of its own: it opens the device, hands back the
// queue its chunks arrive on, feeds that queue until told to stop, then
// sends the last partial chunk and closes the device. Stopping is dropping:
// `Capture::stop` waits for the device to be closed, so the system's
// "microphone in use" indicator goes out when the hold ends.
//
// On a Mac and on Windows the device is the system's audio input through
// cpal (CoreAudio and WASAPI, neither needing anything installed). On Linux it
// is the sound server's simple recording API, loaded at run time so the app
// builds without an audio development package. A fake source stands in for
// tests and screenshots.

use super::VoiceError;
use super::audio::{Chunk, Sink};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::JoinHandle;
use std::time::Duration;

/// Set once the system microphone has handed over real sound (any sample
/// that is not silence). A Mac fills a denied app's input with zeros rather
/// than failing, so sound is proof the permission is granted, whatever the
/// system's status query says.
static HEARD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether this run of the app has recorded real sound from the microphone.
pub fn heard() -> bool {
    HEARD.load(std::sync::atomic::Ordering::Relaxed)
}

pub trait Source: Send + 'static {
    /// Opens the device and feeds it until `stop`. Reports the queue (or why
    /// the device could not be opened) through `ready` exactly once.
    fn run(self: Box<Self>, stop: Arc<AtomicBool>, ready: SyncSender<Result<Receiver<Chunk>, VoiceError>>);
}

/// A running capture. Dropping it (or `stop`) closes the device.
pub struct Capture {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    pub fn start(source: Box<dyn Source>) -> Result<(Capture, Receiver<Chunk>), VoiceError> {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = sync_channel(1);
        let s = stop.clone();
        let thread = std::thread::Builder::new()
            .name("kunai-mic".into())
            .spawn(move || source.run(s, tx))
            .map_err(|e| VoiceError::NoMic(e.to_string()))?;
        let mut cap = Capture { stop, thread: Some(thread) };
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(chunks)) => Ok((cap, chunks)),
            Ok(Err(e)) => Err(e),
            Err(_) => {
                cap.stop();
                Err(VoiceError::NoMic("the microphone did not open".into()))
            }
        }
    }

    /// Closes the device; returns once it is closed and the last partial
    /// chunk has been queued.
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The system's default microphone.
pub fn system() -> Box<dyn Source> {
    Box::new(System)
}

struct System;

#[cfg(any(target_os = "macos", target_os = "windows"))]
impl Source for System {
    fn run(self: Box<Self>, stop: Arc<AtomicBool>, ready: SyncSender<Result<Receiver<Chunk>, VoiceError>>) {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        use cpal::{ErrorKind, SampleFormat};
        let fail = |e: VoiceError| {
            let _ = ready.send(Err(e));
        };
        let host = cpal::default_host();
        let Some(device) = host.default_input_device() else { return fail(VoiceError::NoMic("no microphone found".into())) };
        let config = match device.default_input_config() {
            Ok(c) => c,
            Err(e) if e.kind() == ErrorKind::PermissionDenied => return fail(VoiceError::MicDenied),
            Err(e) => return fail(VoiceError::NoMic(e.to_string())),
        };
        let format = config.sample_format();
        let stream_config: cpal::StreamConfig = config.into();
        let (sink, chunks) = Sink::new(stream_config.sample_rate, stream_config.channels);
        // Shared with the callback only so the last partial chunk can be
        // sent once the stream is closed; nothing else ever contends.
        let sink = Arc::new(std::sync::Mutex::new(sink));
        let cb_sink = sink.clone();
        // One reused buffer: it grows to the largest block the device hands
        // over, once, and no further.
        let mut scratch: Vec<f32> = Vec::new();
        let mut feed = move |samples: &mut dyn Iterator<Item = f32>| {
            scratch.clear();
            scratch.extend(samples);
            if !heard() && scratch.iter().any(|s| *s != 0.) {
                HEARD.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            if let Ok(mut s) = cb_sink.lock() {
                s.push(&scratch);
            }
        };
        let err = |e: cpal::Error| eprintln!("kunai: microphone: {e}");
        let built = match format {
            SampleFormat::F32 => device.build_input_stream(stream_config, move |d: &[f32], _: &_| feed(&mut d.iter().copied()), err, None),
            SampleFormat::I16 => {
                device.build_input_stream(stream_config, move |d: &[i16], _: &_| feed(&mut d.iter().map(|&s| s as f32 / 32768.)), err, None)
            }
            SampleFormat::I32 => device.build_input_stream(
                stream_config,
                move |d: &[i32], _: &_| feed(&mut d.iter().map(|&s| s as f32 / 2_147_483_648.)),
                err,
                None,
            ),
            SampleFormat::U16 => device.build_input_stream(
                stream_config,
                move |d: &[u16], _: &_| feed(&mut d.iter().map(|&s| (s as f32 - 32768.) / 32768.)),
                err,
                None,
            ),
            other => return fail(VoiceError::NoMic(format!("the microphone's format ({other}) is not supported"))),
        };
        let denied_or = |e: cpal::Error| if e.kind() == ErrorKind::PermissionDenied { VoiceError::MicDenied } else { VoiceError::NoMic(e.to_string()) };
        let stream = match built {
            Ok(s) => s,
            Err(e) => return fail(denied_or(e)),
        };
        if let Err(e) = stream.play() {
            return fail(denied_or(e));
        }
        if ready.send(Ok(chunks)).is_err() {
            return;
        }
        while !stop.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(15));
        }
        drop(stream);
        if let Ok(mut s) = sink.lock() {
            s.flush();
        }
    }
}

#[cfg(target_os = "linux")]
impl Source for System {
    fn run(self: Box<Self>, stop: Arc<AtomicBool>, ready: SyncSender<Result<Receiver<Chunk>, VoiceError>>) {
        super::pulse::run(stop, ready)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
impl Source for System {
    fn run(self: Box<Self>, _stop: Arc<AtomicBool>, ready: SyncSender<Result<Receiver<Chunk>, VoiceError>>) {
        let _ = ready.send(Err(VoiceError::NoMic("voice input is not available on this system yet".into())));
    }
}

/// A stand-in microphone: a voice-like signal (a tone whose loudness rises
/// and falls like syllables), or exact silence (what a microphone the system
/// refuses delivers).
pub struct Fake {
    pub silent: bool,
    /// Real time, or ten times faster (for tests).
    pub realtime: bool,
    /// Stop by itself after this many seconds of audio.
    pub limit_secs: Option<f32>,
}

impl Source for Fake {
    fn run(self: Box<Self>, stop: Arc<AtomicBool>, ready: SyncSender<Result<Receiver<Chunk>, VoiceError>>) {
        const RATE: u32 = 48_000;
        const BLOCK: usize = 480; // 10 ms
        let (mut sink, chunks) = Sink::new(RATE, 2);
        if ready.send(Ok(chunks)).is_err() {
            return;
        }
        let mut block = vec![0f32; BLOCK * 2];
        let mut n: u64 = 0;
        while !stop.load(Ordering::SeqCst) {
            if let Some(limit) = self.limit_secs
                && n as f32 / RATE as f32 >= limit
            {
                break;
            }
            for f in 0..BLOCK {
                let t = (n + f as u64) as f32 / RATE as f32;
                let s = if self.silent {
                    0.
                } else {
                    let syllable = (t * 2. * std::f32::consts::PI * 3.1).sin().abs();
                    let breath = 0.35 + 0.65 * (t * 2. * std::f32::consts::PI * 0.37).sin().abs();
                    (t * 2. * std::f32::consts::PI * 220.).sin() * 0.6 * syllable * breath
                };
                block[2 * f] = s;
                block[2 * f + 1] = s;
            }
            n += BLOCK as u64;
            if !sink.push(&block) {
                return;
            }
            std::thread::sleep(Duration::from_millis(if self.realtime { 10 } else { 1 }));
        }
        sink.flush();
    }
}
