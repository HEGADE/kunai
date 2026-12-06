// Turning whatever the microphone gives (any rate, any number of channels)
// into what the recogniser takes: 16 kHz mono 16-bit PCM, in small chunks.
//
// Nothing here grows. The resampler carries a few numbers between calls, the
// chunker one buffer of a fixed size, and the queue to the network is
// bounded: if the network falls behind, the newest chunk is dropped rather
// than kept, so a stalled connection cannot fill memory.

use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};

/// The rate the recogniser is asked for.
pub const RATE: u32 = 16_000;
/// One chunk: 50 ms of audio.
pub const CHUNK_MS: u32 = 50;
pub const CHUNK_SAMPLES: usize = (RATE * CHUNK_MS / 1000) as usize;
pub const CHUNK_BYTES: usize = CHUNK_SAMPLES * 2;
/// Chunks the queue to the network holds: two seconds, which covers the
/// connection being made while the first words are already spoken.
pub const QUEUE_CHUNKS: usize = 40;

/// 50 ms of 16 kHz mono linear16, with how loud it was.
pub struct Chunk {
    pub pcm: Vec<u8>,
    /// 0..1, for the waveform.
    pub level: f32,
    /// Every sample was exactly zero: what a microphone the system will not
    /// let us use delivers instead of an error.
    pub zero: bool,
}

/// Mixes to mono and resamples to `RATE`, carrying its position between
/// calls so a stream cut into arbitrary blocks comes out the same.
pub struct Resampler {
    channels: usize,
    /// Input samples per output sample.
    step: f64,
    // Downsampling: a box average over each output sample's span of input.
    acc: f64,
    filled: f64,
    // Upsampling: linear interpolation.
    prev: f32,
    t: f64,
}

impl Resampler {
    pub fn new(in_rate: u32, channels: u16) -> Self {
        Resampler {
            channels: channels.max(1) as usize,
            step: in_rate.max(1) as f64 / RATE as f64,
            acc: 0.,
            filled: 0.,
            prev: 0.,
            t: 0.,
        }
    }

    /// Feeds interleaved frames; calls `out` once per output sample.
    pub fn push(&mut self, interleaved: &[f32], mut out: impl FnMut(f32)) {
        for frame in interleaved.chunks(self.channels) {
            let x = frame.iter().sum::<f32>() / frame.len() as f32;
            if self.step >= 1. {
                // Each input sample has weight 1; it may straddle two outputs.
                let mut left = 1.0f64;
                while left > 1e-12 {
                    let take = left.min(self.step - self.filled);
                    self.acc += x as f64 * take;
                    self.filled += take;
                    left -= take;
                    if self.filled >= self.step - 1e-9 {
                        out((self.acc / self.step) as f32);
                        self.acc = 0.;
                        self.filled = 0.;
                    }
                }
            } else {
                while self.t <= 1. {
                    out(self.prev + (x - self.prev) * self.t as f32);
                    self.t += self.step;
                }
                self.t -= 1.;
                self.prev = x;
            }
        }
    }
}

/// Packs 16 kHz samples into fixed-size linear16 chunks.
pub struct Chunker {
    buf: Vec<u8>,
    sum_sq: f64,
    nonzero: bool,
}

impl Default for Chunker {
    fn default() -> Self {
        Chunker { buf: Vec::with_capacity(CHUNK_BYTES), sum_sq: 0., nonzero: false }
    }
}

impl Chunker {
    /// Adds one sample; returns a chunk each time one fills.
    pub fn push(&mut self, s: f32) -> Option<Chunk> {
        let v = (s.clamp(-1., 1.) * i16::MAX as f32).round() as i16;
        self.buf.extend_from_slice(&v.to_le_bytes());
        self.sum_sq += (s as f64) * (s as f64);
        self.nonzero |= v != 0 || s != 0.;
        (self.buf.len() >= CHUNK_BYTES).then(|| self.take())
    }

    /// What is left, padded to nothing: the last partial chunk on release.
    pub fn flush(&mut self) -> Option<Chunk> {
        (!self.buf.is_empty()).then(|| self.take())
    }

    /// Bytes held between chunks (never more than one chunk).
    pub fn held(&self) -> usize {
        self.buf.capacity()
    }

    fn take(&mut self) -> Chunk {
        let n = (self.buf.len() / 2).max(1);
        let rms = (self.sum_sq / n as f64).sqrt() as f32;
        let pcm = std::mem::replace(&mut self.buf, Vec::with_capacity(CHUNK_BYTES));
        let zero = !self.nonzero;
        self.sum_sq = 0.;
        self.nonzero = false;
        Chunk { pcm, level: level_of(rms), zero }
    }
}

/// RMS to a 0..1 meter on a decibel scale: -50 dB is silent, 0 dB is full.
pub fn level_of(rms: f32) -> f32 {
    if rms <= 0. {
        return 0.;
    }
    ((20. * rms.log10() + 50.) / 50.).clamp(0., 1.)
}

/// Where a capture puts its audio: resampled, chunked, and queued with a
/// bound. Owned by the capture's callback.
pub struct Sink {
    resampler: Resampler,
    chunker: Chunker,
    tx: SyncSender<Chunk>,
    /// Chunks dropped because the queue was full.
    pub dropped: usize,
}

impl Sink {
    /// A sink for audio at `in_rate` with `channels`, and the queue's far end.
    pub fn new(in_rate: u32, channels: u16) -> (Sink, Receiver<Chunk>) {
        let (tx, rx) = sync_channel(QUEUE_CHUNKS);
        (Sink { resampler: Resampler::new(in_rate, channels), chunker: Chunker::default(), tx, dropped: 0 }, rx)
    }

