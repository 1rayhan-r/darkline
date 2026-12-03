//! Finding a page in a camera's frames, live (Android's scanner; Apple's has Vision): the luma
//! plane sampled down to about 320 pixels wide and smoothed; its edges' straight lines (a Hough
//! transform, each edge voting near its own direction) the candidates for the page's four sides,
//! and of their combinations the quad whose sides are most edge (lighter inside: paper on a desk),
//! largest, and paper inside (Otsu's threshold of the frame's light says what's paper). Then
//! smoothed across frames, held a moment when lost, and called steady once it has stayed put and
//! sharp for a few frames (auto-capture). A few milliseconds a 640 × 480 frame on a phone.
//! When there's no page, a tip says what would help ([`Tip`]), held a moment before it changes.
//!
//! The sides are edges, not where the light region ends: a desk lit as brightly as the page
//! (a window behind it) runs into the page's light region, but not across its edges.
//! An open book's page has no edge at the spine (paper meets paper in a faint crease): with its
//! other three sides found, the spine is looked for across from the third, and the page held to
//! more than any other (`Detector::spine`).
//! A page on a desk as light as it is, or past the frame's edges, isn't found: the camera's
//! shutter works all the same, and the corners are set by hand.
//! A page taken isn't taken again: not until the frame changes as a page turning does, nor then
//! if it's the same page again (`crate::same`, a hand's jolt being as large a change).
//! Or the page comes from a model the app runs on keyframes (`crate::model`, [`Detector::give`]),
//! the tracker following it between them; the rest (held, steady, tips) as above.

use crate::same::{Build, Signature};
use crate::model::Answer;
use crate::track::{OneEuro, Tracked, Tracker};

/// The frame's working width.
const WORK: usize = 320;
/// Times, in seconds, the same at any frame rate (they were frame counts at 30 fps: the frame,
/// and the counts below in frames of it). How long a page is held after it's lost.
const HOLD: f32 = 15.0 * FRAME;
/// How long it must stay put to be steady: progress towards it fills over this while the page is
/// still and sharp, and leaks away (`LEAK` a second) while it isn't, rather than starting again.
const STEADY: f32 = 7.0 * FRAME;
const LEAK: f32 = 0.6;
/// Minimum cooldown after a capture before a turn burst may re-arm Auto (suppresses hand-jolt
/// double takes right after capture; `same.rs` remains the content lock).
const TAKEN_COOLDOWN: f32 = 0.6;
/// Minimum normalised page area for Auto-capture (below this, ask the user to move closer).
/// Previously 0.35, which blocked Auto on 58% of audited corpus pages and 99% of SmartDoc/MIDV.
const SMALL_AREA: f32 = 0.06;
/// Still: over the last `WINDOW` of frames that found the page, drop the worst 20% of outliers
/// (a single Hough flip cannot veto a held page), then require the remaining frames within
/// `STILL` of the median and their first-half vs second-half drift within `DRIFT`.
const WINDOW: f64 = 0.5;
const STILL: f32 = 0.018;
const DRIFT: f32 = 0.012;
const JUMP: f32 = 0.08;
/// How far a page followed may move from one frame to the next for a piece of its signature to be
/// sampled from the frame (the farthest corner: not with one side found elsewhere).
const FOLLOW: f32 = 0.03;
/// A frame's time a second piece of a page's signature may take it up to: the look's 5 ms on a
/// phone, half a millisecond left for the rest of it.
const ROOM: std::time::Duration = std::time::Duration::from_micros(4500);
const GONE: f32 = 0.35;
/// The frame's change from the last (mean absolute difference of its light, 60 x 80 means):
/// above `TURN`, the page turning or the camera moving (a steady page is under 5, a turn 10 to
/// 18): a held outline goes at once. After a page was taken, auto-capture is armed again by a
/// turn's burst: changes adding up to `TURNED` over half a second (in the owner's videos a
/// turn added up to 95 and 201; a hand's jolt to 89, so a jolt can arm it too). A page's own
/// signature can't tell: at a size this cheap a page of text is an even grey, the same page a
/// moment later no more alike than another.
const TURN: f32 = 10.0;
const TURNED: f32 = 75.0;

/// How long a new tip must last before it's shown: tips don't flicker.
const SETTLE: f32 = 8.0 * FRAME;
const FRAME: f32 = 1.0 / 30.0;
/// The most one frame counts for: after a stall, a frame alone doesn't make a page steady.
const LONGEST: f32 = 0.1;

/// What a frame showed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seen {
    /// The page's corners, TL, TR, BR, BL, x then y, normalised to the frame turned upright.
    pub quad: Option<[f32; 8]>,
    pub steady: bool,
    /// Found, but small in the frame (under 35% of it): move closer.
    pub small: bool,
    /// Too dark to see a page.
    pub dark: bool,
    /// What would help find the page; [`Tip::Found`] while there is one.
    pub tip: Tip,
}

/// Why there's no page, as a tip: worked out from what the frame showed, and held until a new
/// one has lasted [`SETTLE`] (a page found shows at once).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tip {
    /// A page is found: nothing to say.
    Found,
    /// Too dark: more light, or the torch.
    Dark,
    /// Something's there but blurred: hold still.
    Blurry,
    /// The page is hardly lighter than what's around it: a darker background, or more light.
    LowContrast,
    /// Paper runs past the frame's edge: move back, or fit the page in.
    PartlyOut,
    /// Nothing like a page.
    #[default]
    NoPage,
}

/// Why [`Detector::find`] found nothing: a few sides' lines but no quad, or hardly any lines.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Miss {
    Weak,
    Nothing,
}

/// One camera's detector: its smoothing and holding across frames, and its buffers.
#[derive(Default)]
pub struct Detector {
    small: Vec<u8>,
    blur: Vec<u8>,
    /// Optional chroma planes (Cb, Cr at working size) populated by `look_rgb` / `look_chroma`
    /// so pages with low luma contrast (white paper on light wood, coloured sheets) are found.
    cb: Vec<u8>,
    cr: Vec<u8>,
    cb_blur: Vec<u8>,
    cr_blur: Vec<u8>,
    rgb_luma: Vec<u8>,
    gx: Vec<i16>,
    gy: Vec<i16>,
    votes: Vec<u32>,
    /// The frame's edge points: x, y and gradient.
    edges: Vec<[f32; 4]>,
    /// An open book's two pages when the last frame found its spread split at the spine (the
    /// working frame's pixels; the one offered is the nearer the middle), and upright.
    halves: Option<[[f32; 8]; 2]>,
    spread: Option<[[f32; 8]; 2]>,
    /// This frame's strongest lines (what a tip looks at when there's no page).
    lines: Vec<Line>,
    last: Option<[f32; 8]>,
    /// When the last frame was (seconds, the caller's clock).
    at: Option<f64>,
    /// Frames missed in a row, and for how long.
    lost: u32,
    lost_for: f32,
    /// The pages found over the last `WINDOW` (when, where), and progress towards steady.
    window: std::collections::VecDeque<(f64, [f32; 8])>,
    progress: f32,
    /// The window's median quad while it's still: what's shown (and taken), the page's majority
    /// answer rather than this frame's.
    median: Option<[f32; 8]>,
    /// Steady last frame: it stays so through a frame or two of jitter (progress over half, the
    /// window within twice the limits), so an app's countdown on it isn't restarted by them.
    steady: bool,
    /// The last frame's light as 60 x 80 means, its change from the one before, and the changes
    /// over the last half second.
    coarse: Vec<f32>,
    change: f32,
    stir: std::collections::VecDeque<(f64, f32)>,
    /// A page was taken (`taken`) and the frame hasn't changed since: no auto-capture.
    taken: bool,
    taken_for: f32,
    /// Sparse pyramidal KLT tracker, One-Euro corner smoother, consecutive detector-vs-tracker
    /// dissent counter, and rolling contrast-invariant focus history over `WINDOW`.
    tracker: Tracker,
    smoother: OneEuro,
    dissent: u8,
    focus_hist: std::collections::VecDeque<(f64, f32)>,
    /// The last page taken (its signature, from the steady frame Auto took), and the page steady
    /// now, about to be taken: a hand's jolt counts as a turn, so the same page steady again
    /// isn't taken twice.
    signature: Option<Signature>,
    pending: Option<Signature>,
    /// The signature of the page followed now, built a piece a frame (`same::Build`) so the frame
    /// it goes steady doesn't carry it, and where the page was last found.
    build: Option<(Build, [f32; 8])>,
    /// The tip shown, and the one that would replace it and for how long it has lasted.
    tip: Tip,
    next: Tip,
    lasted: f32,
    /// Pages from a model the app runs ([`Detector::use_model`]) instead of the search here: the
    /// keyframe's answer the next look takes, and the last keyframe's (the frames between follow
    /// its page by the tracker, or keep its tip).
    model: bool,
    answer: Option<Answer>,
    keyframe: Answer,
    /// Whether each of the last 3 keyframes found a page (the newest last).
    found: std::collections::VecDeque<bool>,
}

impl Detector {
    pub fn new() -> Detector {
        Detector::default()
    }

    /// Forget what it saw.
    pub fn reset(&mut self) {
        (self.last, self.at, self.lost, self.lost_for) = (None, None, 0, 0.0);
        (self.progress, self.taken, self.taken_for, self.median, self.steady) = (0.0, false, 0.0, None, false);
        self.window.clear();
        self.coarse.clear();
        self.stir.clear();
        self.tracker.reset();
        self.smoother.reset();
        self.dissent = 0;
        self.focus_hist.clear();
        (self.tip, self.next, self.lasted) = (Tip::NoPage, Tip::NoPage, 0.0);
        (self.halves, self.spread) = (None, None);
        (self.signature, self.pending, self.build) = (None, None, None);
        self.keyframe = Answer::None;
        self.found.clear();
    }

    /// Pages from a model the app runs on keyframes ([`Detector::give`]) rather than the search
    /// here, or back to it: either way from a fresh start.
    pub fn use_model(&mut self, on: bool) {
        self.reset();
        (self.model, self.answer) = (on, None);
        self.lines.clear();
    }

    /// A keyframe's answer from the model, for the next look (at the frame it was made from).
    /// Frames without one follow its page by the tracker, so being held, steady and auto-capture go
    /// on between keyframes as they do with the search here.
    pub fn give(&mut self, answer: Answer) {
        self.answer = Some(answer);
    }

    /// A page was just taken: not again until a page turns or the camera moves ([`TURNED`]), so
    /// a book held still on one page isn't taken twice while a turned one is; nor then if it's the
    /// same page (taken when steady: a shutter pressed at another time leaves nothing to compare).
    pub fn taken(&mut self) {
        (self.taken, self.taken_for, self.progress, self.steady) = (true, 0.0, 0.0, false);
        self.signature = self.pending.take();
        self.build = None;
        // Only what happens after: the frames that brought the page in aren't its turn.
        self.stir.clear();
        self.window.clear();
    }

    /// An open book's two pages, when the last frame found the spread split at its spine (TL, TR,
    /// BR, BL each, normalised to the frame turned upright, the left page first): the frame's page
    /// is the one nearer the middle; Book mode will want both.
    pub fn spread(&self) -> Option<[[f32; 8]; 2]> {
        self.spread
    }

    /// Progress towards steady (0 to 1): what an app shows filling as the page is held still.
    pub fn progress(&self) -> f32 {
        if self.taken { 0.0 } else { self.progress }
    }

