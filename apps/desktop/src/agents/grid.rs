//! The agent's grid: Rune's busy indicator (`rune_kit::Spinner`, Soft Radar: 5×5 dots of 2 units
//! on a 3-unit pitch in a 16-unit box, rounded 0.24, drawn unsnapped) saying what the agent does,
//! on its pill and its document's tab. Each tool call picks a figure: a reading scan, a stamp for
//! marks added, rows filling for a redaction, a corner turning for pages rotated or cropped, a
//! column shifting for pages moved, added or removed, a caret typing for text written. Between
//! calls it breathes; stopped, it settles into a square; when the agent's turn ends, a check.
//!
//! Approved exception to DESIGN.md (the owner chose this design): this indicator moves while an
//! agent works. Everything the agent changes still lands at once; only the dots move.
//!
//! Every dot is a `rune::Cycle`, Spinner's own mechanism: an opacity curve on the wall clock that
//! the renderer samples by itself, so nothing lays out or paints again per frame, the page under
//! it included, and the pill's grid and the tab's stay in phase. Rune holds loops while the window
//! is hidden, covered or minimised, and each dot's `still` pose under Reduce Motion. Stopped and
//! done are still poses: no frames at all. Spinner's dots aren't public, so the geometry is
//! repeated here; its radar is no figure of this design.

use rune::{Color, Cycle, El, Spring, el};
use std::sync::OnceLock;

/// What a call does, as the grid shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Figure {
    /// Reading, and anything without a figure of its own.
    #[default]
    Scan,
    Stamp,
    Fill,
    Turn,
    Shift,
    Caret,
}

/// What the grid shows: the latest call's figure, breathing between calls, stopped, or done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pose {
    Acting(Figure),
    Waiting,
    Stopped,
    Finished,
}

impl Figure {
    /// A tool call's figure: a document tool's by its op (`reader_mcp::pdf`), the app's own
    /// tools (status, open, read, search, page_image, show, undo, save) reading.
    pub fn of(tool: &str, op: &str) -> Figure {
        match (tool, op) {
            ("annotations", "add" | "move" | "restyle" | "delete" | "sign") | ("content", "add_image" | "move_image" | "delete_image" | "stamp") | ("pages", "number") => Figure::Stamp,
            ("content", "edit_text") | ("forms", "fill") | ("document", "set_metadata" | "set_outline") => Figure::Caret,
            ("redact", _) => Figure::Fill,
            ("pages", "rotate" | "crop" | "uncrop" | "resize") => Figure::Turn,
            ("pages", "delete" | "move" | "duplicate" | "insert_blank" | "insert_file" | "insert_images") => Figure::Shift,
            _ => Figure::Scan,
        }
    }
}

/// How long the moving dots take to fade away over the stop square (DESIGN.md's springs).
const SETTLE: Spring = crate::tab::MOVE;
/// Frames a second while a figure plays: at 2 to 3 pixels a dot, 30 steps of opacity read as
/// smooth, and it wakes half as often as Spinner's 60.
const FPS: f32 = 30.0;
/// Breathing is slow and shallow: 15 frames a second are enough.
const BREATH_FPS: f32 = 15.0;