    /// Feeds interleaved float samples. False once nobody is listening.
    pub fn push(&mut self, interleaved: &[f32]) -> bool {
        let Sink { resampler, chunker, tx, dropped } = self;
        let mut open = true;
        resampler.push(interleaved, |s| {
            if let Some(c) = chunker.push(s) {
                match tx.try_send(c) {
                    Ok(()) => {}
                    Err(TrySendError::Full(_)) => *dropped += 1,
                    Err(TrySendError::Disconnected(_)) => open = false,
                }
            }
        });
        open
    }

    /// The partial chunk at the end, so the last word is not cut off.
    pub fn flush(&mut self) {
        if let Some(c) = self.chunker.flush() {
            let _ = self.tx.try_send(c);
        }
    }

    pub fn held(&self) -> usize {
        self.chunker.held()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resample(in_rate: u32, channels: u16, input: &[f32], block: usize) -> Vec<f32> {
        let mut r = Resampler::new(in_rate, channels);
        let mut out = Vec::new();
        for b in input.chunks(block * channels as usize) {
            r.push(b, |s| out.push(s));
        }
        out
    }

    #[test]
    fn rates_come_out_at_sixteen_kilohertz() {
        for rate in [48_000u32, 44_100, 32_000, 16_000, 8_000] {
            let one_second = vec![0.25f32; rate as usize];
            let out = resample(rate, 1, &one_second, 480);
            assert!((out.len() as i64 - RATE as i64).abs() <= 1, "{rate} Hz gave {} samples", out.len());
            // A constant stays that constant.
            assert!(out.iter().skip(2).all(|s| (s - 0.25).abs() < 1e-4), "{rate} Hz changed the level");
        }
    }

    #[test]
    fn block_size_does_not_change_the_result() {
        let input: Vec<f32> = (0..44_100).map(|i| ((i as f32) * 0.013).sin() * 0.5).collect();
        let a = resample(44_100, 1, &input, 441);
        let b = resample(44_100, 1, &input, 37);
        assert_eq!(a.len(), b.len());
        assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-5));
    }

    #[test]
    fn stereo_is_mixed_to_mono() {
        // Left at 0.5, right at -0.5 cancels; both at 0.5 stays.
        let cancel: Vec<f32> = (0..32_000).flat_map(|_| [0.5f32, -0.5]).collect();
        assert!(resample(16_000, 2, &cancel, 160).iter().all(|s| s.abs() < 1e-6));
        let same: Vec<f32> = (0..32_000).flat_map(|_| [0.5f32, 0.5]).collect();
        let out = resample(16_000, 2, &same, 160);
        assert_eq!(out.len(), 32_000);
        assert!(out.iter().all(|s| (s - 0.5).abs() < 1e-6));
    }

    #[test]
    fn a_high_tone_is_damped_when_downsampling() {
        // 15 kHz at 48 kHz cannot be represented at 16 kHz; the box average
        // must not pass it through at full strength as an alias.
        let tone: Vec<f32> = (0..48_000).map(|i| (i as f32 * 2. * std::f32::consts::PI * 15_000. / 48_000.).sin()).collect();
        let out = resample(48_000, 1, &tone, 480);
        let peak = out.iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!(peak < 0.5, "alias peak {peak}");
    }

    #[test]
    fn chunks_are_fifty_milliseconds_of_linear16() {
        let mut c = Chunker::default();
        let mut chunks = Vec::new();
        for i in 0..(CHUNK_SAMPLES * 3 + 10) {
            if let Some(ch) = c.push(if i % 2 == 0 { 0.5 } else { -0.5 }) {
                chunks.push(ch);
            }
        }
        assert_eq!(chunks.len(), 3);
        assert!(chunks.iter().all(|ch| ch.pcm.len() == CHUNK_BYTES && !ch.zero));
        // Little-endian 16-bit: 0.5 -> 16384.
        assert_eq!(i16::from_le_bytes([chunks[0].pcm[0], chunks[0].pcm[1]]), 16384);
        let tail = c.flush().unwrap();
        assert_eq!(tail.pcm.len(), 20);
        assert!(c.flush().is_none());
        assert!(c.held() <= CHUNK_BYTES);
    }

    #[test]
    fn silence_is_flagged_and_level_follows_loudness() {
        let mut c = Chunker::default();
        let quiet = (0..CHUNK_SAMPLES).find_map(|_| c.push(0.)).unwrap();
        assert!(quiet.zero);
        assert_eq!(quiet.level, 0.);
        let loud = (0..CHUNK_SAMPLES).find_map(|_| c.push(0.8)).unwrap();
        assert!(!loud.zero);
        assert!(loud.level > 0.9);
        assert!(level_of(0.003) < level_of(0.03));
    }

    #[test]
    fn a_full_queue_drops_rather_than_grows() {
        let (mut sink, rx) = Sink::new(48_000, 1);
        // Ten seconds of audio with nobody reading.
        let block = vec![0.1f32; 480];
        for _ in 0..1000 {
            assert!(sink.push(&block));
        }
        assert_eq!(rx.try_iter().count(), QUEUE_CHUNKS);
        assert_eq!(sink.dropped, 200 - QUEUE_CHUNKS);
        assert!(sink.held() <= CHUNK_BYTES);
        drop(rx);
        assert!(!sink.push(&vec![0.1f32; 48_00]), "a closed queue says so");
    }
}