    /// Look at a frame: `luma`'s `w` × `h` bytes, rows `stride` apart, turned `rotation` degrees
    /// from upright, taken `at` seconds on a steady clock (any start): holding, steady and tips
    /// go by it, so they're the same at any frame rate. None when the plane is shorter than its
    /// size says.
    /// Look at an RGB8 frame (`w` × `h`, rows `stride` bytes apart, >= `3 * w`): populates the
    /// working chroma planes (Cb, Cr) so colour-only page borders (white paper on light wood,
    /// coloured pages) are found alongside luma edges.
    pub fn look_rgb(&mut self, rgb: &[u8], w: usize, h: usize, stride: usize, rotation: u32, at: f64) -> Option<Seen> {
        let row_bytes = w.checked_mul(3)?;
        if w < 16 || h < 16 || stride < row_bytes || rgb.len() < stride.checked_mul(h - 1)?.checked_add(row_bytes)? || w > 1 << 14 || h > 1 << 14 {
            return None;
        }
        let step = w.div_ceil(WORK).max(1);
        let (sw, sh) = (w / step, h / step);
        self.cb.clear();
        self.cr.clear();
        self.cb.reserve(sw * sh);
        self.cr.reserve(sw * sh);
        let half = (step / 2).max(1).min(step);
        for y in 0..sh {
            let r0 = &rgb[y * step * stride..];
            let r1 = &rgb[(y * step + half.min(h - 1 - y * step)) * stride..];
            for x in 0..sw {
                let (a, b) = (x * step * 3, (x * step + half.min(w - 1 - x * step)) * 3);
                let rr = (r0[a] as i32 + r0[b] as i32 + r1[a] as i32 + r1[b] as i32) / 4;
                let gg = (r0[a + 1] as i32 + r0[b + 1] as i32 + r1[a + 1] as i32 + r1[b + 1] as i32) / 4;
                let bb = (r0[a + 2] as i32 + r0[b + 2] as i32 + r1[a + 2] as i32 + r1[b + 2] as i32) / 4;
                // BT.601 Cb, Cr in 0..255
                let cb = (128 + ((-43 * rr - 85 * gg + 128 * bb) >> 8)).clamp(0, 255) as u8;
                let cr = (128 + ((128 * rr - 107 * gg - 21 * bb) >> 8)).clamp(0, 255) as u8;
                self.cb.push(cb);
                self.cr.push(cr);
            }
        }
        box3(&self.cb, &mut self.cb_blur, sw, sh);
        box3(&self.cr, &mut self.cr_blur, sw, sh);
        // Downsample luma directly at WORK wide (matching look()'s 2x2 step means) instead of
        // converting every full-res pixel: saves ~2 ms on 1080p frames.
        self.rgb_luma.clear();
        self.rgb_luma.reserve(sw * sh);
        for y in 0..sh {
            let r0 = &rgb[y * step * stride..];
            let r1 = &rgb[(y * step + half.min(h - 1 - y * step)) * stride..];
            for x in 0..sw {
                let (a, b) = (x * step * 3, (x * step + half.min(w - 1 - x * step)) * 3);
                // Rec. 709 luma (matching standard RGB->Luma conversion) so Hough results stay
                // identical to look() on every existing book & document frame.
                let lum = |row: &[u8], off: usize| (row[off] as u32 * 54 + row[off + 1] as u32 * 183 + row[off + 2] as u32 * 19 + 128) >> 8;
                self.rgb_luma.push(((lum(r0, a) + lum(r0, b) + lum(r1, a) + lum(r1, b)) / 4) as u8);
            }
        }
        let luma = std::mem::take(&mut self.rgb_luma);
        let res = self.look_inner(&luma, sw, sh, sw, rotation, at, true);
        self.rgb_luma = luma;
        res
    }

    /// Look at a YUV 4:2:0 frame (`luma` `w` × `h` with `stride`, plus half-resolution `cb`/`cr`
    /// planes of `(w/2)` × `(h/2)` with `uv_stride` and pixel stride `uv_px`: `1` for planar I420,
    /// `2` for semi-planar NV12/NV21). Falls back cleanly to luma-only when chroma is empty.
    #[allow(clippy::too_many_arguments)]
    pub fn look_yuv(
        &mut self,
        luma: &[u8],
        w: usize,
        h: usize,
        stride: usize,
        cb: &[u8],
        cr: &[u8],
        uv_stride: usize,
        uv_px: usize,
        rotation: u32,
        at: f64,
    ) -> Option<Seen> {
        let (uw, uh) = (w / 2, h / 2);
        let has_uv = uv_px >= 1
            && uw >= 8
            && uh >= 8
            && uv_stride >= uw.saturating_mul(uv_px)
            && cb.len() > uv_stride.saturating_mul(uh - 1) + (uw - 1) * uv_px
            && cr.len() > uv_stride.saturating_mul(uh - 1) + (uw - 1) * uv_px;
        if !has_uv {
            return self.look(luma, w, h, stride, rotation, at);
        }
        let step = w.div_ceil(WORK).max(1);
        let (sw, sh) = (w / step, h / step);
        self.cb.clear();
        self.cr.clear();
        self.cb.reserve(sw * sh);
        self.cr.reserve(sw * sh);
        for y in 0..sh {
            let uy = (y * step / 2).min(uh - 1) * uv_stride;
            for x in 0..sw {
                let ux = (x * step / 2).min(uw - 1) * uv_px;
                self.cb.push(cb[uy + ux]);
                self.cr.push(cr[uy + ux]);
            }
        }
        box3(&self.cb, &mut self.cb_blur, sw, sh);
        box3(&self.cr, &mut self.cr_blur, sw, sh);
        self.look_inner(luma, w, h, stride, rotation, at, true)
    }

    pub fn look(&mut self, luma: &[u8], w: usize, h: usize, stride: usize, rotation: u32, at: f64) -> Option<Seen> {
        self.cb_blur.clear();
        self.cr_blur.clear();
        self.look_inner(luma, w, h, stride, rotation, at, false)
    }

    #[allow(clippy::too_many_arguments)]
    fn look_inner(&mut self, luma: &[u8], w: usize, h: usize, stride: usize, rotation: u32, at: f64, has_chroma: bool) -> Option<Seen> {
        if w < 16 || h < 16 || stride < w || luma.len() < stride.checked_mul(h - 1)?.checked_add(w)? || w > 1 << 14 || h > 1 << 14 {
            return None;
        }
        let started = std::time::Instant::now();
        // The time since the last frame; after a gap longer than a page is held (looking paused),
        // a fresh start.
        let gap = self.at.map_or(FRAME as f64, |t| at - t);
        if gap > HOLD as f64 {
            self.reset();
        }
        self.at = Some(at);
        let dt = (gap as f32).clamp(0.0, LONGEST);
        // Moves allowed scale with it: as far in a fifteenth of a second as at 30 fps in a thirtieth.
        let pace = dt / FRAME;
        // Sampled down (nearest, over a step's square: means of 2 x 2 for some smoothing) to WORK wide.
        let step = w.div_ceil(WORK).max(1);
        let (sw, sh) = (w / step, h / step);
        self.small.clear();
        self.small.reserve(sw * sh);
        if step == 1 {
            for y in 0..sh {
                self.small.extend_from_slice(&luma[y * stride..y * stride + sw]);
            }
        } else {
            let half = (step / 2).max(1).min(step);
            for y in 0..sh {
                let (r0, r1) = (&luma[y * step * stride..], &luma[(y * step + half.min(h - 1 - y * step)) * stride..]);
                for x in 0..sw {
                    let (a, b) = (x * step, x * step + half.min(w - 1 - x * step));
                    self.small.push(((r0[a] as u32 + r0[b] as u32 + r1[a] as u32 + r1[b] as u32) / 4) as u8);
                }
            }
        }
        box3(&self.small, &mut self.blur, sw, sh);
        self.change = self.changed(sw, sh);
        self.stir.push_back((at, self.change));
        while self.stir.front().is_some_and(|(t, _)| at - t > WINDOW) {
            self.stir.pop_front();
        }
        if self.taken {
            self.taken_for += dt;
            if self.taken_for < TAKEN_COOLDOWN {
                self.stir.clear();
            }
        }
        let turned = self.stir.iter().map(|s| s.1).sum::<f32>() >= TURNED && self.stir.iter().any(|s| s.1 >= TURN);
        if self.taken && self.taken_for >= TAKEN_COOLDOWN && turned {
            // A page turned after cooldown: steady is judged afresh from here.
            (self.taken, self.taken_for, self.progress, self.steady, self.median) = (false, 0.0, 0.0, false, None);
            self.window.clear();
            self.focus_hist.clear();
        }
        if turned {
            self.build = None;
            self.tracker.set_quad(None);
            self.dissent = 0;
        }
        let mean = self.blur.iter().map(|&v| v as u64).sum::<u64>() / self.blur.len() as u64;
        let dark = mean < 40;
        // Predict previous quad onto this frame via sparse 2-level KLT before running find().
        let tracked = if !dark && self.change < TURN { self.tracker.predict(&self.small, sw, sh) } else { None };
        let (paper, split) = otsu(&self.blur);
        let answer = if self.model { self.answer.take() } else { None };
        let given = self.model.then(|| self.given(answer, tracked.as_ref(), sw, sh, rotation));
        let found = if dark {
            Err(Miss::Nothing)
        } else if let Some(given) = given {
            given
        } else {
            self.find(sw, sh, paper, (rotation / 90 % 2) as usize).or_else(|miss| {
                // Fallback when straight-line Hough misses (white-on-light-desk chroma edges,
                // rotated >35 deg, dense text/magazines, curved/folded sheets).
                let (cb, cr) = if has_chroma { (&self.cb_blur[..], &self.cr_blur[..]) } else { (&[][..], &[][..]) };
                crate::silhouette::find_silhouette(&self.blur, cb, cr, &self.gx, &self.gy, sw, sh, paper).ok_or(miss)
            })
        };
        let raw_work = found.ok();
        self.spread = self.halves.take().filter(|_| raw_work.is_some()).map(|hs| hs.map(|q| upright(q, sw as f32, sh as f32, rotation)));
        let raw_up = raw_work.map(|q| upright(q, sw as f32, sh as f32, rotation));

        // Fuse detector output with KLT prediction:
        // - Single-frame Hough flip when KLT track is healthy (>2.5% jump): reject once, re-anchor on 2nd dissent.
        // - Brief miss when KLT is healthy and quad stays in-frame: track actively instead of freezing stale last.
        // - KLT pushing >=2 corners past the frame border on a miss: drop outline immediately (out-of-frame guard).
        let (eff_work, eff_up, from_raw) = match (raw_work, raw_up, tracked) {
            (Some(rw), Some(ru), Some(tr)) if tr.inliers >= 12 => {
                let tu = upright(tr.quad, sw as f32, sh as f32, rotation);
                if agreed(&ru, &tu) > 0.025 && self.dissent == 0 && in_bounds(&tr.quad, sw as f32, sh as f32) {
                    self.dissent = 1;
                    (Some(tr.quad), Some(tu), true)
                } else {
                    self.dissent = 0;
                    (Some(rw), Some(ru), true)
                }
            }
            (Some(rw), Some(ru), _) => {
                self.dissent = 0;
                (Some(rw), Some(ru), true)
            }
            (None, None, Some(tr)) if tr.inliers >= 12 && self.lost_for + dt <= HOLD + 1e-3 && self.change < TURN => {
                self.dissent = 0;
                if in_bounds(&tr.quad, sw as f32, sh as f32) {
                    let tu = upright(tr.quad, sw as f32, sh as f32, rotation);
                    (Some(tr.quad), Some(tu), false)
                } else {
                    // Page tracked past the frame edge: drop outline instead of holding a false out-of-frame box.
                    (None, None, false)
                }
            }
            _ => {
                self.dissent = 0;
                (None, None, false)
            }
        };

        // Contrast-invariant focus + defocus check on the effective working quad.
        let sharp = eff_work.is_some_and(|q| {
            let (lap, blur_idx) = focus_metrics(&self.small, sw, sh, &q);
            while self.focus_hist.front().is_some_and(|(t, _)| at - t > WINDOW) {
                self.focus_hist.pop_front();
            }
            let rel_ok = if self.focus_hist.len() >= 3 {
                let mut v: Vec<f32> = self.focus_hist.iter().map(|(_, s)| *s).collect();
                v.sort_by(f32::total_cmp);
                let med = v[v.len() / 2];
                blur_idx >= 0.72 * med
            } else {
                true
            };
            self.focus_hist.push_back((at, blur_idx));
            lap >= 40.0 && blur_idx >= 0.06 && rel_ok
        });

        let raw = eff_up;
        let _ = pace;
        let quad = match (raw, self.last) {
            (Some(q), _) => Some(q),
            // Held a moment when it's lost and KLT couldn't track, unless the frame changed at once.
            (None, Some(l)) if self.lost_for + dt <= HOLD + 1e-3 && self.change < TURN && !pushed_out(&l) => {
                self.lost += 1;
                self.lost_for += dt;
                self.progress = (self.progress - dt * LEAK).max(0.0);
                if self.lost_for > GONE {
                    self.progress = 0.0;
                    self.window.clear();
                    self.build = None;
                }
                self.steady = false;
                self.tracker.set_quad(None);
                self.tracker.commit(&self.small, sw, sh);
                let tip = self.settle(Tip::Found, dt);
                return Some(Seen { quad: Some(l), steady: false, small: false, dark, tip });
            }
            (None, _) => {
                self.progress = 0.0;
                self.window.clear();
                self.focus_hist.clear();
                self.build = None;
                self.smoother.reset();
                None
            }
        };
        if from_raw {
            (self.lost, self.lost_for) = (0, 0.0);
        } else if raw.is_some() {
            self.lost += 1;
            self.lost_for += dt;
            if self.lost_for > GONE {
                self.progress = 0.0;
                self.window.clear();
                self.build = None;
            }
        } else {
            (self.lost, self.lost_for) = (0, 0.0);
        }
        self.tracker.set_quad(eff_work);
        self.tracker.commit(&self.small, sw, sh);
        let mut consistent = false;
        // The page followed: its signature (built or being built) stays while it's the same page,
        // no turn and no jump from where it was last found (lost a moment, it comes back there), by
        // two corners agreeing as steadiness has it (one side found elsewhere moves two).
        if let Some(q) = quad.filter(|_| raw.is_some()) {
            if self.build.as_ref().is_some_and(|(_, at)| agreed(at, &q) > JUMP) {
                self.build = None;
            }
            // Where it was a frame ago: a piece is only sampled from a frame whose page is where
            // that one's was (not with one side found elsewhere).
            consistent = self.build.as_ref().is_none_or(|(_, at)| moved(at, &q) <= FOLLOW);
            if let Some((_, at)) = &mut self.build {
                *at = q;
            }
        }
        // Steady: the page found (or actively tracked for <= 0.15 s) this frame, still over the
        // window and sharp, progress full, and not just taken.
        let mut steady = false;
        let mut quad = quad;
        if let Some(q) = raw {
            let (still, near) = self.still(at, q);
            let track_fresh = from_raw || self.lost_for <= 0.15;
            self.progress = if still && sharp && track_fresh { (self.progress + dt / STEADY).min(1.0) } else { (self.progress - dt * LEAK).max(0.0) };
            let held = self.steady && near && self.progress >= 0.5 && track_fresh;
            steady = sharp && from_raw && (self.progress >= 1.0 - 1e-3 && still || held) && !small_quad(&q) && !self.taken;
            // When still, show the lag-free window median directly; while moving, use the snappy
            // One-Euro filter so small jitter is smoothed without lagging real hand motion.
            quad = Some(match self.median {
                Some(m) => self.smoother.snap(m),
                None => self.smoother.filter(q, dt),
            });
        }
        self.steady = steady;
        self.last = quad;
        let small = quad.is_some_and(|q| area(&q) < SMALL_AREA);
        let mut steady = steady && !small;
        // About to be taken: the page's signature, once while it stays steady. The same page as
        // the last taken (a jolt re-armed it) isn't taken again; unsure, it is.
        if !steady {
            self.pending = None;
            // While a page is followed, its signature a piece this frame, sampled where the page is
            // now.
            if let Some(q) = quad.filter(|_| raw.is_some() && sharp && consistent && !self.taken) {
                let b = &mut self.build.get_or_insert_with(|| (Build::new(rotation), q)).0;
                let t = std::time::Instant::now();
                b.step(luma, w, h, stride, &q);
                // A second piece when this frame has room for it, by what it has taken so far and
                // what the first piece did (a page found late is steady a few frames on).
                //
                // The floor, measured (iPhone 17e, book3 at 15 Hz): a page found again only a few
                // frames before it's steady (after a loss past GONE, or a turn) leaves the onset
                // the pieces it couldn't do, up to ~2.5 ms on a held frame of ~4.5 ms: two onsets
                // of 566 at ~7 ms, accepted. Going lower takes a cheaper signature (other duplicate
                // decisions), a later steady frame, or a build kept across the loss or turn (another
                // page's signature at 30 Hz): each tried or ruled out, none exact.
                if !b.ready() && started.elapsed() + t.elapsed() <= ROOM {
                    b.step(luma, w, h, stride, &q);
                }
            }
        } else if self.pending.is_none()
            && let Some(q) = quad
        {
            // The one built while it was followed, the pieces left done here.
            let now = match self.build.take() {
                Some((b, _)) => b.signature(luma, w, h, stride, &q),
                None => Signature::of(luma, w, h, stride, rotation, &q),
            };
            // Kept while the page stays followed: steady again (a frame's jitter dropped it), it's
            // this page.
            self.build = Some((Build::of_signature(&now, rotation), q));
            if self.signature.as_ref().is_some_and(|s| s.same(&now)) {
                (self.taken, self.progress, self.steady, steady) = (true, 0.0, false, false);
            } else {
                self.pending = Some(now);
            }
        }
        let tip = match found {
            Ok(_) => Tip::Found,
            Err(_) if dark => Tip::Dark,
            Err(_) if self.model && self.keyframe == Answer::Out => Tip::PartlyOut,
            Err(miss) => self.why(miss, sw, sh, paper, split),
        };
        let tip = self.settle(tip, dt);
        Some(Seen { quad, steady, small, dark, tip })
    }