/// The grid at `size` points in `ink`. `fading`: stopped this moment, the pose it was moving in.
///
/// A figure's dots and breathing are one layer, a still pose another. Stop lands the square at
/// once and the moving layer, its loops still running, fades away over it from where its dots
/// were, for [`FADE`] (then `agents::poll` drops it). Its fade has its own motion: the pill sits
/// in the body, whose changes land at once (`chrome::body`). Nothing fades in.
pub fn grid(pose: Pose, fading: Option<Pose>, size: f32, ink: Color) -> El {
    let u = size / 16.0;
    let side = 2.0 * u;
    let layer = |key: &'static str, dot: &dyn Fn(usize, El) -> El| {
        let mut l = el().key(key).absolute(0.0, 0.0).size(size, size);
        for i in 0..25 {
            let (gx, gy) = ((i % 5) as f32 - 2.0, (i / 5) as f32 - 2.0);
            l = l.child(dot(i, el().key(format!("d{i}")).absolute((7.0 + gx * 3.0) * u, (7.0 + gy * 3.0) * u).size(side, side).radius(side * 0.24).fill(ink)));
        }
        l
    };
    let moving = |p: Pose| match p {
        Pose::Acting(f) => Some(layer("moving", &|i, d| d.cycle(tables().figures[f as usize][i]))),
        Pose::Waiting => Some(layer("moving", &|i, d| d.cycle(tables().breath[i]))),
        Pose::Stopped | Pose::Finished => None,
    };
    let e = el().key("agent-grid").size(size, size).pixel_snap(false).a11y_hidden();
    match pose {
        Pose::Acting(_) | Pose::Waiting => e.children(moving(pose)),
        Pose::Stopped => e.child(layer("stopped", &|i, d| d.opacity(stopped(i)))).children(fading.and_then(moving).map(|l| l.opacity(0.0).opacity_motion(SETTLE).animated_changes())),
        Pose::Finished => e.child(layer("finished", &|i, d| d.opacity(finished(i)))),
    }
}

/// How long the moving layer stays after Stop, fading: its spring's time and a little more.
pub const FADE: std::time::Duration = std::time::Duration::from_millis(500);

/// Dot `i`'s place from the centre (columns right, rows down) and its square ring.
fn cell(i: usize) -> (i32, i32, i32) {
    let (gx, gy) = (i as i32 % 5 - 2, i as i32 / 5 - 2);
    (gx, gy, gx.abs().max(gy.abs()))
}

/// Resting dots, as Spinner's.
const DIM: f32 = 0.2;

/// The stop square: the middle 3×3 lit, the rim dim.
fn stopped(i: usize) -> f32 {
    [0.64, 0.5, 0.16][cell(i).2 as usize]
}

/// The check.
fn finished(i: usize) -> f32 {
    let (gx, gy, _) = cell(i);
    if [(-2, 0), (-1, 1), (0, 0), (1, -1), (2, -2)].contains(&(gx, gy)) { 0.85 } else { 0.14 }
}

struct Tables {
    figures: [[Cycle; 25]; 6],
    breath: [Cycle; 25],
}

/// Built the first time an agent shows its grid, never at launch.
fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| Tables {
        figures: [Figure::Scan, Figure::Stamp, Figure::Fill, Figure::Turn, Figure::Shift, Figure::Caret].map(|f| std::array::from_fn(|i| figure(f, i))),
        breath: std::array::from_fn(breath),
    })
}

/// One dot's loop of a figure: its curve over the loop ([`level`]), lit dots fading behind (a
/// phosphor's rise and fall, `up` and `down` seconds), and its pose under Reduce Motion `still`
/// seconds in.
fn figure(f: Figure, i: usize) -> Cycle {
    let (period, up, down, still) = match f {
        Figure::Scan => (1.5, 0.03, 0.32, 0.5),
        Figure::Stamp => (34.0 * STAMP, 0.01, 0.35, 1.4),
        Figure::Fill => (2.8, 0.02, 0.25, 1.2),
        Figure::Turn => (2.8, 0.02, 0.3, 0.35),
        Figure::Shift => (1.5, 0.02, 0.28, 0.45),
        Figure::Caret => (2.4, 0.01, 0.05, 0.8),
    };
    let stops = bake(period, up, down, |t| level(f, i, t));
    let still = at(stops, still / period);
    Cycle { period, phase: 0.0, stops, still, fps: FPS }
}

/// Seconds between stamps.
const STAMP: f32 = 0.11;

