//! Launch timing: every step from the process's start to the first page on screen, in µs.
//!
//! Rune records its own steps (`rune::marks`: the event loop, the window, the GPU, the first
//! frame); the app adds its own (`app.*`, `doc.*`, `page.first.*`). When the frame that first
//! shows page pixels is presented, and `<NAME>_LAUNCH_TRACE` names a file, one JSON line with all
//! marks is appended to it; `<NAME>_LAUNCH_EXIT=1` then exits (for `scripts/launch.sh`).

use crate::brand;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

/// When `main` began, and how long the process had run by then.
static BOOT: OnceLock<(rune::time::Instant, Duration)> = OnceLock::new();
/// The sequence number of the first drawn frame after page pixels were committed.
static PAGE_FRAME: AtomicU64 = AtomicU64::new(u64::MAX);
static WAITING: AtomicBool = AtomicBool::new(false);
static DONE: AtomicBool = AtomicBool::new(false);
/// The first page is on screen (or there is none to wait for): deferred work may start.
static SHOWN: (std::sync::Mutex<bool>, std::sync::Condvar) = (std::sync::Mutex::new(false), std::sync::Condvar::new());

pub fn page_shown() -> bool {
    *SHOWN.0.lock().unwrap()
}

/// Let deferred work go: the first page is on screen, or the launch has nothing to show.
pub fn release() {
    let mut s = SHOWN.0.lock().unwrap();
    if !*s {
        *s = true;
        SHOWN.1.notify_all();
        drop(s);
        mark("app.deferred.released");
    }
}

/// Block a worker until the first page is on screen (at most two seconds).
pub fn wait_page_shown() {
    let s = SHOWN.0.lock().unwrap();
    let _ = SHOWN.1.wait_timeout_while(s, Duration::from_secs(2), |shown| !*shown);
}

pub fn start() {
    let age = rune::process_age().unwrap_or_default();
    BOOT.get_or_init(|| (rune::time::now(), age));
    rune::marks::mark("main.entered");
}

pub fn mark(name: &'static str) {
    rune::marks::mark(name);
}

fn micros(at: rune::time::Instant) -> u128 {
    let Some(&(main_at, age)) = BOOT.get() else { return 0 };
    (age + at.saturating_duration_since(main_at)).as_micros()
}

/// The first page's pixels are in the view: the next drawn frame shows them.
pub fn page_committed() {
    if !WAITING.swap(true, Ordering::AcqRel) {
        mark("page.first.committed");
    }
}

pub fn on_encoded(f: &rune::FrameEncoded) {
    if WAITING.load(Ordering::Acquire) && f.outcome() == rune::FrameOutcome::Drawn && PAGE_FRAME.load(Ordering::Acquire) == u64::MAX {
        PAGE_FRAME.store(f.seq(), Ordering::Release);
        mark("page.first.encoded");
    }
}

pub fn on_presented(p: &rune::FramePresented) {
    if p.seq() != PAGE_FRAME.load(Ordering::Acquire) || DONE.swap(true, Ordering::AcqRel) {
        return;
    }
    mark("page.first.presented.callback");
    release();
    let shown = p.presented_at().map(micros);
    report(shown);
}

fn report(shown: Option<u128>) {
    let Some(path) = std::env::var_os(brand::env_var("LAUNCH_TRACE")) else { return };
    let marks = rune::marks::marks();
    let mut parts: Vec<String> = marks.iter().map(|(n, at)| format!("\"{n}\":{}", micros(*at))).collect();
    if let Some(us) = shown {
        parts.push(format!("\"page.first.presented\":{us}"));
    }
    let load = std::process::Command::new("sysctl").args(["-n", "vm.loadavg"]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let label = std::env::var(brand::env_var("LAUNCH_LABEL")).unwrap_or_default();
    let line = format!("{{\"file\":\"{}\",\"label\":\"{label}\",\"loadavg\":\"{}\",\"marks\":{{{}}}}}\n", std::env::args().nth(1).unwrap_or_default(), load, parts.join(","));
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(line.as_bytes());
    }
    if std::env::var_os(brand::env_var("LAUNCH_EXIT")).is_some() {
        std::process::exit(0);
    }
}