    /// A model's page for this frame (the working frame's): the keyframe's answer when there is one,
    /// else the page the last keyframe found, as the tracker follows it. A keyframe's answer counts
    /// by 2 of the last 3 (the student's spec): a page shows once two of them found one, and a
    /// keyframe missing it among two that found it leaves the tracker following it.
    fn given(&mut self, answer: Option<Answer>, tracked: Option<&Tracked>, w: usize, h: usize, rotation: u32) -> Result<[f32; 8], Miss> {
        if let Some(a) = answer {
            if self.found.len() == 3 {
                self.found.pop_front();
            }
            self.found.push_back(matches!(a, Answer::Page(_)));
            let pages = self.found.iter().filter(|&&f| f).count() >= 2;
            match a {
                Answer::Page(q) if pages => {
                    self.keyframe = a;
                    return Ok(working(q, w as f32, h as f32, rotation));
                }
                Answer::Page(_) => return Err(Miss::Nothing),
                _ if pages && matches!(self.keyframe, Answer::Page(_)) => {}
                _ => {
                    self.keyframe = a;
                    return Err(Miss::Nothing);
                }
            }
        }
        let following = matches!(self.keyframe, Answer::Page(_));
        tracked.filter(|t| following && t.inliers >= 12 && in_bounds(&t.quad, w as f32, h as f32)).map(|t| t.quad).ok_or(Miss::Nothing)
    }

    /// Adds the page found `at` (`q`, upright) to the window and says whether it's still there,
    /// and whether it's within twice that (what keeps a steady page steady):
    /// three quarters of the window within [`STILL`] of its median quad, and the window's first
    /// half's median within half that of its second's (a slow, steady drift is a hand moving; a
    /// frame's jitter moves neither). A page further than [`JUMP`] from the median starts the
    /// window again.
    fn still(&mut self, at: f64, q: [f32; 8]) -> (bool, bool) {
        while self.window.front().is_some_and(|(t, _)| at - t > WINDOW) {
            self.window.pop_front();
        }
        let median = |w: &[(f64, [f32; 8])]| -> [f32; 8] {
            std::array::from_fn(|i| {
                let mut v: Vec<f32> = w.iter().map(|(_, p)| p[i]).collect();
                v.sort_by(f32::total_cmp);
                v[v.len() / 2]
            })
        };
        if !self.window.is_empty() && agreed(&q, &median(self.window.make_contiguous())) > JUMP {
            self.progress = 0.0;
            self.window.clear();
        }
        self.window.push_back((at, q));
        if self.window.len() < 2 {
            return (false, false);
        }
        let w = self.window.make_contiguous();
        let m = median(w);
        // Trim the worst 20% of outlier frames (single-frame Hough flips) before computing spread
        // and drift, keeping chronological order for the first-half vs second-half drift check.
        let mut ranked: Vec<(usize, f32)> = w.iter().enumerate().map(|(i, (_, p))| (i, agreed(p, &m))).collect();
        ranked.sort_by(|a, b| a.1.total_cmp(&b.1));
        let keep = ((w.len() * 4) / 5).max(2).min(w.len());
        let spread = ranked[keep - 1].1;
        let mut kept_idx: Vec<usize> = ranked[..keep].iter().map(|&(i, _)| i).collect();
        kept_idx.sort_unstable();
        let kept: Vec<(f64, [f32; 8])> = kept_idx.iter().map(|&i| w[i]).collect();
        let m_clean = median(&kept);
        let half = kept.len() / 2;
        let drift = if kept.len() < 4 { 0.0 } else { agreed(&median(&kept[..half]), &median(&kept[half..])) };
        let still = spread < STILL && drift < DRIFT;
        self.median = still.then_some(m_clean);
        (still, spread < 2.0 * STILL && drift < 2.0 * DRIFT)
    }

    /// How much the frame changed from the last (the mean absolute difference of its light as 60
    /// x 80 means, so the phone's own noise and a page's jitter hardly count); 0 for the first.
    fn changed(&mut self, w: usize, h: usize) -> f32 {
        let (cw, ch) = if w >= h { (80, 60) } else { (60, 80) };
        let mut now = vec![0f32; cw * ch];
        let mut n = vec![0u32; cw * ch];
        let col: Vec<usize> = (0..w).map(|x| x * cw / w).collect();
        for y in 0..h {
            let row = y * ch / h * cw;
            for (x, &c) in col.iter().enumerate() {
                now[row + c] += self.blur[y * w + x] as f32;
                n[row + c] += 1;
            }
        }
        for (v, n) in now.iter_mut().zip(&n) {
            *v /= (*n).max(1) as f32;
        }
        let change = if self.coarse.len() == now.len() { self.coarse.iter().zip(&now).map(|(a, b)| (a - b).abs()).sum::<f32>() / now.len() as f32 } else { 0.0 };
        self.coarse = now;
        change
    }

    /// The tip to show for this frame's (`dt` after the last): a page found at once, any other
    /// once it has lasted.
    fn settle(&mut self, now: Tip, dt: f32) -> Tip {
        if now == Tip::Found || now == self.tip {
            (self.tip, self.lasted) = (now, 0.0);
        } else if now == self.next {
            self.lasted += dt;
            if self.lasted >= SETTLE - 1e-3 {
                (self.tip, self.lasted) = (now, 0.0);
            }
        } else {
            (self.next, self.lasted) = (now, dt);
        }
        self.tip
    }

    /// Why a frame that isn't dark has no page: blurred (detail low in the middle though the frame
    /// has light and dark: a smeared page is even grey, the desk around it still dark), hardly any
    /// contrast (Otsu's two levels close, or light all round the border; an even frame, a wall,
    /// whose levels are hardly apart at all, is no page), paper past an edge (a good part of one
    /// side of the border light), else the lines that were there were too weak, or there were none.
    fn why(&self, miss: Miss, w: usize, h: usize, paper: u8, split: f32) -> Tip {
        // Blurred: light and dark apart, no fine detail in the middle, but something there (a
        // smeared page's print and edges vary it; an even desk under a dark monitor doesn't).
        if split >= 40.0 && detail(&self.small, w, h) < 60.0 && self.middle(w, h) >= 800.0 {
            return Tip::Blurry;
        }
        if split < 10.0 {
            return Tip::NoPage;
        }
        let light = |x: usize, y: usize| (self.blur[y * w + x] > paper) as u32;
        let share = |n: u32, of: usize| n as f32 / of as f32;
        let top = share((0..w).map(|x| light(x, 0)).sum(), w);
        let bottom = share((0..w).map(|x| light(x, h - 1)).sum(), w);
        let left = share((0..h).map(|y| light(0, y)).sum(), h);
        let right = share((0..h).map(|y| light(w - 1, y)).sum(), h);
        let all = (top + bottom) * w as f32 / (2 * (w + h)) as f32 + (left + right) * h as f32 / (2 * (w + h)) as f32;
        // A page about as light as what's round it: only with a page's sides in view, faint (most
        // of four candidate sides, no quad); an even desk has none.
        if split < 40.0 || all > 0.8 {
            return if matches!(miss, Miss::Weak) { Tip::LowContrast } else { Tip::NoPage };
        }
        // Light along an edge of the frame is a page running off it only with a page's side in
        // view, print just inside it (a light desk under a dark monitor, with a mug, isn't), and the
        // light mostly even, as paper is (a sofa's or a fabric's varies everywhere).
        if [top, bottom, left, right].iter().any(|&s| s > 0.25) {
            let page = self.lines.iter().any(|l| self.paper_edge(w, h, l, paper) >= 0.3) && self.even(w, h, paper) >= 0.74;
            return if page { Tip::PartlyOut } else { Tip::NoPage };
        }
        match miss {
            Miss::Weak => Tip::LowContrast,
            Miss::Nothing => Tip::NoPage,
        }
    }

