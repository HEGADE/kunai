// The microphone on Linux: the sound server's simple recording API
// (libpulse-simple, which PipeWire also provides), loaded at run time.
//
// Loading it rather than linking it means building needs no audio
// development package, and a machine without a sound server still starts the
// app: the mic just says it found no microphone. The server is asked for
// exactly what the recogniser takes (16 kHz mono 16-bit), so it does the
// resampling, and for 50 ms fragments, so a read returns promptly and a
// release is noticed within one.

use super::VoiceError;
use super::audio::{CHUNK_BYTES, Chunk, RATE, Sink};
use libloading::{Library, Symbol};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender};

#[repr(C)]
struct SampleSpec {
    format: c_int,
    rate: u32,
    channels: u8,
}

#[repr(C)]
struct BufferAttr {
    maxlength: u32,
    tlength: u32,
    prebuf: u32,
    minreq: u32,
    fragsize: u32,
}

const SAMPLE_S16LE: c_int = 3;
const STREAM_RECORD: c_int = 2;

type New = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    c_int,
    *const c_char,
    *const c_char,
    *const SampleSpec,
    *const c_void,
    *const BufferAttr,
    *mut c_int,
) -> *mut c_void;
type Read = unsafe extern "C" fn(*mut c_void, *mut c_void, usize, *mut c_int) -> c_int;
type Free = unsafe extern "C" fn(*mut c_void);
type StrError = unsafe extern "C" fn(c_int) -> *const c_char;

pub fn run(stop: Arc<AtomicBool>, ready: SyncSender<Result<Receiver<Chunk>, VoiceError>>) {
    // SAFETY: loading a system library by its soname; its initialisers are
    // the sound server client's own.
    let lib = match unsafe { Library::new("libpulse-simple.so.0") } {
        Ok(l) => l,
        Err(_) => {
            let _ = ready.send(Err(VoiceError::NoMic("no sound server to record from (libpulse-simple is not installed)".into())));
            return;
        }
    };
    // SAFETY: the signatures match <pulse/simple.h> and <pulse/error.h>.
    let syms: Result<(Symbol<New>, Symbol<Read>, Symbol<Free>), _> =
        unsafe { (|| Ok::<_, libloading::Error>((lib.get(b"pa_simple_new\0")?, lib.get(b"pa_simple_read\0")?, lib.get(b"pa_simple_free\0")?)))() };
    let Ok((new, read, free)) = syms else {
        let _ = ready.send(Err(VoiceError::NoMic("the sound server's recording library is incomplete".into())));
        return;
    };
    let strerror: Option<Symbol<StrError>> = unsafe { lib.get(b"pa_strerror\0").ok() };
    let describe = |code: c_int| -> String {
        match &strerror {
            // SAFETY: pa_strerror returns a static string or null.
            Some(f) => unsafe {
                let p = f(code);
                if p.is_null() { format!("error {code}") } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
            },
            None => format!("error {code}"),
        }
    };

    let spec = SampleSpec { format: SAMPLE_S16LE, rate: RATE, channels: 1 };
    let attr = BufferAttr { maxlength: u32::MAX, tlength: u32::MAX, prebuf: u32::MAX, minreq: u32::MAX, fragsize: CHUNK_BYTES as u32 };
    let mut code: c_int = 0;
    // SAFETY: every pointer is valid for the call; null picks the defaults.
    let handle = unsafe {
        new(
            std::ptr::null(),
            c"kunai".as_ptr(),
            STREAM_RECORD,
            std::ptr::null(),
            c"voice input".as_ptr(),
            &spec,
            std::ptr::null(),
            &attr,
            &mut code,
        )
    };
    if handle.is_null() {
        let _ = ready.send(Err(open_failure(code, || describe(code))));
        return;
    }
    let (mut sink, chunks) = Sink::new(RATE, 1);
    if ready.send(Ok(chunks)).is_ok() {
        let mut raw = vec![0u8; CHUNK_BYTES];
        let mut samples = vec![0f32; CHUNK_BYTES / 2];
        while !stop.load(Ordering::SeqCst) {
            // SAFETY: `raw` is CHUNK_BYTES long; the call fills exactly that.
            if unsafe { read(handle, raw.as_mut_ptr().cast(), raw.len(), &mut code) } < 0 {
                eprintln!("kunai: microphone: {}", describe(code));
                break;
            }
            for (s, b) in samples.iter_mut().zip(raw.chunks_exact(2)) {
                *s = i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.;
            }
            if !sink.push(&samples) {
                break;
            }
        }
        sink.flush();
    }
    // SAFETY: the handle came from pa_simple_new and is freed once.
    unsafe { free(handle) };
}

