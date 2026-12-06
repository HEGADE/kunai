// Counters for measuring how much work the app does, off unless
// KUNAI_DESKTOP_PERF is set. With it set, a background thread prints one line
// a second: how many times each counted thing happened in that second, and
// the process's resident memory. Counting is a relaxed atomic add, so leaving
// the calls in costs nothing worth measuring whether it is on or not.
//
// It exists because the questions it answers ("does an idle window redraw?",
// "how many times does a streaming reply rebuild the conversation?") cannot
// be answered by looking at the code: a timer three files away decides them.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy)]
pub enum Counter {
    /// The main window's Shell rendered.
    ShellRender,
    /// The conversation view rendered.
    ConversationRender,
    /// A conversation view model was built from a session's state.
    BuildConversation,
    /// A row of the conversation log was rendered.
    RowRender,
    /// Markdown text was parsed (a cache miss).
    MarkdownParse,
    /// Microseconds spent building conversation view models.
    BuildMicros,
    /// Microseconds spent handing one to the conversation view.
    SetMicros,
}

const N: usize = 7;
const NAMES: [&str; N] = ["shell", "conv", "build", "rows", "md", "build_us", "set_us"];
static COUNTS: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];

/// Whether KUNAI_DESKTOP_PERF is set. Read once.
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KUNAI_DESKTOP_PERF").is_some())
}

pub fn count(c: Counter) {
    add(c, 1);
    if matches!(c, Counter::ShellRender) && enabled() {
        first_frame();
    }
}

pub fn add(c: Counter, n: u64) {
    COUNTS[c as usize].fetch_add(n, Ordering::Relaxed);
}

/// Adds the microseconds since `start` to a timing counter.
pub fn since(c: Counter, start: std::time::Instant) {
    add(c, start.elapsed().as_micros() as u64);
}

/// The running total of one counter (for tests).
pub fn total(c: Counter) -> u64 {
    COUNTS[c as usize].load(Ordering::Relaxed)
}

/// Starts the once-a-second report, when asked for.
pub fn start() {
    if !enabled() {
        return;
    }
    let _ = STARTED.set(std::time::Instant::now());
    let _ = std::thread::Builder::new().name("kunai-perf".into()).spawn(|| {
        let start = std::time::Instant::now();
        let mut last = [0u64; N];
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let mut line = format!("[perf] t={:.0}s", start.elapsed().as_secs_f32());
            for (i, name) in NAMES.iter().enumerate() {
                let now = COUNTS[i].load(Ordering::Relaxed);
                line.push_str(&format!(" {name}={}", now - last[i]));
                last[i] = now;
            }
            if let Some(kb) = private_kb() {
                line.push_str(&format!(" private={}MB", kb / 1024));
            }
            eprintln!("{line}");
        }
    });
}

static STARTED: OnceLock<std::time::Instant> = OnceLock::new();

/// Says once how long the first frame took to build after start.
fn first_frame() {
    static FIRST: OnceLock<()> = OnceLock::new();
    if FIRST.set(()).is_ok()
        && let Some(s) = STARTED.get()
    {
        eprintln!("[perf] first frame built {}ms after start", s.elapsed().as_millis());
    }
}

/// Memory this process alone holds, in kB, where the system says (Linux):
/// private memory resident or swapped out, which is what a footprint counts.
/// Plain resident size misleads on a busy machine, where pages the app owns
/// are swapped out under somebody else's pressure.
fn private_kb() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let field = |name: &str| -> Option<u64> { s.lines().find(|l| l.starts_with(name))?.split_whitespace().nth(1)?.parse().ok() };
    Some(field("RssAnon:")? + field("VmSwap:").unwrap_or(0))
}