    /// How even the light is, as paper's is: every 4th pixel of every 8th row over the frame's light
    /// (over `paper`), each point's bright level (the 75th percentile of every other pixel of its
    /// 9 x 9 neighbourhood: the paper, however dense the print on it) against the next point's to its right; the share
    /// within 6 levels (a sofa's or a fabric's bright level jumps from one patch to the next: the
    /// corpus's textured scenes 0.50 to 0.70, pages running off the frame 0.79 and up).
    fn even(&self, w: usize, h: usize, paper: u8) -> f32 {
        let (mut pairs, mut even) = (0u32, 0u32);
        let mut patch = [0u8; 25];
        let mut bright = |x: usize, y: usize| -> Option<u8> {
            if self.blur[y * w + x] <= paper {
                return None;
            }
            for (k, p) in patch.iter_mut().enumerate() {
                *p = self.blur[(y + k / 5 * 2 - 4) * w + x + k % 5 * 2 - 4];
            }
            Some(*patch.select_nth_unstable(18).1)
        };
        for y in (4..h - 4).step_by(8) {
            let mut last: Option<u8> = None;
            for x in (4..w - 4).step_by(4) {
                let now = bright(x, y);
                if let (Some(a), Some(b)) = (last, now) {
                    pairs += 1;
                    even += (a.abs_diff(b) <= 6) as u32;
                }
                last = now;
            }
        }
        even as f32 / pairs.max(1) as f32
    }

    /// The light's variance over the frame's middle (its central 60%).
    fn middle(&self, w: usize, h: usize) -> f32 {
        let (mut s, mut s2, mut n) = (0f32, 0f32, 0f32);
        for y in (h / 5..h * 4 / 5).step_by(2) {
            for x in (w / 5..w * 4 / 5).step_by(2) {
                let v = self.blur[y * w + x] as f32;
                (s, s2, n) = (s + v, s2 + v * v, n + 1.0);
            }
        }
        if n == 0.0 { 0.0 } else { s2 / n - (s / n).powi(2) }
    }

    /// Each side of the page `lines` but its spine side moved in onto the page's own edge, when
    /// there's one a little inside it (`inner_of`).
    fn inner(&self, w: usize, h: usize, paper: u8, mut lines: [Line; 4], spine: Option<usize>) -> [Line; 4] {
        for i in (0..4).filter(|&i| spine != Some(i)) {
            if let Some(l) = self.inner_of(w, h, paper, lines, i) {
                lines[i] = l;
            }
        }
        lines
    }

