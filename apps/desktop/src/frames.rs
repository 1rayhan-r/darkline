//! When frames reach the screen, for benchmarks (`bench/`, `docs/benchmarks.md`). An event
//! the app marks (the first frame, the first page, a sharp view) is reported once the frame
//! that shows it has been presented, from Metal's presented time, not when the app finished
//! its work: `trace: 312.4 ms presented first page (frame 9, at 1764230000123.4)`, process
//! age then epoch milliseconds. On with `<NAME>_TRACE`; `<NAME>_FRAMES=FILE` also writes
//! every frame's timing as JSON lines (process age in ms).

use crate::app::{App, process_ms};
use crate::brand;
use rune::{FrameEncoded, FrameOutcome, FramePresented};
use std::collections::VecDeque;
use std::io::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static ON: AtomicBool = AtomicBool::new(false);
static MARKS: AtomicBool = AtomicBool::new(false);
/// Events waiting for the next drawn frame.
static PENDING: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

struct Encoded {
    seq: u64,
    events: Vec<&'static str>,
    line: String,
}

/// An event the next drawn frame shows.
pub fn mark(event: &'static str) {
    if ON.load(Ordering::Relaxed) {
        PENDING.lock().unwrap().push(event);
    }
}

fn age(elapsed: Duration) -> f64 {
    process_ms() - elapsed.as_secs_f64() * 1000.0
}

fn epoch_ms(elapsed: Duration) -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| (d - elapsed.min(d)).as_secs_f64() * 1000.0).unwrap_or(0.0)
}

fn opt(v: Option<f64>) -> String {
    v.map_or("null".into(), |v| format!("{v:.3}"))
}

pub fn install(app: rune::App<App>) -> rune::App<App> {
    let trace = std::env::var_os(brand::env_var("TRACE")).is_some();
    let log = std::env::var_os(brand::env_var("FRAMES")).and_then(|p| std::fs::File::create(p).ok());
    if !trace && log.is_none() {
        return app;
    }
    ON.store(true, Ordering::Relaxed);
    mark("first frame");
    let queue = std::rc::Rc::new(std::cell::RefCell::new(VecDeque::<Encoded>::new()));
    let encoded = queue.clone();
    let log = std::rc::Rc::new(std::cell::RefCell::new(log.map(std::io::BufWriter::new)));
    let encoded_log = log.clone();
    app.on_frame_encoded(move |f: &FrameEncoded| {
        let outcome = match f.outcome() {
            FrameOutcome::Drawn => "drawn",
            FrameOutcome::Unchanged => "unchanged",
            _ => "skipped",
        };
        let events = if f.outcome() == FrameOutcome::Drawn { std::mem::take(&mut *PENDING.lock().unwrap()) } else { Vec::new() };
        let line = format!(
            r#"{{"seq":{},"outcome":"{outcome}","started":{},"encoded":{:.3},"target":{},"update_ms":{},"encode_ms":{},"hz":{}"#,
            f.seq(),
            opt(f.started().map(|t| age(t.elapsed()))),
            age(f.at().elapsed()),
            opt(f.presents_at().map(|t| age(t.elapsed()))),
            opt(f.update_ms()),
            opt(f.encode_ms()),
            opt(f.refresh_hz()),
        );
        if f.outcome() != FrameOutcome::Drawn {
            // Never presented: written now.
            if let Some(w) = encoded_log.borrow_mut().as_mut() {
                let _ = writeln!(w, r#"{line},"presented":null,"events":[]}}"#);
                let _ = w.flush();
            }
            return;
        }
        let mut q = encoded.borrow_mut();
        q.push_back(Encoded { seq: f.seq(), events, line });
        // A frame that never presents must not hold the queue.
        while q.len() > 256 {
            q.pop_front();
        }
    })
    .on_frame_presented(move |p: &FramePresented| {
        let mut q = queue.borrow_mut();
        while let Some(e) = q.pop_front() {
            if e.seq > p.seq() {
                q.push_front(e);
                break;
            }
            let at = (e.seq == p.seq()).then(|| p.presented_at()).flatten().map(|t| t.elapsed());
            if trace && at.is_some() && !MARKS.swap(true, Ordering::Relaxed) {
                // Rune's launch steps, on the same clock, once the window shows frames.
                for (name, t) in rune::marks::marks() {
                    eprintln!("trace: {:>7.1} ms rune {name}", age(t.elapsed()));
                }
            }
            if trace {
                for ev in &e.events {
                    match at {
                        Some(d) => eprintln!("trace: {:>7.1} ms presented {ev} (frame {}, at {:.1})", age(d), e.seq, epoch_ms(d)),
                        None => eprintln!("trace: frame {} with {ev} was skipped", e.seq),
                    }
                }
            }
            if let Some(w) = log.borrow_mut().as_mut() {
                let events: Vec<String> = e.events.iter().map(|s| format!("{s:?}")).collect();
                let _ = writeln!(w, r#"{},"presented":{},"events":[{}]}}"#, e.line, opt(at.map(age)), events.join(","));
                let _ = w.flush();
            }
        }
    })
}