/// Where dot `i` is headed `t` seconds into figure `f`'s loop.
fn level(f: Figure, i: usize, t: f32) -> f32 {
    let (gx, gy, ring) = cell(i);
    let (c, r) = ((gx + 2) as f32, (gy + 2) as f32);
    match f {
        // A band reading down the rows, each left to right.
        Figure::Scan => {
            let l = t / 1.5 * 7.0 - 1.0 - r - c * 0.1;
            if (0.0..0.7).contains(&l) { 1.0 } else { DIM }
        }
        // Dots stamped one at a time in a fixed order, each flashing and holding, until the grid
        // is full.
        Figure::Stamp => {
            let at = ((i * 7 + 3) % 25) as f32 * STAMP;
            if t >= at && t < 25.0 * STAMP + 0.6 { 0.42 + 0.58 * (-(t - at) / 0.12).exp() } else { DIM }
        }
        // Rows filling solid, left to right, top to bottom.
        Figure::Fill => {
            if t <= 2.3 && r + c / 5.0 < t / 1.8 * 5.0 { 0.95 } else { DIM }
        }
        // A corner (the top edge and the dot under its end) turning a quarter at a time.
        Figure::Turn => {
            if ring == 0 {
                return 0.64;
            }
            let (mut x, mut y) = (gx, gy);
            for _ in 0..(t / 0.7) as usize % 4 {
                (x, y) = (y, -x);
            }
            if y == -2 || (x, y) == (2, -1) { 0.95 } else { DIM }
        }
        // A lit column stepping across.
        Figure::Shift => {
            if (t / 0.3) as i32 == gx + 2 { 0.95 } else { DIM }
        }
        // Two lines typed a dot at a time, the newest bright, then the caret blinking under them.
        Figure::Caret => {
            if !(-1..=0).contains(&gy) && (gy, gx) != (1, -2) {
                return DIM;
            }
            let k = (t / 0.13) as i32;
            let n = (gy + 1) * 5 + gx + 2;
            if n < k { 0.62 } else if n == k.min(10) && (t * 1.6).fract() < 0.55 { 1.0 } else { DIM }
        }
    }
}

/// Breathing: a slow, shallow swell from the centre out, the centre the brightest.
fn breath(i: usize) -> Cycle {
    const PERIOD: f32 = 3.6;
    let ring = cell(i).2;
    let swell = |x: f32| if x < 0.7 { 0.5 - 0.5 * (std::f32::consts::TAU * x / 0.7).cos() } else { 0.0 };
    let level = move |t: f32| if ring == 0 { 0.3 + 0.34 * swell(t / PERIOD) } else { DIM + 0.16 * swell(t / PERIOD) };
    let stops = bake(PERIOD, 0.0, 0.0, level);
    // The swell reaches each ring a tenth of the loop after the one inside it.
    Cycle { period: PERIOD, phase: ring as f32 * 0.1, stops, still: at(stops, 0.35), fps: BREATH_FPS }
}

/// `level` over a loop of `period` seconds as 60 stops, through the phosphor: simulated for
/// three loops so the stops are its steady loop, which joins up end to start.
fn bake(period: f32, up: f32, down: f32, level: impl Fn(f32) -> f32) -> &'static [(f32, f32)] {
    const STOPS: usize = 60;
    const STEPS_PER_STOP: usize = 4;
    let steps = STOPS * STEPS_PER_STOP;
    let dt = period / steps as f32;
    let mut v = DIM;
    let mut out = Vec::with_capacity(STOPS + 1);
    for lap in 0..3 {
        for k in 0..steps {
            let target = level(k as f32 * dt);
            let tau = if target > v { up } else { down };
            v = if tau > 0.0 { v + (target - v) * (1.0 - (-dt / tau).exp()) } else { target };
            if lap == 2 && k % STEPS_PER_STOP == 0 {
                out.push((k as f32 / steps as f32, v));
            }
        }
    }
    out.push((1.0, out[0].1));
    Box::leak(out.into_boxed_slice())
}

/// The stops' level at loop fraction `x`.
fn at(stops: &'static [(f32, f32)], x: f32) -> f32 {
    Cycle { period: 1.0, phase: 0.0, stops, still: 0.0, fps: 0.0 }.sample(f64::from(x))
}