    /// Side `i` of the quad `lines` moved in onto the page's own edge (a book block's outer edge, a
    /// page's beside it, is the stronger and the one voted for): of the lines whose ends lie
    /// `INNER_NEAR` px to `INNER_FAR` of the quad's span inside the side's ends, the nearest with,
    /// at 80% of 16 places along it, even paper 3 to 8 px inside it (not print) and what's halfway
    /// back to the side `BAND` levels or more off that paper either way (stacked pages' edges, a
    /// cover, the board; a fold within the page, the margin beside a text block, is paper; a line
    /// within the block, block); an edge across it, either way (the block may be the lighter),
    /// along `INNER_EDGED` of it; the quad's other sides still edged and its inside paper.
    fn inner_of(&self, w: usize, h: usize, paper: u8, lines: [Line; 4], i: usize) -> Option<Line> {
        let (q, _) = quad(w, h, lines)?;
        let (a, b) = (q[i], q[(i + 1) % 4]);
        let (c, d) = (q[(i + 2) % 4], q[(i + 3) % 4]);
        let span = ((a[0] + b[0] - c[0] - d[0]).powi(2) + (a[1] + b[1] - c[1] - d[1]).powi(2)).sqrt() / 2.0;
        let mid = [(q[0][0] + q[1][0] + q[2][0] + q[3][0]) / 4.0, (q[0][1] + q[1][1] + q[2][1] + q[3][1]) / 4.0];
        // Inward, across the side.
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dy * dy).sqrt().max(1.0);
        let (mut nx, mut ny) = (-dy / len, dx / len);
        if nx * (mid[0] - a[0]) + ny * (mid[1] - a[1]) < 0.0 {
            (nx, ny) = (-nx, -ny);
        }
        let most = (INNER_FAR * span) as i32;
        let px = |x: f32, y: f32| (x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32).then(|| self.blur[y as usize * w + x as usize] as f32);
        // The lines through the side's ends moved in, every pixel, nearest first: the first that
        // passes is the one taken. Along each, a line stops being looked at once it has missed
        // more places than it may.
        for sum in 2 * INNER_NEAR..=2 * most {
            for ea in (sum - most).max(INNER_NEAR)..=(sum - INNER_NEAR).min(most) {
                let eb = sum - ea;
                let (pa, pb) = ([a[0] + nx * ea as f32, a[1] + ny * ea as f32], [b[0] + nx * eb as f32, b[1] + ny * eb as f32]);
                let (fx, fy) = (pb[0] - pa[0], pb[1] - pa[1]);
                let (mut inside, mut across, mut n) = (0, 0, 0);
                for k in 0..16 {
                    if n - inside > 3 || n - across > 2 {
                        break;
                    }
                    let t = 0.1 + 0.8 * k as f32 / 15.0;
                    let (x, y) = (pa[0] + fx * t, pa[1] + fy * t);
                    let gap = ea as f32 + (eb - ea) as f32 * t;
                    let at = |o: f32| px(x + nx * o, y + ny * o);
                    let (Some(i3), Some(i5), Some(i8), Some(bm)) = (at(3.0), at(5.0), at(8.0), at(-gap / 2.0)) else { continue };
                    n += 1;
                    let lo = i3.min(i5).min(i8);
                    inside += (lo >= paper as f32 && i3.max(i5).max(i8) - lo <= 15.0 && (i5 - bm).abs() >= BAND) as u32;
                    // An edge across it, either way (the block beside it may be the lighter).
                    across += (-1..=1).any(|o| {
                        let (ex, ey) = (x + nx * o as f32, y + ny * o as f32);
                        ex >= 1.0 && ey >= 1.0 && ex < (w - 1) as f32 && ey < (h - 1) as f32 && {
                            let k = ey as usize * w + ex as usize;
                            let (gx, gy) = (self.gx[k] as f32, self.gy[k] as f32);
                            gx.abs() + gy.abs() >= EDGE && (gx * nx + gy * ny).abs() >= 0.8 * (gx * gx + gy * gy).sqrt()
                        }
                    }) as u32;
                }
                if n < 8 || (inside as f32) < 0.8 * n as f32 || (across as f32) < INNER_EDGED * n as f32 {
                    continue;
                }
                let l = Line { c: -fy / (fx * fx + fy * fy).sqrt().max(1.0), s: fx / (fx * fx + fy * fy).sqrt().max(1.0), rho: 0.0 };
                let l = Line { rho: l.c * pa[0] + l.s * pa[1], ..l };
                let mut moved = lines;
                moved[i] = l;
                let Some((mq, _)) = quad(w, h, moved) else { continue };
                if (0..4).any(|k| k != i && self.edged(w, h, mq[k], mq[(k + 1) % 4], &mq) < 0.35) || self.paper(w, &mq, paper) < 0.7 {
                    continue;
                }
                return Some(l);
            }
        }
        None
    }

    /// How much of `line` within the frame is a page's side: an edge with paper 6 px to one side,
    /// 20 levels darker 6 px to the other, and print 10 to 34 px in on the paper's side (past a
    /// margin).
    fn paper_edge(&self, w: usize, h: usize, l: &Line, paper: u8) -> f32 {
        // Points along the line (from its foot, either way), those 8 px or more inside the frame.
        let (dx, dy) = (-l.s, l.c);
        let (x0, y0) = (l.c * l.rho, l.s * l.rho);
        let span = (w + h) as f32;
        let n = 80;
        let (mut inside, mut hits) = (0, 0);
        for i in 0..n {
            let t = (i as f32 / n as f32 - 0.5) * 2.0 * span;
            let (x, y) = (x0 + dx * t, y0 + dy * t);
            if x < 8.0 || y < 8.0 || x >= (w - 8) as f32 || y >= (h - 8) as f32 {
                continue;
            }
            inside += 1;
            let at = |x: f32, y: f32| self.blur[y as usize * w + x as usize];
            let (a, b) = (at(x + l.c * 6.0, y + l.s * 6.0), at(x - l.c * 6.0, y - l.s * 6.0));
            let (light, dark) = (a.max(b), a.min(b));
            if light > paper && light >= dark.saturating_add(20) {
                let k = y as usize * w + x as usize;
                let (gx, gy) = (self.gx[k] as f32, self.gy[k] as f32);
                let edge = (gx * l.c + gy * l.s).abs() >= 0.56 * (gx.abs() + gy.abs()).max(1.0) && gx.abs() + gy.abs() >= EDGE;
                let toward = if a >= b { 1.0 } else { -1.0 };
                let printed = (10..=34).step_by(4).any(|d| {
                    let (px, py) = (x + l.c * toward * d as f32, y + l.s * toward * d as f32);
                    px >= 1.0 && py >= 1.0 && px < (w - 1) as f32 && py < (h - 1) as f32 && {
                        let k = py as usize * w + px as usize;
                        (self.gx[k] as f32).abs() + (self.gy[k] as f32).abs() >= EDGE
                    }
                });
                hits += (edge && printed) as u32;
            }
        }
        if inside < 20 { 0.0 } else { hits as f32 / inside as f32 }
    }

    /// The page in the working frame (pixels, TL, TR, BR, BL), if there's one; `paper` the light
    /// that's paper, `up` the working frame's way up (0: as it is or upside down, 1: on its side).
    fn find(&mut self, w: usize, h: usize, paper: u8, up: usize) -> Result<[f32; 8], Miss> {
        // Gradients (Sobel), and the edges' lines voted for near each edge's own direction.
        self.lines.clear();
        self.gx.clear();
        self.gx.resize(w * h, 0);
        self.gy.clear();
        self.gy.resize(w * h, 0);
        let p = |x: usize, y: usize| self.blur[y * w + x] as i32;
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let gx = p(x + 1, y - 1) + 2 * p(x + 1, y) + p(x + 1, y + 1) - p(x - 1, y - 1) - 2 * p(x - 1, y) - p(x - 1, y + 1);
                let gy = p(x - 1, y + 1) + 2 * p(x, y + 1) + p(x + 1, y + 1) - p(x - 1, y - 1) - 2 * p(x, y - 1) - p(x + 1, y - 1);
                self.gx[y * w + x] = gx as i16;
                self.gy[y * w + x] = gy as i16;
            }
        }
        let diag = ((w * w + h * h) as f32).sqrt().ceil() as usize;
        let rhos = diag + 1;
        self.votes.clear();
        self.votes.resize(ANGLES * rhos, 0);
        self.edges.clear();
        let trig: Vec<(f32, f32)> = (0..ANGLES).map(|k| (k as f32 * PI / ANGLES as f32).sin_cos()).map(|(s, c)| (c, s)).collect();
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let (gx, gy) = (self.gx[y * w + x] as f32, self.gy[y * w + x] as f32);
                let mag = gx.abs() + gy.abs();
                if mag < EDGE {
                    continue;
                }
                self.edges.push([x as f32, y as f32, gx, gy]);
                let a = gy.atan2(gx).rem_euclid(PI);
                let k0 = (a / PI * ANGLES as f32).round() as isize;
                for dk in -2..=2isize {
                    let k = (k0 + dk).rem_euclid(ANGLES as isize) as usize;
                    let (c, s) = trig[k];
                    let r = ((x as f32 * c + y as f32 * s + diag as f32) / 2.0).round() as usize;
                    if r < rhos {
                        self.votes[k * rhos + r] += mag as u32;
                    }
                }
            }
        }
        // The strongest lines (each the most voted of its neighbourhood), as sides: those near
        // level split into above and below the middle, those near upright into left and right.
        let best = self.votes.iter().copied().max().unwrap_or(0);
        if best == 0 {
            return Err(Miss::Nothing);
        }
        let peaks = peaks(&self.votes, rhos, best / 8);
        let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
        let mut sides: [Vec<Line>; 4] = Default::default();
        for &(_, k, r) in peaks.iter().take(60) {
            let (c, s) = trig[k];
            let line = Line { c, s, rho: r as f32 * 2.0 - diag as f32 };
            if self.lines.len() < 24 {
                self.lines.push(line);
            }
            let deg = k as f32 * 180.0 / ANGLES as f32;
            let group = if (55.0..=125.0).contains(&deg) {
                // Near level: its height at the middle.
                if (line.rho - cx * c) / s < cy { 0 } else { 2 }
            } else if !(35.0..145.0).contains(&deg) {
                if (line.rho - cy * s) / c < cx { 3 } else { 1 }
            } else {
                continue;
            };
            if sides[group].len() < CANDIDATES {
                sides[group].push(line);
            }
        }
        // One side missing may be an open book's spine (below).
        if sides.iter().filter(|s| s.is_empty()).count() > 1 {
            return Err(Miss::Nothing);
        }
        // Every combination of a top, right, bottom and left: the quad most edged, largest and
        // paper inside.
        let frame = (w * h) as f32;
        let mut found: Option<(f32, [Line; 4])> = None;
        for t in &sides[0] {
            for r in &sides[1] {
                for b in &sides[2] {
                    for l in &sides[3] {
                        let Some((q, a)) = quad(w, h, [*t, *r, *b, *l]) else { continue };
                        let edged: Vec<f32> = (0..4).map(|i| self.edged(w, h, q[i], q[(i + 1) % 4], &q)).collect();
                        if edged.iter().any(|&e| e < 0.35) {
                            continue;
                        }
                        let fill = self.paper(w, &q, paper);
                        if fill < 0.7 {
                            continue;
                        }
                        let score = edged.iter().sum::<f32>() * (a / frame).sqrt() * fill;
                        if found.is_none_or(|f| score > f.0) {
                            found = Some((score, [*t, *r, *b, *l]));
                        }
                    }
                }
            }
        }
        // An open book: the page's side at the spine is no edge (paper meets paper, in a crease a
        // few levels deep, the facing page often a little lighter). With the other three found,
        // it's looked for across from the third. A page of four edges is kept unless the spine's
        // is clearly larger (a fourth side on a picture's edge, a text block's margin, stops short
        // of the spine): each frame choosing between the two by a hair made the page jump.
        let four = found.and_then(|f| quad(w, h, f.1)).map(|q| q.1);
        let mut spine = None;
        for g in 0..4 {
            // A spine at the frame's very edge still not clearly larger: none can be.
            if let Some(a) = four
                && let (Some(&lo), Some(&la), Some(&lb)) = (sides[(g + 2) % 4].first(), sides[(g + 1) % 4].first(), sides[(g + 3) % 4].first())
            {
                let edge = match g {
                    0 => Line { c: 0.0, s: 1.0, rho: 0.0 },
                    1 => Line { c: 1.0, s: 0.0, rho: w as f32 },
                    2 => Line { c: 0.0, s: 1.0, rho: h as f32 },
                    _ => Line { c: 1.0, s: 0.0, rho: 0.0 },
                };
                let mut lines = [Line::default(); 4];
                (lines[g], lines[(g + 2) % 4], lines[(g + 1) % 4], lines[(g + 3) % 4]) = (edge, lo, la, lb);
                if quad(w, h, lines).is_none_or(|m| m.1 <= 1.15 * a) {
                    continue;
                }
            }
            if let Some((score, lines)) = self.spine(w, h, paper, &sides, g)
                && four.is_none_or(|a| quad(w, h, lines).is_some_and(|s| s.1 > 1.15 * a))
                && (spine.is_none() || found.is_none_or(|f| score > f.0))
            {
                (found, spine) = (Some((score, lines)), Some(g));
            }
        }
        // An open book seen whole: the four edges round its spread, its spine a crease across
        // it. The page nearer the middle is the one taken (the other kept for Book mode).
        if spine.is_none()
            && let Some((score, lines)) = found
            && let Some((g, crease)) = self.split(w, h, paper, lines, up)
        {
            let [t, r, b, l] = lines;
            // The pages either side of the crease (g 0: it runs top to bottom), each with the
            // crease as its spine side.
            let (first, second, sf, ss) = if g == 0 { ([t, crease, b, l], [t, r, b, crease], 1, 3) } else { ([t, r, crease, l], [crease, r, b, l], 2, 0) };
            if let (Some((qa, _)), Some((qb, _))) = (quad(w, h, first), quad(w, h, second)) {
                let near = |q: &[[f32; 2]; 4]| {
                    let (mx, my) = ((q[0][0] + q[1][0] + q[2][0] + q[3][0]) / 4.0, (q[0][1] + q[1][1] + q[2][1] + q[3][1]) / 4.0);
                    (mx - w as f32 / 2.0).powi(2) + (my - h as f32 / 2.0).powi(2)
                };
                let flat = |q: [[f32; 2]; 4]| -> [f32; 8] { std::array::from_fn(|i| q[i / 2][i % 2]) };
                self.halves = Some([flat(qa), flat(qb)]);
                (found, spine) = if near(&qa) <= near(&qb) { (Some((score, first)), Some(sf)) } else { (Some((score, second)), Some(ss)) };
            }
        }
        // Of two near-parallel edges close together, the inner one: a page's edge before the book
        // block's beside it (its stacked pages' edges, its cover) or the board it lies on; once the
        // page is chosen (a spread split by its middle as it was seen), its spine side kept.
        if let Some((score, lines)) = found {
            found = Some((score, self.inner(w, h, paper, lines, spine)));
        }
        // The four sides fitted to their edge points (the votes' angles are 2 degrees apart: a
        // long side's end would be pixels off), then met again; a spine to its crease's (it was
        // found in steps of 2 pixels; strong edges near it are the text beside it).
        let [t, r, b, l] = found.ok_or(Miss::Weak)?.1;
        let corners = |[t, r, b, l]: [Line; 4]| Some([t.meet(&l)?, t.meet(&r)?, b.meet(&r)?, b.meet(&l)?]);
        let rough = corners([t, r, b, l]).ok_or(Miss::Weak)?;
        // Twice: first wide (a vote's line a bin off misses a long side's far end by several
        // pixels), then close to the line that gave.
        let ends = [(t, rough[0], rough[1]), (r, rough[1], rough[2]), (b, rough[2], rough[3]), (l, rough[3], rough[0])];
        let fitted: [Line; 4] = std::array::from_fn(|i| {
            let (line, a, z) = ends[i];
            if spine == Some(i) {
                self.fit_crease(w, h, self.fit_crease(w, h, line, (a, z), 3.0, paper), (a, z), 1.5, paper)
            } else {
                self.fit(self.fit(line, a, z, 8.0), a, z, 2.5)
            }
        });
        let q = corners(fitted).filter(|q| (0..4).all(|i| cross(q[i], q[(i + 1) % 4], q[(i + 2) % 4]) > 0.0)).unwrap_or(rough);
        // A page's paper is near the frame's bright end (the corpus's pages found: 0.81 and up; a
        // row of book spines in a dark room taken by Auto, the Android agent's find: 0.71).
        if self.bright(w, &q) < 0.76 {
            self.halves = None;
            return Err(Miss::Weak);
        }
        // And its sides are a page's: paper against what's round it, along most of at least three.
        if self.sided(w, h, &q) < 0.4 {
            self.halves = None;
            return Err(Miss::Weak);
        }
        Ok([q[0][0], q[0][1], q[1][0], q[1][1], q[2][0], q[2][1], q[3][0], q[3][1]])
    }

    /// A crease across a four-edge quad (its sides `lines`: top, right, bottom, left) splitting it
    /// into the two pages of an open book's spread: running up and down the frame as it's held
    /// (`up`: a book held up to the camera), 35% to 65% of the way along the top and bottom and
    /// near parallel to the sides, a faint edge with paper either side (`crease`) along 70% of it,
    /// the light dipping toward it from both sides at 80% of the places along it (a gutter's
    /// shadow; print crossing a line is here and there, a column's gap has no dip) and shallow (not
    /// a printed rule: under 40 levels at the middle of its places). The quad wider than tall by a
    /// tenth, and both pages page-shaped (taller than wide, by no more than 2.5) and mostly paper:
    /// a sheet or a card has no such crease. The pair it runs between (0: top to bottom in the
    /// working frame, 1: left to right) and its line; none when there's no such crease.
    fn split(&self, w: usize, h: usize, paper: u8, lines: [Line; 4], up: usize) -> Option<(usize, Line)> {
        let (q, _) = quad(w, h, lines)?;
        let at = |a: [f32; 2], b: [f32; 2], u: f32| [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u];
        let len = |a: [f32; 2], b: [f32; 2]| ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        // Top to bottom: along TL-TR and BL-BR; left to right: along TL-BL and TR-BR.
        let (g, (a0, a1), (b0, b1)) = if up == 0 { (0, (q[0], q[1]), (q[3], q[2])) } else { (1, (q[0], q[3]), (q[1], q[2])) };
        // Along the crease and across it, for the spread and each page: a spread is wider than
        // tall by a tenth (most sheets are no spread: looked at no further).
        let sides = |q: &[[f32; 2]; 4]| if g == 0 { (len(q[0], q[3]) + len(q[1], q[2]), len(q[0], q[1]) + len(q[3], q[2])) } else { (len(q[0], q[1]) + len(q[3], q[2]), len(q[0], q[3]) + len(q[1], q[2])) };
        let (along, across) = sides(&q);
        if across < 1.1 * along {
            return None;
        }
        let n = len(a0, a1).min(len(b0, b1)).max(1.0);
        let try_at = |u: f32, v: f32, need: f32| -> Option<f32> {
            if !(0.35..=0.65).contains(&u) || !(0.35..=0.65).contains(&v) || (u - v).abs() * n > 8.0 {
                return None;
            }
            let s = self.crease(w, h, at(a0, a1, u), at(b0, b1, v), paper, need);
            (s >= need).then_some(s)
        };
        let px = |x: f32, y: f32| (x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32).then(|| self.blur[y as usize * w + x as usize] as f32);
        // How the light dips toward the line u-v: at 32 places, the paper 7 to 10 px either side
        // (the darker side's) less the darkest within 3; the share dipping 4 or more, and the
        // middle depth.
        let dip = |u: f32, v: f32| -> Option<(f32, f32)> {
            let (p, e) = (at(a0, a1, u), at(b0, b1, v));
            let (dx, dy) = (e[0] - p[0], e[1] - p[1]);
            let l = (dx * dx + dy * dy).sqrt().max(1.0);
            let (nx, ny) = (-dy / l, dx / l);
            let mut dips: Vec<f32> = (0..32)
                .filter_map(|i| {
                    let t = 0.08 + 0.84 * (i as f32 + 0.5) / 32.0;
                    let (x, y) = (p[0] + dx * t, p[1] + dy * t);
                    let side = |s: f32| -> Option<f32> { Some((7..=10).map(|o| px(x + nx * s * o as f32, y + ny * s * o as f32)).sum::<Option<f32>>()? / 4.0) };
                    let low = (-3..=3).filter_map(|o| px(x + nx * o as f32, y + ny * o as f32)).fold(f32::MAX, f32::min);
                    Some(side(1.0)?.min(side(-1.0)?) - low)
                })
                .collect();
            if dips.len() < 20 {
                return None;
            }
            let share = dips.iter().filter(|&&d| d >= 4.0).count() as f32 / dips.len() as f32;
            dips.sort_by(f32::total_cmp);
            Some((share, dips[dips.len() / 2]))
        };
        // Every other step, three tilts either way: of the lines that are a crease (a text block's
        // edge beside the gutter is one as much as the gutter is), the one the light dips toward
        // most.
        let mut best: Option<(f32, f32, f32)> = None;
        let mut u = 0.35;
        while u <= 0.65 {
            for dk in [-6.0, -3.0, 0.0, 3.0, 6.0] {
                let v = u + dk / n;
                if try_at(u, v, 0.6).is_some()
                    && let Some((share, _)) = dip(u, v)
                    && best.is_none_or(|b| share > b.0)
                {
                    best = Some((share, u, v));
                }
            }
            u += 2.0 / n;
        }
        let (_, u0, v0) = best?;
        // Of its neighbours that are a crease, again the one the light dips toward most.
        let mut fine: Option<(f32, f32, f32, f32)> = None;
        for du in -2..=2 {
            for dv in -2..=2 {
                let (u, v) = (u0 + du as f32 / n, v0 + dv as f32 / n);
                if try_at(u, v, 0.7).is_some()
                    && let Some((share, depth)) = dip(u, v)
                    && fine.is_none_or(|f| share > f.0)
                {
                    fine = Some((share, depth, u, v));
                }
            }
        }
        let (share, depth, u, v) = fine?;
        if share < 0.8 || depth >= 40.0 {
            return None;
        }
        let (p, e) = (at(a0, a1, u), at(b0, b1, v));
        let (dx, dy) = (e[0] - p[0], e[1] - p[1]);
        let l = (dx * dx + dy * dy).sqrt().max(1.0);
        let crease = Line { c: -dy / l, s: dx / l, rho: -dy / l * p[0] + dx / l * p[1] };
        let [t, r, b, lf] = lines;
        let halves = if g == 0 { [[t, crease, b, lf], [t, r, b, crease]] } else { [[t, r, crease, lf], [crease, r, b, lf]] };
        for half in halves {
            let (hq, _) = quad(w, h, half)?;
            let (ha, hc) = sides(&hq);
            if ha < 0.9 * hc || ha > 2.5 * hc || self.paper(w, &hq, paper) < 0.7 {
                return None;
            }
        }
        Some((g, crease))
    }

    /// How bright quad `q`'s inside is for the frame: the median light of a grid over it (in 12% from
    /// its sides) over the frame's 90th percentile. A page's paper is near the frame's bright end;
    /// "paper" being the lighter of the frame's two lights (`otsu`), a row of book spines in a dark
    /// room passes for it.
    fn bright(&self, w: usize, q: &[[f32; 2]; 4]) -> f32 {
        let mut hist = [0u32; 256];
        for &p in &self.blur {
            hist[p as usize] += 1;
        }
        let (mut seen, top) = (0usize, self.blur.len() * 9 / 10);
        let p90 = hist.iter().position(|&n| {
            seen += n as usize;
            seen > top
        }).unwrap_or(255) as f32;
        let n = 12;
        let mut inside: Vec<u8> = (0..n * n)
            .filter_map(|k| {
                let (u, v) = (0.12 + 0.76 * ((k % n) as f32 + 0.5) / n as f32, 0.12 + 0.76 * ((k / n) as f32 + 0.5) / n as f32);
                let x = (1.0 - u) * (1.0 - v) * q[0][0] + u * (1.0 - v) * q[1][0] + u * v * q[2][0] + (1.0 - u) * v * q[3][0];
                let y = (1.0 - u) * (1.0 - v) * q[0][1] + u * (1.0 - v) * q[1][1] + u * v * q[2][1] + (1.0 - u) * v * q[3][1];
                (x >= 0.0 && y >= 0.0).then(|| self.blur.get(y as usize * w + x as usize).copied()).flatten()
            })
            .collect();
        if inside.is_empty() {
            return 0.0;
        }
        let mid = inside.len() / 2;
        *inside.select_nth_unstable(mid).1 as f32 / p90.max(1.0)
    }

    /// How much quad `q` is a page by its sides: for each side, the share of 24 places along it
    /// where the paper 4 to 8 px inside is 20 levels lighter than what's 4 to 8 px outside (a side
    /// with fewer than 8 places in the frame passes: it can't be judged); the least of the best
    /// three (a book's spine side is paper meeting paper).
    fn sided(&self, w: usize, h: usize, q: &[[f32; 2]; 4]) -> f32 {
        let (mx, my) = ((q[0][0] + q[1][0] + q[2][0] + q[3][0]) / 4.0, (q[0][1] + q[1][1] + q[2][1] + q[3][1]) / 4.0);
        let px = |x: f32, y: f32| (x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32).then(|| self.blur[y as usize * w + x as usize] as f32);
        let mut shares: [f32; 4] = std::array::from_fn(|i| {
            let (a, b) = (q[i], q[(i + 1) % 4]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len = (dx * dx + dy * dy).sqrt().max(1.0);
            let (mut nx, mut ny) = (-dy / len, dx / len);
            if nx * (mx - a[0]) + ny * (my - a[1]) < 0.0 {
                (nx, ny) = (-nx, -ny);
            }
            let (mut hits, mut n) = (0, 0);
            for k in 0..24 {
                let t = 0.08 + 0.84 * k as f32 / 23.0;
                let (x, y) = (a[0] + dx * t, a[1] + dy * t);
                let side = |s: f32| -> Option<f32> { Some([4.0, 6.0, 8.0].iter().map(|o| px(x + nx * s * o, y + ny * s * o)).sum::<Option<f32>>()? / 3.0) };
                if let (Some(inside), Some(outside)) = (side(1.0), side(-1.0)) {
                    n += 1;
                    hits += (inside - outside >= 20.0) as u32;
                }
            }
            // A side whose outside is mostly past the frame (a page filling it) can't be judged.
            if n < 8 { 1.0 } else { hits as f32 / n as f32 }
        });
        shares.sort_by(f32::total_cmp);
        shares[1]
    }

    /// Side `g` (0 top, 1 right, 2 bottom, 3 left) as an open book's spine, the other three the
    /// strongest of their candidates: the line between the sides beside it, near parallel to the
    /// one across, most along its length a faint edge, either way, with paper on both sides; then a
    /// page held to more than any other, a side being faint: the three sides mostly edge, nearly
    /// all paper in a band just inside its edges (a page's margins; a picture may fill its middle,
    /// though not most of it), none of its three edges a seam within the page (`seam`: a
    /// picture's frame, a text block's margin), and its corners on paper (`cornered`). Its score
    /// and the four sides.
    fn spine(&self, w: usize, h: usize, paper: u8, sides: &[Vec<Line>; 4], g: usize) -> Option<(f32, [Line; 4])> {
        let (o, a, b) = ((g + 2) % 4, (g + 1) % 4, (g + 3) % 4);
        let (lo, la, lb) = (*sides[o].first()?, *sides[a].first()?, *sides[b].first()?);
        let (pa, pb) = (lo.meet(&la)?, lo.meet(&lb)?);
        // Along each side beside it, from the corner across, away from that side.
        let middle = (lo.c * w as f32 / 2.0 + lo.s * h as f32 / 2.0 - lo.rho).signum();
        let away = |l: &Line| if (lo.c * -l.s + lo.s * l.c) * middle >= 0.0 { [-l.s, l.c] } else { [l.s, -l.c] };
        let (da, db) = (away(&la), away(&lb));
        let at = |p: [f32; 2], d: [f32; 2], k: f32| [p[0] + d[0] * k, p[1] + d[1] * k];
        let inside = |p: [f32; 2]| p[0] >= 1.0 && p[1] >= 1.0 && p[0] < (w - 1) as f32 && p[1] < (h - 1) as f32;
        // Every other step along the sides, three tilts either way (a line a step off may score a
        // little under: 0.6 to be a candidate), then the best one's neighbours two steps round,
        // the line needing 0.7 as ever.
        let try_at = |k: i32, kq: i32, need: f32, best: &mut Option<(f32, i32, i32)>| {
            let (p, q) = (at(pa, da, k as f32), at(pb, db, kq as f32));
            if inside(p) && inside(q) {
                let s = self.crease(w, h, p, q, paper, need);
                if s >= need && best.is_none_or(|b| s > b.0) {
                    *best = Some((s, k, kq));
                }
            }
        };
        let mut coarse = None;
        for k in ((w.min(h) / 4) as i32..w.max(h) as i32).step_by(2) {
            if !inside(at(pa, da, k as f32)) {
                break;
            }
            for dk in [-6, -3, 0, 3, 6] {
                try_at(k, k + dk, 0.6, &mut coarse);
            }
        }
        let (_, k0, q0) = coarse?;
        let mut best = None;
        for dk in -2..=2 {
            for dq in -2..=2 {
                try_at(k0 + dk, q0 + dq, 0.7, &mut best);
            }
        }
        let (crease, k, kq) = best?;
        let (p, q) = (at(pa, da, k as f32), at(pb, db, kq as f32));
        let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
        let len = (dx * dx + dy * dy).sqrt().max(1.0);
        let (c, s) = (-dy / len, dx / len);
        let mut lines = [Line::default(); 4];
        (lines[g], lines[o], lines[a], lines[b]) = (Line { c, s, rho: c * p[0] + s * p[1] }, lo, la, lb);
        let (corners, area) = quad(w, h, lines)?;
        let edged: f32 = [o, a, b].iter().map(|&i| self.edged(w, h, corners[i], corners[(i + 1) % 4], &corners)).try_fold(0.0, |sum, e| (e >= 0.6).then_some(sum + e))?;
        let band = self.band(w, &corners, paper);
        if !self.cornered(w, &corners, paper, o) {
            return None;
        }
        if band < 0.85 || self.paper(w, &corners, paper) < 0.5 || [o, a, b].iter().any(|&i| self.seam(w, h, corners[i], corners[(i + 1) % 4], &corners, paper) > 0.6) {
            return None;
        }
        Some(((edged + crease) * (area / (w * h) as f32).sqrt() * band, lines))
    }

    /// Whether every corner of quad `q` is on paper just inside it: at three of four points 5% to
    /// 11% of the way to the middle (a gutter's shadow may darken one). A spine found on the facing
    /// page's text margin, past the gutter, carries the page's top and bottom on into the air
    /// over the gutter's dip, where its corners are. One of the two corners at side `held` (across
    /// from the spine) may be off it: the thumb holding the book open there.
    fn cornered(&self, w: usize, q: &[[f32; 2]; 4], paper: u8, held: usize) -> bool {
        let (mx, my) = ((q[0][0] + q[1][0] + q[2][0] + q[3][0]) / 4.0, (q[0][1] + q[1][1] + q[2][1] + q[3][1]) / 4.0);
        let on_paper = |c: &[f32; 2]| {
            let on = |f: f32| {
                let (x, y) = (c[0] + (mx - c[0]) * f, c[1] + (my - c[1]) * f);
                x >= 0.0 && y >= 0.0 && self.blur.get(y as usize * w + x as usize).is_some_and(|&p| p > paper)
            };
            [0.05, 0.07, 0.09, 0.11].into_iter().filter(|&f| on(f)).count() >= 3
        };
        // A left page's bottom-left under the left thumb, as a right-handed person holds a book
        // open to photograph it (the owner's book3: its left pages were outlined in 38% of frames,
        // its right pages in 64%; now 62% and 71%).
        let mut off = (0..4).filter(|&i| !on_paper(&q[i]));
        match (off.next(), off.next()) {
            (None, _) => true,
            (Some(i), None) => i == held || i == (held + 1) % 4,
            _ => false,
        }
    }

    /// The share of a band just inside quad `q`'s edges (6% in from each) lighter than `paper`.
    fn band(&self, w: usize, q: &[[f32; 2]; 4], paper: u8) -> f32 {
        let n = 20;
        let mut light = 0;
        for i in 0..n {
            let t = 0.1 + 0.8 * (i as f32 + 0.5) / n as f32;
            for (u, v) in [(t, 0.06), (0.94, t), (t, 0.94), (0.06, t)] {
                let x = (1.0 - u) * (1.0 - v) * q[0][0] + u * (1.0 - v) * q[1][0] + u * v * q[2][0] + (1.0 - u) * v * q[3][0];
                let y = (1.0 - u) * (1.0 - v) * q[0][1] + u * (1.0 - v) * q[1][1] + u * v * q[2][1] + (1.0 - u) * v * q[3][1];
                light += self.blur.get(y as usize * w + x as usize).is_some_and(|&p| p > paper) as u32;
            }
        }
        light as f32 / (4 * n) as f32
    }

    /// How much of side `a`-`b` of quad `q` is a seam within paper, not a page's edge: the share
    /// of points where 6 pixels in and 6 out are both paper and within 10 levels of each other (a
    /// text block's margin, a picture's frame; a page's edge has what's around the page outside,
    /// a step darker even on a white desk; past the frame: no seam).
    fn seam(&self, w: usize, h: usize, a: [f32; 2], b: [f32; 2], q: &[[f32; 2]; 4], paper: u8) -> f32 {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dy * dy).sqrt().max(1.0);
        let (mx, my) = ((q[0][0] + q[1][0] + q[2][0] + q[3][0]) / 4.0, (q[0][1] + q[1][1] + q[2][1] + q[3][1]) / 4.0);
        let (mut nx, mut ny) = (-dy / len, dx / len);
        if nx * (mx - a[0]) + ny * (my - a[1]) > 0.0 {
            (nx, ny) = (-nx, -ny);
        }
        let n = 20;
        let at = |x: f32, y: f32| (x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32).then(|| self.blur[y as usize * w + x as usize]);
        let seams = (0..n)
            .filter(|&i| {
                let t = 0.1 + 0.8 * (i as f32 + 0.5) / n as f32;
                let (x, y) = (a[0] + dx * t, a[1] + dy * t);
                match (at(x + nx * 6.0, y + ny * 6.0), at(x - nx * 6.0, y - ny * 6.0)) {
                    (Some(o), Some(i)) => o > paper && i > paper && o.abs_diff(i) <= 10,
                    _ => false,
                }
            })
            .count();
        seams as f32 / n as f32
    }

    /// How much of `a`-`b` is a faint edge across it (either way, each point allowed two pixels
    /// off: the crease bends a little with the page) with paper on both sides: a spine's crease.
    /// 0 once it can't reach `need` (most lines tried are nowhere near one).
    fn crease(&self, w: usize, h: usize, a: [f32; 2], b: [f32; 2], paper: u8, need: f32) -> f32 {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dy * dy).sqrt().max(1.0);
        let (nx, ny) = (-dy / len, dx / len);
        let light = |x: f32, y: f32| x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32 && self.blur[y as usize * w + x as usize] > paper;
        let n = 24;
        let misses = n - (need * n as f32).ceil() as u32;
        let mut hits = 0;
        for i in 0..n {
            if i - hits > misses {
                return 0.0;
            }
            let t = (i as f32 + 0.5) / n as f32 * 0.9 + 0.05;
            let (x, y) = (a[0] + dx * t, a[1] + dy * t);
            if !(light(x + nx * 6.0, y + ny * 6.0) && light(x - nx * 6.0, y - ny * 6.0)) {
                continue;
            }
            let hit = (-2..=2).any(|o| {
                let (x, y) = (x + nx * o as f32, y + ny * o as f32);
                if x < 1.0 || y < 1.0 || x >= (w - 1) as f32 || y >= (h - 1) as f32 {
                    return false;
                }
                let k = y as usize * w + x as usize;
                let (gx, gy) = (self.gx[k] as f32, self.gy[k] as f32);
                let across = (gx * nx + gy * ny).abs();
                across >= FAINT && across * across >= 0.64 * (gx * gx + gy * gy)
            });
            hits += hit as u32;
        }
        hits as f32 / n as f32
    }

    /// `line` fitted (total least squares) to the edge points within `near` pixels of it between
    /// `a` and `z` whose gradient crosses it; itself when there are too few.
    fn fit(&self, line: Line, a: [f32; 2], z: [f32; 2], near: f32) -> Line {
        let (dx, dy) = (z[0] - a[0], z[1] - a[1]);
        let len2 = (dx * dx + dy * dy).max(1.0);
        let near: Vec<(f32, f32, f32)> = self
            .edges
            .iter()
            .filter(|e| {
                let t = ((e[0] - a[0]) * dx + (e[1] - a[1]) * dy) / len2;
                let mag = (e[2] * e[2] + e[3] * e[3]).sqrt();
                (0.03..=0.97).contains(&t) && (e[0] * line.c + e[1] * line.s - line.rho).abs() <= near && (e[2] * line.c + e[3] * line.s).abs() >= 0.9 * mag
            })
            .map(|e| (e[0], e[1], e[2].abs() + e[3].abs()))
            .collect();
        through(&near).unwrap_or(line)
    }

    /// A spine fitted as `fit` fits a side, to its crease's points: along its ends `a`-`z`, within
    /// `near` pixels of `line`, where it's most a faint edge across (either way, paper on both
    /// sides); itself when there are too few.
    fn fit_crease(&self, w: usize, h: usize, line: Line, (a, z): ([f32; 2], [f32; 2]), near: f32, paper: u8) -> Line {
        let (dx, dy) = (z[0] - a[0], z[1] - a[1]);
        let (nx, ny) = (line.c, line.s);
        let light = |x: f32, y: f32| x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32 && self.blur[y as usize * w + x as usize] > paper;
        let n = 48;
        let points: Vec<(f32, f32, f32)> = (0..n)
            .filter_map(|i| {
                let t = (i as f32 + 0.5) / n as f32 * 0.94 + 0.03;
                // The line's foot here: the point along a-z moved onto the line.
                let (x, y) = (a[0] + dx * t, a[1] + dy * t);
                let off = x * nx + y * ny - line.rho;
                let (x, y) = (x - nx * off, y - ny * off);
                if !(light(x + nx * 6.0, y + ny * 6.0) && light(x - nx * 6.0, y - ny * 6.0)) {
                    return None;
                }
                let steps = (near * 2.0) as i32;
                (-steps..=steps)
                    .filter_map(|o| {
                        let (x, y) = (x + nx * o as f32 * 0.5, y + ny * o as f32 * 0.5);
                        if x < 1.0 || y < 1.0 || x >= (w - 1) as f32 || y >= (h - 1) as f32 {
                            return None;
                        }
                        let k = y as usize * w + x as usize;
                        let (gx, gy) = (self.gx[k] as f32, self.gy[k] as f32);
                        let across = (gx * nx + gy * ny).abs();
                        (across >= FAINT && across * across >= 0.64 * (gx * gx + gy * gy)).then_some((x, y, across))
                    })
                    .max_by(|p, q| p.2.total_cmp(&q.2))
            })
            .collect();
        through(&points).unwrap_or(line)
    }

    /// How much of side `a`-`b` of quad `q` is an edge, lighter on the quad's side (its share of
    /// points along it, each allowed a pixel off).
    fn edged(&self, w: usize, h: usize, a: [f32; 2], b: [f32; 2], q: &[[f32; 2]; 4]) -> f32 {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dy * dy).sqrt().max(1.0);
        // The normal toward the quad's middle.
        let (mx, my) = ((q[0][0] + q[1][0] + q[2][0] + q[3][0]) / 4.0, (q[0][1] + q[1][1] + q[2][1] + q[3][1]) / 4.0);
        let (mut nx, mut ny) = (-dy / len, dx / len);
        if nx * (mx - a[0]) + ny * (my - a[1]) < 0.0 {
            (nx, ny) = (-nx, -ny);
        }
        let n = 40;
        let mut hits = 0;
        for i in 0..n {
            let t = (i as f32 + 0.5) / n as f32 * 0.9 + 0.05;
            let hit = (-1..=1).any(|o| {
                let (x, y) = (a[0] + dx * t + nx * o as f32, a[1] + dy * t + ny * o as f32);
                if x < 1.0 || y < 1.0 || x >= (w - 1) as f32 || y >= (h - 1) as f32 {
                    return false;
                }
                let k = y as usize * w + x as usize;
                let (gx, gy) = (self.gx[k] as f32, self.gy[k] as f32);
                let mag = gx.abs() + gy.abs();
                mag >= EDGE && (gx * nx + gy * ny) >= 0.8 * (gx * gx + gy * gy).sqrt()
            });
            hits += hit as u32;
        }
        hits as f32 / n as f32
    }

    /// The share of quad `q`'s inside (a grid of points, in from its sides) lighter than `paper`.
    fn paper(&self, w: usize, q: &[[f32; 2]; 4], paper: u8) -> f32 {
        let n = 12;
        let mut light = 0;
        for i in 0..n {
            for k in 0..n {
                let (u, v) = (0.08 + 0.84 * (i as f32 + 0.5) / n as f32, 0.08 + 0.84 * (k as f32 + 0.5) / n as f32);
                let x = (1.0 - u) * (1.0 - v) * q[0][0] + u * (1.0 - v) * q[1][0] + u * v * q[2][0] + (1.0 - u) * v * q[3][0];
                let y = (1.0 - u) * (1.0 - v) * q[0][1] + u * (1.0 - v) * q[1][1] + u * v * q[2][1] + (1.0 - u) * v * q[3][1];
                light += (self.blur.get(y as usize * w + x as usize).is_some_and(|&p| p > paper)) as u32;
            }
        }
        light as f32 / (n * n) as f32
    }
}

