//! When frames reach the screen. An event
//! the app marks (the first frame, the first page, a sharp view) is reported once the frame
//! that shows it has been presented, from Metal's presented time, not when the app finished
//! its work: `trace: 312.4 ms presented first page (frame 9, at 1764230000123.4)`, process
//! age then epoch milliseconds. On with `READER_TRACE`; `READER_FRAMES=FILE` also writes
//! every frame's timing as JSON lines (process age in ms). `main` calls `on_encoded` and
//! `on_presented` from Rune's frame hooks, beside the launch timing's.

use crate::app::App;
use crate::app::process_ms;
use crate::brand;
use rune::present::PoseRejectReason;
use rune::{FrameEncoded, FrameOutcome, FramePresented};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use rune::time::{SystemTime, UNIX_EPOCH};
use std::time::Duration;

static ON: AtomicBool = AtomicBool::new(false);
static TRACE: AtomicBool = AtomicBool::new(false);
static MARKS: AtomicBool = AtomicBool::new(false);
/// Events waiting for the next drawn frame.
static PENDING: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

struct Encoded {
    seq: u64,
    events: Vec<&'static str>,
    line: String,
    /// The pose-only counters this frame ran with.
    pose: String,
}

/// Rune's admission counters for the pose-only fast path, as of the last drawn frame: a
/// retained scrolling surface re-poses its encoded layer through it, and a surface it declines
/// takes the ordinary frame. Written into each frame's line so a scroll's admission is visible in
/// the log alone; the exact reason a frame was declined is counted under its own name.
#[derive(Clone, Copy, Default)]
struct Pose {
    wheel: u64,
    admitted: u64,
    rejected: u64,
    reasons: [u64; PoseRejectReason::COUNT],
}

impl Pose {
    /// `"pose":{"wheel":12,"admitted":11,"rejected":1,"why":{"post_composite_overlay":1}}`: only
    /// the reasons that happened.
    fn field(&self) -> String {
        let mut why = String::new();
        for (n, count) in self.reasons.iter().enumerate() {
            if *count == 0 {
                continue;
            }
            if !why.is_empty() {
                why.push(',');
            }
            why.push_str(&format!(r#""{:?}":{count}"#, REASONS[n]));
        }
        format!(r#""pose":{{"wheel":{},"admitted":{},"rejected":{},"why":{{{why}}}}}"#, self.wheel, self.admitted, self.rejected)
    }
}

/// Every [`PoseRejectReason`], by its own discriminant, so a reason is logged under the name Rune
/// gives it rather than a number.
const REASONS: [PoseRejectReason; PoseRejectReason::COUNT] = [
    PoseRejectReason::NoArmedLayer,
    PoseRejectReason::MultipleRetainedLayers,
    PoseRejectReason::NonDirectCompositing,
    PoseRejectReason::OutsidePaintedCoverage,
    PoseRejectReason::AmbiguousOuterClip,
    PoseRejectReason::FractionalOuterClip,
    PoseRejectReason::EnclosingLayer,
    PoseRejectReason::InnerLayersOrEffects,
    PoseRejectReason::ResourceBudgetExceeded,
    PoseRejectReason::UnrelatedDirtyOrCommit,
    PoseRejectReason::ScrollChainHandoff,
    PoseRejectReason::UnsupportedSubtree,
    PoseRejectReason::GenerationMismatch,
    PoseRejectReason::ViewportOrDpiChanged,
    PoseRejectReason::AtlasOrBindingChanged,
    PoseRejectReason::CompositorOrEffectPass,
    PoseRejectReason::PostCompositeOverlay,
    PoseRejectReason::SurfaceOrDeviceLost,
    PoseRejectReason::SubmitFailed,
    PoseRejectReason::EmptyOrClippedOut,
    PoseRejectReason::DragOrResizeActive,
    PoseRejectReason::WheelHandlerOrModifier,
];

#[derive(Default)]
struct State {
    queue: VecDeque<Encoded>,
    log: Option<std::io::BufWriter<std::fs::File>>,
    pose: Option<Pose>,
}

thread_local! {
    // Rune calls both hooks on the UI thread.
    static STATE: RefCell<State> = RefCell::default();
}

/// Called after each drawn frame with the runtime as it presented: keeps the pose-only counters
/// for the next line. `on_frame_drawn` runs after that frame's `on_encoded`, so a line carries the
/// counters as of the frame before it.
pub fn on_drawn(rt: &rune::Runtime<App>) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    if TRACE.load(Ordering::Relaxed) {
        crate::retained::trace_layers(rt);
    }
    let t = rt.present_pose_telemetry();
    STATE.with(|s| {
        s.borrow_mut().pose = Some(Pose { wheel: t.wheel_frames_total, admitted: t.pose_only_frames, rejected: t.rejected_total, reasons: t.rejections });
    });
}

/// Reads `READER_TRACE` and `READER_FRAMES`; call before the app runs.
pub fn init() {
    let trace = std::env::var_os(brand::env_var("TRACE")).is_some();
    let log = std::env::var_os(brand::env_var("FRAMES")).and_then(|p| std::fs::File::create(p).ok());
    if !trace && log.is_none() {
        return;
    }
    TRACE.store(trace, Ordering::Relaxed);
    ON.store(true, Ordering::Relaxed);
    STATE.with(|s| s.borrow_mut().log = log.map(std::io::BufWriter::new));
    mark("first frame");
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

pub fn on_encoded(f: &FrameEncoded) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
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
    let pose = STATE.with(|s| s.borrow().pose.map_or_else(|| r#""pose":null"#.to_string(), |p| p.field()));
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        // Never presented, or presented without a word: Rune reports presentation only on macOS
        // (Metal), so elsewhere a drawn frame is written as it's encoded, "presented" null.
        if f.outcome() != FrameOutcome::Drawn || !cfg!(target_os = "macos") {
            if let Some(w) = s.log.as_mut() {
                let events: Vec<String> = events.iter().map(|s| format!("{s:?}")).collect();
                let _ = writeln!(w, r#"{line},{pose},"presented":null,"events":[{}]}}"#, events.join(","));
                let _ = w.flush();
            }
            return;
        }
        s.queue.push_back(Encoded { seq: f.seq(), events, line, pose });
        // A frame that never presents must not hold the queue.
        while s.queue.len() > 256 {
            s.queue.pop_front();
        }
    });
}

pub fn on_presented(p: &FramePresented) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    let trace = TRACE.load(Ordering::Relaxed);
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        while let Some(e) = s.queue.pop_front() {
            if e.seq > p.seq() {
                s.queue.push_front(e);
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
            if let Some(w) = s.log.as_mut() {
                let events: Vec<String> = e.events.iter().map(|s| format!("{s:?}")).collect();
                let _ = writeln!(w, r#"{},{},"presented":{},"events":[{}]}}"#, e.line, e.pose, opt(at.map(age)), events.join(","));
                let _ = w.flush();
            }
        }
    });
}
