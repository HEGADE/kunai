// The app's few small sounds, made rather than shipped: each is a few lines
// of arithmetic run at the moment it is played, so there is no audio file
// whose licence anybody has to check.
//
// The only one so far is the welcome deck's swoosh: white noise through a
// band-pass filter whose centre sweeps down (about 2.5 kHz to 600 Hz), with
// a fast attack and a smooth exponential tail, peaking quietly (-18 dBFS).
//
// Playback is the audio stack the app already has: the sound server's simple
// API on Linux (the one the microphone uses, in its playback mode) and the
// system output through cpal on a Mac and on Windows. Always on a thread of
// its own, and silent on any failure: a sound is never worth an error.

use std::time::Duration;

/// How long the swoosh lasts.
pub const SWOOSH: Duration = Duration::from_millis(320);
/// Its loudest sample: -18 dBFS.
const PEAK: f32 = 0.126;

/// Plays the swoosh, unless the person turned sounds off. Returns at once.
pub fn swoosh() {
    if !crate::config::load().sounds {
        return;
    }
    let _ = std::thread::Builder::new().name("kunai-sound".into()).spawn(|| {
        if let Err(e) = play(swoosh_at) {
            eprintln!("kunai: sound: {e}");
        }
    });
}

/// The swoosh at a sample rate, mono, in -1..1.
pub fn swoosh_at(rate: u32) -> Vec<f32> {
    let n = (SWOOSH.as_secs_f32() * rate as f32) as usize;
    let mut out = Vec::with_capacity(n);
    // A small fixed-seed generator: the same swoosh every time.
    let mut seed: u32 = 0x9e37_79b9;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed as f32 / u32::MAX as f32) * 2. - 1.
    };
    // A state-variable band-pass, retuned every sample as the centre sweeps.
    let (mut low, mut band) = (0f32, 0f32);
    let damping = 1.1; // wide enough to sound like air rather than a whistle
    for i in 0..n {
        let t = i as f32 / n as f32;
        // Exponential sweep, so it falls evenly to the ear.
        let centre = 2500. * (600f32 / 2500.).powf(t);
        let f = 2. * (std::f32::consts::PI * centre / rate as f32).sin();
        let x = noise();
        low += f * band;
        let high = x - low - damping * band;
        band += f * high;
        // 12 ms attack, then a smooth exponential fall to silence.
        let secs = i as f32 / rate as f32;
        let attack = (secs / 0.012).min(1.);
        let release = (-5.5 * t).exp() * (1. - t).min(1.).powf(0.5);
        out.push(band * attack * release);
    }
    let peak = out.iter().fold(0f32, |m, s| m.max(s.abs()));
    if peak > 0. {
        let k = PEAK / peak;
        out.iter_mut().for_each(|s| *s *= k);
    }
    out
}

#[cfg(target_os = "linux")]
fn play(make: fn(u32) -> Vec<f32>) -> Result<(), String> {
    const RATE: u32 = 44_100;
    let pcm: Vec<i16> = make(RATE).iter().map(|s| (s.clamp(-1., 1.) * 32767.) as i16).collect();
    crate::voice::pulse::play(&pcm, RATE)
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn play(make: fn(u32) -> Vec<f32>) -> Result<(), String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::SampleFormat;
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or("no sound output")?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let format = config.sample_format();
    let stream_config: cpal::StreamConfig = config.into();
    let channels = stream_config.channels.max(1) as usize;
    let clip = make(stream_config.sample_rate);
    let mut at = 0usize;
    // One frame per clip sample, the same sample on every channel, then
    // silence until the stream is dropped.
    let mut next = move || {
        let s = clip.get(at).copied().unwrap_or(0.);
        at += 1;
        s
    };
    let err = |e: cpal::Error| eprintln!("kunai: sound: {e}");
    let stream = match format {
        SampleFormat::F32 => device.build_output_stream(
            stream_config,
            move |d: &mut [f32], _: &_| {
                for frame in d.chunks_mut(channels) {
                    let s = next();
                    frame.iter_mut().for_each(|x| *x = s);
                }
            },
            err,
            None,
        ),
        SampleFormat::I16 => device.build_output_stream(
            stream_config,
            move |d: &mut [i16], _: &_| {
                for frame in d.chunks_mut(channels) {
                    let s = (next().clamp(-1., 1.) * 32767.) as i16;
                    frame.iter_mut().for_each(|x| *x = s);
                }
            },
            err,
            None,
        ),
        other => return Err(format!("the output's format ({other}) is not supported")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    std::thread::sleep(SWOOSH + Duration::from_millis(150));
    drop(stream);
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn play(_: fn(u32) -> Vec<f32>) -> Result<(), String> {
    Err("no sound output on this system".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_swoosh_is_short_quiet_and_fades_out() {
        let s = swoosh_at(44_100);
        assert_eq!(s.len(), (SWOOSH.as_secs_f32() * 44_100.) as usize);
        let peak = s.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!((peak - PEAK).abs() < 1e-4, "peak {peak}");
        // It starts from silence and ends in it: no click either side.
        assert!(s[0].abs() < 0.01);
        let tail = &s[s.len() - 200..];
        assert!(tail.iter().all(|x| x.abs() < 0.01));
        // Most of its energy is early: it is a swoosh, not a hiss.
        let energy = |part: &[f32]| part.iter().map(|x| x * x).sum::<f32>();
        let half = s.len() / 2;
        assert!(energy(&s[..half]) > 2. * energy(&s[half..]));
    }
}