/// A line, `x cos + y sin = rho`.
#[derive(Clone, Copy, Debug, Default)]
struct Line {
    c: f32,
    s: f32,
    rho: f32,
}

impl Line {
    fn meet(&self, o: &Line) -> Option<[f32; 2]> {
        let det = self.c * o.s - self.s * o.c;
        if det.abs() < 1e-3 {
            return None;
        }
        Some([(self.rho * o.s - self.s * o.rho) / det, (self.c * o.rho - self.rho * o.c) / det])
    }
}

/// Hough angles over half a turn (2 degrees each), the least edge's strength (a Sobel sum), the
/// least a spine's crease has across it (paper meeting paper: 20 to 50 where it's deepest), and
/// the candidate lines kept for each side.
const ANGLES: usize = 90;
const EDGE: f32 = 60.0;
const FAINT: f32 = 12.0;
const CANDIDATES: usize = 5;
/// A page's own edge inside a side (`inner_of`): how unlike the page's paper (levels) what lies
/// between the two is, how near (px, past the side's own blur) and how far in (of the page's span)
/// it may be, and how much of it an edge.
const BAND: f32 = 20.0;
const INNER_NEAR: i32 = 6;
const INNER_FAR: f32 = 0.12;
const INNER_EDGED: f32 = 0.85;
const PI: f32 = std::f32::consts::PI;