const STREAM_PLAYBACK: c_int = 1;
type Write = unsafe extern "C" fn(*mut c_void, *const c_void, usize, *mut c_int) -> c_int;
type Drain = unsafe extern "C" fn(*mut c_void, *mut c_int) -> c_int;

/// Plays a short mono clip through the same library's playback mode and
/// returns once it has been heard (or at once, with why, when it cannot be).
/// For the app's few small sounds (src/sound.rs); blocking, so call it from a
/// thread of its own.
pub fn play(samples: &[i16], rate: u32) -> Result<(), String> {
    // SAFETY: as in `run`.
    let lib = unsafe { Library::new("libpulse-simple.so.0") }.map_err(|_| "no sound server".to_string())?;
    // SAFETY: the signatures match <pulse/simple.h>.
    let (new, write, drain, free) = unsafe {
        (|| {
            Ok::<_, libloading::Error>((
                lib.get::<New>(b"pa_simple_new\0")?,
                lib.get::<Write>(b"pa_simple_write\0")?,
                lib.get::<Drain>(b"pa_simple_drain\0")?,
                lib.get::<Free>(b"pa_simple_free\0")?,
            ))
        })()
    }
    .map_err(|e| e.to_string())?;
    let spec = SampleSpec { format: SAMPLE_S16LE, rate, channels: 1 };
    let mut code: c_int = 0;
    // SAFETY: every pointer is valid for the call; null picks the defaults.
    let handle = unsafe {
        new(
            std::ptr::null(),
            c"kunai".as_ptr(),
            STREAM_PLAYBACK,
            std::ptr::null(),
            c"sound".as_ptr(),
            &spec,
            std::ptr::null(),
            std::ptr::null(),
            &mut code,
        )
    };
    if handle.is_null() {
        return Err(format!("could not open the sound output (error {code})"));
    }
    // SAFETY: the buffer is valid for its length in bytes; the handle is
    // freed once, after the drain.
    let ok = unsafe {
        write(handle, samples.as_ptr().cast(), std::mem::size_of_val(samples), &mut code) >= 0 && drain(handle, &mut code) >= 0
    };
    unsafe { free(handle) };
    if ok { Ok(()) } else { Err(format!("the sound server refused the clip (error {code})")) }
}

/// pa_simple_new's error codes that have a plainer answer than the library's
/// own words (<pulse/def.h>).
const PA_ERR_NOENTITY: c_int = 5;
const PA_ERR_CONNECTIONREFUSED: c_int = 6;

/// Why the microphone did not open, from the library's error code. On a
/// machine with no sound server the library says only "Connection refused",
/// which names neither the microphone nor what to do.
fn open_failure(code: c_int, describe: impl FnOnce() -> String) -> VoiceError {
    match code {
        PA_ERR_CONNECTIONREFUSED => VoiceError::NoSoundServer,
        PA_ERR_NOENTITY => VoiceError::NoDevice,
        _ => VoiceError::NoMic(format!("could not open the microphone: {}", describe())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_sound_server_or_device_is_said_plainly() {
        assert_eq!(open_failure(6, || "Connection refused".into()), VoiceError::NoSoundServer);
        assert_eq!(open_failure(5, || "No such entity".into()), VoiceError::NoDevice);
        let (s, _) = open_failure(6, String::new).explain();
        assert!(!s.contains("refused") && s.contains("No microphone found"), "{s}");
        assert_eq!(open_failure(9, || "Timeout".into()), VoiceError::NoMic("could not open the microphone: Timeout".into()));
    }
}