/// The Hough votes' peaks of at least `floor` (each the most voted of its neighbourhood: 3 angles
/// and 3 distances either way), strongest first, as (votes, angle, distance). Across the half turn
/// a line's distance changes sign (its angle 0 is angle 180, the far side of the origin), so a
/// line near upright, voted for at both ends of the angles, is one peak, not two.
fn peaks(votes: &[u32], rhos: usize, floor: u32) -> Vec<(u32, usize, usize)> {
    let mut peaks = Vec::new();
    for k in 0..ANGLES {
        for r in 0..rhos {
            let v = votes[k * rhos + r];
            if v < floor.max(1) {
                continue;
            }
            let local = (-3..=3isize).all(|dk| {
                let at = k as isize + dk;
                let kk = at.rem_euclid(ANGLES as isize) as usize;
                let rc = if (0..ANGLES as isize).contains(&at) { r } else { rhos - 1 - r };
                (rc.saturating_sub(3)..(rc + 4).min(rhos)).all(|rr| votes[kk * rhos + rr] < v || (votes[kk * rhos + rr] == v && (kk, rr) <= (k, r)))
            });
            if local {
                peaks.push((v, k, r));
            }
        }
    }
    peaks.sort_unstable_by_key(|p| std::cmp::Reverse(p.0));
    peaks
}

/// A 3 x 3 mean.
fn box3(src: &[u8], out: &mut Vec<u8>, w: usize, h: usize) {
    out.clear();
    out.resize(w * h, 0);
    for y in 0..h {
        let (y0, y1) = (y.saturating_sub(1), (y + 1).min(h - 1));
        for x in 0..w {
            let (x0, x1) = (x.saturating_sub(1), (x + 1).min(w - 1));
            let mut s = 0u32;
            for yy in [y0, y, y1] {
                s += src[yy * w + x0] as u32 + src[yy * w + x] as u32 + src[yy * w + x1] as u32;
            }
            out[y * w + x] = (s / 9) as u8;
        }
    }
}

/// Otsu's threshold of `v`, and how far apart the means of the levels it splits are.
fn otsu(v: &[u8]) -> (u8, f32) {
    let mut hist = [0u64; 256];
    for &p in v {
        hist[p as usize] += 1;
    }
    let total = v.len() as f64;
    let sum: f64 = hist.iter().enumerate().map(|(i, &n)| i as f64 * n as f64).sum();
    let (mut wb, mut sb, mut best, mut t, mut apart) = (0f64, 0f64, 0f64, 0u8, 0f64);
    for (i, &n) in hist.iter().enumerate() {
        wb += n as f64;
        if wb == 0.0 || wb == total {
            continue;
        }
        sb += i as f64 * n as f64;
        let (mb, mf) = (sb / wb, (sum - sb) / (total - wb));
        let between = wb * (total - wb) * (mb - mf) * (mb - mf);
        if between > best {
            (best, t, apart) = (between, i as u8, mf - mb);
        }
    }
    (t, apart as f32)
}

/// The line through weighted points (x, y, weight), total least squares; none for fewer than 12.
fn through(points: &[(f32, f32, f32)]) -> Option<Line> {
    let n: f32 = points.iter().map(|p| p.2).sum();
    if points.len() < 12 || n <= 0.0 {
        return None;
    }
    let (mx, my) = (points.iter().map(|p| p.2 * p.0).sum::<f32>() / n, points.iter().map(|p| p.2 * p.1).sum::<f32>() / n);
    let (mut cxx, mut cyy, mut cxy) = (0f32, 0f32, 0f32);
    for &(x, y, m) in points {
        cxx += m * (x - mx) * (x - mx);
        cyy += m * (y - my) * (y - my);
        cxy += m * (x - mx) * (y - my);
    }
    // The direction of least spread is the normal.
    let theta = 0.5 * (2.0 * cxy).atan2(cxx - cyy) + PI / 2.0;
    let (s, c) = theta.sin_cos();
    Some(Line { c, s, rho: mx * c + my * s })
}

/// The quad four sides make (TL, TR, BR, BL) and its area, when it's in the frame (a little past
/// its edges at most), at least 8% of it, and convex.
fn quad(w: usize, h: usize, [t, r, b, l]: [Line; 4]) -> Option<([[f32; 2]; 4], f32)> {
    let q = [t.meet(&l)?, t.meet(&r)?, b.meet(&r)?, b.meet(&l)?];
    let slack = 0.03 * w.max(h) as f32;
    if q.iter().any(|p| p[0] < -slack || p[1] < -slack || p[0] > w as f32 + slack || p[1] > h as f32 + slack) {
        return None;
    }
    let a = area_px(&q);
    // A page far off is small (5% of the frame: a sheet across a desk); one under 8% is page-shaped,
    // not a strip of a page's text or the band between two pictures.
    let side = |i: usize| ((q[i][0] - q[(i + 1) % 4][0]).powi(2) + (q[i][1] - q[(i + 1) % 4][1]).powi(2)).sqrt();
    let aspect = (side(0) + side(2)) / (side(1) + side(3)).max(1.0);
    if a < (w * h) as f32 * 0.08 && !(0.5..=2.0).contains(&aspect) {
        return None;
    }
    (a >= (w * h) as f32 * 0.05 && (0..4).all(|i| cross(q[i], q[(i + 1) % 4], q[(i + 2) % 4]) > 0.0)).then_some((q, a))
}

fn cross(o: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

/// Four points as TL, TR, BR, BL: by angle about their centre, the top-left first.
fn order(q: [[f32; 2]; 4]) -> [[f32; 2]; 4] {
    let (cx, cy) = (q.iter().map(|p| p[0]).sum::<f32>() / 4.0, q.iter().map(|p| p[1]).sum::<f32>() / 4.0);
    let mut v = q.to_vec();
    v.sort_by(|a, b| (a[1] - cy).atan2(a[0] - cx).total_cmp(&(b[1] - cy).atan2(b[0] - cx)));
    // Sorted clockwise from the left (angle -pi); the top-left is the one with the least x + y.
    let tl = (0..4).min_by(|&a, &b| (v[a][0] + v[a][1]).total_cmp(&(v[b][0] + v[b][1]))).unwrap_or(0);
    std::array::from_fn(|i| v[(tl + i) % 4])
}

fn area_px(q: &[[f32; 2]; 4]) -> f32 {
    (0..4).map(|i| q[i][0] * q[(i + 1) % 4][1] - q[(i + 1) % 4][0] * q[i][1]).sum::<f32>().abs() / 2.0
}

fn area(q: &[f32; 8]) -> f32 {
    area_px(&std::array::from_fn(|i| [q[i * 2], q[i * 2 + 1]]))
}

/// Whether a quad is small in the frame (under `SMALL_AREA`): move closer.
fn small_quad(q: &[f32; 8]) -> bool {
    area(q) < SMALL_AREA
}

/// True if fewer than two corners of working-frame quad `q` have drifted onto or past the border.
fn in_bounds(q: &[f32; 8], w: f32, h: f32) -> bool {
    let margin = 2.0;
    let out = (0..4).filter(|&i| {
        let (x, y) = (q[i * 2], q[i * 2 + 1]);
        x <= margin || y <= margin || x >= w - margin || y >= h - margin
    }).count();
    out < 2
}

/// True if a normalised upright quad has >=2 corners sitting right on the frame border.
fn pushed_out(q: &[f32; 8]) -> bool {
    let out = (0..4).filter(|&i| {
        let (x, y) = (q[i * 2], q[i * 2 + 1]);
        x <= 0.005 || y <= 0.005 || x >= 0.995 || y >= 0.995
    }).count();
    out >= 2
}

/// How far a quad moved by its second nearest corner, normalised: two corners agreeing (one side
/// found elsewhere moves only two).
fn agreed(a: &[f32; 8], b: &[f32; 8]) -> f32 {
    let mut d: [f32; 4] = std::array::from_fn(|i| ((a[i * 2] - b[i * 2]).powi(2) + (a[i * 2 + 1] - b[i * 2 + 1]).powi(2)).sqrt());
    d.sort_by(f32::total_cmp);
    d[1]
}

/// The most any corner moved, normalised.
fn moved(a: &[f32; 8], b: &[f32; 8]) -> f32 {
    (0..4).map(|i| ((a[i * 2] - b[i * 2]).powi(2) + (a[i * 2 + 1] - b[i * 2 + 1]).powi(2)).sqrt()).fold(0.0, f32::max)
}

/// [`upright`]'s inverse: a quad normalised to the upright frame, in the working frame's pixels, as
/// TL, TR, BR, BL there.
fn working(q: [f32; 8], w: f32, h: f32, rotation: u32) -> [f32; 8] {
    let pts: [[f32; 2]; 4] = std::array::from_fn(|i| {
        let (u, v) = (q[i * 2], q[i * 2 + 1]);
        let (x, y) = match rotation % 360 {
            90 => (v, 1.0 - u),
            180 => (1.0 - u, 1.0 - v),
            270 => (1.0 - v, u),
            _ => (u, v),
        };
        [x * w, y * h]
    });
    let o = order(pts);
    std::array::from_fn(|i| o[i / 2][i % 2])
}

/// The working frame's quad, normalised and turned upright (the frame turned `rotation` degrees
/// clockwise to stand), as TL, TR, BR, BL.
fn upright(q: [f32; 8], w: f32, h: f32, rotation: u32) -> [f32; 8] {
    let pts: [[f32; 2]; 4] = std::array::from_fn(|i| {
        let (x, y) = (q[i * 2] / w, q[i * 2 + 1] / h);
        match rotation % 360 {
            90 => [1.0 - y, x],
            180 => [1.0 - x, 1.0 - y],
            270 => [y, 1.0 - x],
            _ => [x, y],
        }
    });
    let o = order(pts);
    std::array::from_fn(|i| o[i / 2][i % 2].clamp(0.0, 1.0))
}

/// The detail in the middle of the frame (its central 60%): low when the frame is blurred (sharp
/// text is several hundred, a smear tens).
fn detail(v: &[u8], w: usize, h: usize) -> f32 {
    laplacian(v, w, (w / 5).max(1), w * 4 / 5, (h / 5).max(1), h * 4 / 5)
}

/// Laplacian variance (defocus) and contrast-invariant `blur_index = lap_var / mean(gx^2 + gy^2)`
/// (motion blur) over the quad's inner box in one pass.
fn focus_metrics(v: &[u8], w: usize, h: usize, q: &[f32; 8]) -> (f32, f32) {
    let xs = [q[0], q[2], q[4], q[6]];
    let ys = [q[1], q[3], q[5], q[7]];
    let (x0, x1) = (xs.iter().cloned().fold(f32::MAX, f32::min), xs.iter().cloned().fold(f32::MIN, f32::max));
    let (y0, y1) = (ys.iter().cloned().fold(f32::MAX, f32::min), ys.iter().cloned().fold(f32::MIN, f32::max));
    let (mx, my) = ((x1 - x0) * 0.15, (y1 - y0) * 0.15);
    let (ax, bx) = (((x0 + mx) as usize).max(1), ((x1 - mx) as usize).min(w - 1));
    let (ay, by) = (((y0 + my) as usize).max(1), ((y1 - my) as usize).min(h - 1));
    let (mut s, mut s2, mut g2, mut n) = (0f64, 0f64, 0f64, 0f64);
    for y in (ay..by).step_by(2) {
        for x in (ax..bx).step_by(2) {
            let (c, l, r, u, d) = (
                v[y * w + x] as i32,
                v[y * w + x - 1] as i32,
                v[y * w + x + 1] as i32,
                v[(y - 1) * w + x] as i32,
                v[(y + 1) * w + x] as i32,
            );
            let lap = 4 * c - l - r - u - d;
            let (dx, dy) = (r - l, d - u);
            s += lap as f64;
            s2 += (lap * lap) as f64;
            g2 += (dx * dx + dy * dy) as f64;
            n += 1.0;
        }
    }
    if n == 0.0 {
        return (0.0, 0.0);
    }
    let lap_var = (s2 / n - (s / n).powi(2)).max(0.0);
    let mean_g2 = (g2 / n).max(1.0);
    (lap_var as f32, (lap_var / mean_g2) as f32)
}

/// The variance of a Laplacian over `ax..bx` × `ay..by` (every other pixel; in from the frame's edge).
fn laplacian(v: &[u8], w: usize, ax: usize, bx: usize, ay: usize, by: usize) -> f32 {
    let (mut s, mut s2, mut n) = (0f64, 0f64, 0f64);
    for y in (ay..by).step_by(2) {
        for x in (ax..bx).step_by(2) {
            let l = 4 * v[y * w + x] as i32 - v[y * w + x - 1] as i32 - v[y * w + x + 1] as i32 - v[(y - 1) * w + x] as i32 - v[(y + 1) * w + x] as i32;
            s += l as f64;
            s2 += (l * l) as f64;
            n += 1.0;
        }
    }
    if n == 0.0 { 0.0 } else { (s2 / n - (s / n).powi(2)) as f32 }
}
