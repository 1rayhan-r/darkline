//! Sparse pyramidal Lucas-Kanade (KLT) quad tracker and One-Euro corner smoother for live
//! camera scanning: bridges brief detection misses, rejects single-frame Hough glitches, and
//! removes high-frequency outline wobble while following real hand motion with no lag.
//!
//! Pure Rust, zero external dependencies, working on the detector's 320-wide luma plane.

/// One-Euro low-pass filter (Casiez et al., CHI 2012) for an 8-float quad.
#[derive(Clone, Debug, Default)]
pub(crate) struct OneEuro {
    x: Option<[f32; 8]>,
    dx: [f32; 8],
}

impl OneEuro {
    pub fn reset(&mut self) {
        self.x = None;
        self.dx = [0.0; 8];
    }

    pub fn snap(&mut self, raw: [f32; 8]) -> [f32; 8] {
        self.x = Some(raw);
        self.dx = [0.0; 8];
        raw
    }

    /// Filter `raw` (normalised upright quad) `dt` seconds after the last sample. Fast jumps
    /// (> 8% corner move) bypass smoothing so re-acquisition snaps immediately.
    pub fn filter(&mut self, raw: [f32; 8], dt: f32) -> [f32; 8] {
        let Some(prev) = self.x else {
            self.x = Some(raw);
            self.dx = [0.0; 8];
            return raw;
        };
        let max_move = (0..4)
            .map(|i| ((raw[i * 2] - prev[i * 2]).powi(2) + (raw[i * 2 + 1] - prev[i * 2 + 1]).powi(2)).sqrt())
            .fold(0.0f32, f32::max);
        if max_move > 0.05 || dt <= 1e-4 {
            self.x = Some(raw);
            self.dx = [0.0; 8];
            return raw;
        }
        let alpha = |cutoff: f32| {
            let tau = 1.0 / (2.0 * std::f32::consts::PI * cutoff.max(1e-3));
            1.0 / (1.0 + tau / dt)
        };
        let a_d = alpha(2.0);
        let mut out = [0.0f32; 8];
        for i in 0..8 {
            let d = (raw[i] - prev[i]) / dt;
            self.dx[i] = a_d * d + (1.0 - a_d) * self.dx[i];
            let cutoff = 2.0 + 25.0 * self.dx[i].abs();
            let a = alpha(cutoff);
            out[i] = a * raw[i] + (1.0 - a) * prev[i];
        }
        self.x = Some(out);
        out
    }
}

/// 2-level pyramidal sparse KLT tracker predicting the page's quad across frames.
#[derive(Default)]
pub(crate) struct Tracker {
    prev: Vec<u8>,
    prev_half: Vec<u8>,
    cur_half: Vec<u8>,
    w: usize,
    h: usize,
    /// Last accepted working-frame quad (pixels, TL TR BR BL), used as the KLT anchor.
    quad: Option<[f32; 8]>,
}

/// Result of tracking the previous quad onto the current frame.
pub(crate) struct Tracked {
    /// Predicted quad in working-frame pixels.
    pub quad: [f32; 8],
    /// Number of RANSAC inlier points supporting the similarity motion.
    pub inliers: usize,
}

impl Tracker {
    pub fn reset(&mut self) {
        self.prev.clear();
        self.prev_half.clear();
        self.w = 0;
        self.h = 0;
        self.quad = None;
    }

    /// Update the anchor quad (working-frame pixels) after this frame's decision.
    pub fn set_quad(&mut self, quad: Option<[f32; 8]>) {
        self.quad = quad;
    }

    /// Store the current frame's working luma for the next frame's tracking step.
    pub fn commit(&mut self, cur: &[u8], w: usize, h: usize) {
        self.w = w;
        self.h = h;
        self.prev.clear();
        self.prev.extend_from_slice(cur);
        downsample2(cur, w, h, &mut self.prev_half);
    }

    /// Track the previous anchor quad onto `cur` (`w` × `h` working luma). Returns `None` when
    /// there is no anchor, the frame size changed, or fewer than 10 points agree on a rigid motion.
    pub fn predict(&mut self, cur: &[u8], w: usize, h: usize) -> Option<Tracked> {
        let q = self.quad?;
        if self.w != w || self.h != h || self.prev.len() != w * h || cur.len() != w * h || w < 32 || h < 32 {
            return None;
        }
        downsample2(cur, w, h, &mut self.cur_half);
        let (hw, hh) = (w / 2, h / 2);

        // Seed up to 36 high-texture points on a 6x6 grid inside the inner 70% of the quad.
        let mut pts = Vec::with_capacity(36);
        let mut dst = Vec::with_capacity(36);
        for gy in 0..6 {
            let v = 0.15 + 0.70 * (gy as f32 + 0.5) / 6.0;
            for gx in 0..6 {
                let u = 0.15 + 0.70 * (gx as f32 + 0.5) / 6.0;
                let (cx, cy) = bilerp_quad(&q, u, v);
                if let Some((px, py)) = best_corner(&self.prev, w, h, cx, cy, 4) {
                    // Forward track (2-level pyramid), then backward check for FB consistency.
                    if let Some((fx, fy)) = lk_pyr(&self.prev, &self.prev_half, cur, &self.cur_half, w, h, hw, hh, px, py)
                        && let Some((bx, by)) = lk_pyr(cur, &self.cur_half, &self.prev, &self.prev_half, w, h, hw, hh, fx, fy)
                        && (bx - px).hypot(by - py) <= 1.5
                    {
                        pts.push([px, py]);
                        dst.push([fx, fy]);
                    }
                }
            }
        }
        if pts.len() < 10 {
            return None;
        }
        let (sim, inliers) = fit_similarity_ransac(&pts, &dst)?;
        if inliers < 10 {
            return None;
        }
        let mut next_q = [0.0f32; 8];
        for i in 0..4 {
            let (x, y) = (q[i * 2], q[i * 2 + 1]);
            let (nx, ny) = apply_sim(sim, x, y);
            next_q[i * 2] = nx;
            next_q[i * 2 + 1] = ny;
        }
        Some(Tracked { quad: next_q, inliers })
    }
}

fn bilerp_quad(q: &[f32; 8], u: f32, v: f32) -> (f32, f32) {
    let (a, b, c, d) = ((1.0 - u) * (1.0 - v), u * (1.0 - v), u * v, (1.0 - u) * v);
    (a * q[0] + b * q[2] + c * q[4] + d * q[6], a * q[1] + b * q[3] + c * q[5] + d * q[7])
}

fn downsample2(src: &[u8], w: usize, h: usize, out: &mut Vec<u8>) {
    let (hw, hh) = (w / 2, h / 2);
    out.clear();
    out.reserve(hw * hh);
    for y in 0..hh {
        let r0 = &src[(2 * y) * w..];
        let r1 = &src[(2 * y + 1) * w..];
        for x in 0..hw {
            let s = r0[2 * x] as u32 + r0[2 * x + 1] as u32 + r1[2 * x] as u32 + r1[2 * x + 1] as u32;
            out.push((s / 4) as u8);
        }
    }
}

/// Pick the strongest texture pixel (minimum eigenvalue proxy: min(gx^2, gy^2) / gradient energy)
/// within `rad` of `(cx, cy)` so KLT tracks real ink/features instead of blank paper.
fn best_corner(img: &[u8], w: usize, h: usize, cx: f32, cy: f32, rad: i32) -> Option<(f32, f32)> {
    let (ix, iy) = (cx.round() as i32, cy.round() as i32);
    let mut best = (400.0f32, 0.0f32, 0.0f32);
    for dy in -rad..=rad {
        let y = iy + dy;
        if y < 6 || y >= h as i32 - 6 {
            continue;
        }
        for dx in -rad..=rad {
            let x = ix + dx;
            if x < 6 || x >= w as i32 - 6 {
                continue;
            }
            let k = y as usize * w + x as usize;
            let gx = img[k + 1] as f32 - img[k - 1] as f32;
            let gy = img[k + w] as f32 - img[k - w] as f32;
            let score = gx * gx + gy * gy;
            if score > best.0 {
                best = (score, x as f32, y as f32);
            }
        }
    }
    (best.0 > 400.0).then_some((best.1, best.2))
}

#[inline]
fn sample(img: &[u8], w: usize, h: usize, x: f32, y: f32) -> Option<f32> {
    if x < 0.0 || y < 0.0 || x >= (w - 1) as f32 || y >= (h - 1) as f32 {
        return None;
    }
    let (x0, y0) = (x as usize, y as usize);
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let k = y0 * w + x0;
    let t = img[k] as f32 * (1.0 - fx) + img[k + 1] as f32 * fx;
    let b = img[k + w] as f32 * (1.0 - fx) + img[k + w + 1] as f32 * fx;
    Some(t * (1.0 - fy) + b * fy)
}

/// One level of inverse-compositional Lucas-Kanade over a (2*R+1)^2 patch.
fn lk_level(a: &[u8], b: &[u8], size: (usize, usize), p: (f32, f32), guess: (f32, f32), iters: usize) -> Option<(f32, f32)> {
    const R: i32 = 3; // 7x7 patch
    let ((w, h), (px, py), (mut gx, mut gy)) = (size, p, guess);
    let ix = px.round() as i32;
    let iy = py.round() as i32;
    if ix < R + 1 || iy < R + 1 || ix >= w as i32 - R - 1 || iy >= h as i32 - R - 1 {
        return None;
    }
    // Precompute template values and spatial gradients in image A.
    let mut tmpl = [0.0f32; 49];
    let mut grad = [(0.0f32, 0.0f32); 49];
    let (mut sxx, mut sxy, mut syy) = (0.0f32, 0.0f32, 0.0f32);
    let mut idx = 0;
    for dy in -R..=R {
        for dx in -R..=R {
            let (x, y) = (px + dx as f32, py + dy as f32);
            let v = sample(a, w, h, x, y)?;
            let dxv = 0.5 * (sample(a, w, h, x + 1.0, y)? - sample(a, w, h, x - 1.0, y)?);
            let dyv = 0.5 * (sample(a, w, h, x, y + 1.0)? - sample(a, w, h, x, y - 1.0)?);
            tmpl[idx] = v;
            grad[idx] = (dxv, dyv);
            sxx += dxv * dxv;
            sxy += dxv * dyv;
            syy += dyv * dyv;
            idx += 1;
        }
    }
    let det = sxx * syy - sxy * sxy;
    if det < 1e3 {
        return None;
    }
    let inv = 1.0 / det;
    for _ in 0..iters {
        let (mut bx, mut by) = (0.0f32, 0.0f32);
        let mut idx = 0;
        for dy in -R..=R {
            for dx in -R..=R {
                let vb = sample(b, w, h, gx + dx as f32, gy + dy as f32)?;
                let diff = tmpl[idx] - vb;
                bx += grad[idx].0 * diff;
                by += grad[idx].1 * diff;
                idx += 1;
            }
        }
        let ux = (syy * bx - sxy * by) * inv;
        let uy = (-sxy * bx + sxx * by) * inv;
        gx += ux;
        gy += uy;
        if ux * ux + uy * uy < 1e-3 {
            break;
        }
        if (gx - px).abs() > 40.0 || (gy - py).abs() > 40.0 {
            return None;
        }
    }
    Some((gx, gy))
}

/// 2-level pyramidal LK (half resolution -> full resolution).
#[allow(clippy::too_many_arguments)]
fn lk_pyr(a: &[u8], ah: &[u8], b: &[u8], bh: &[u8], w: usize, h: usize, hw: usize, hh: usize, px: f32, py: f32) -> Option<(f32, f32)> {
    let (hx, hy) = lk_level(ah, bh, (hw, hh), (px * 0.5, py * 0.5), (px * 0.5, py * 0.5), 4).unwrap_or((px * 0.5, py * 0.5));
    lk_level(a, b, (w, h), (px, py), (hx * 2.0, hy * 2.0), 5)
}

#[inline]
fn apply_sim(s: [f32; 4], x: f32, y: f32) -> (f32, f32) {
    (s[0] * x - s[1] * y + s[2], s[1] * x + s[0] * y + s[3])
}

/// Deterministic RANSAC over point pairs for 4-DOF similarity [a, b, tx, ty], refined by least
/// squares on the winning inlier set.
fn fit_similarity_ransac(src: &[[f32; 2]], dst: &[[f32; 2]]) -> Option<([f32; 4], usize)> {
    let n = src.len();
    let mut best_inliers = 0usize;
    let mut best_sim = [1.0f32, 0.0, 0.0, 0.0];
    // Deterministic stride through pairs (at most ~60 hypotheses).
    let step = (n / 8).max(1);
    for i in (0..n).step_by(step) {
        for j in (i + 1..n).step_by(step) {
            let (dx, dy) = (src[j][0] - src[i][0], src[j][1] - src[i][1]);
            let d2 = dx * dx + dy * dy;
            if d2 < 25.0 {
                continue;
            }
            let (ux, uy) = (dst[j][0] - dst[i][0], dst[j][1] - dst[i][1]);
            let a = (dx * ux + dy * uy) / d2;
            let b = (dx * uy - dy * ux) / d2;
            let scale2 = a * a + b * b;
            // Reject implausible single-frame scale/rotation jumps (>18% scale or >18 deg).
            if !(0.72..=1.38).contains(&scale2) || b.abs() > 0.32 * scale2.sqrt() {
                continue;
            }
            let tx = dst[i][0] - (a * src[i][0] - b * src[i][1]);
            let ty = dst[i][1] - (b * src[i][0] + a * src[i][1]);
            let sim = [a, b, tx, ty];
            let count = (0..n)
                .filter(|&k| {
                    let (px, py) = apply_sim(sim, src[k][0], src[k][1]);
                    (px - dst[k][0]).powi(2) + (py - dst[k][1]).powi(2) <= 2.25
                })
                .count();
            if count > best_inliers {
                best_inliers = count;
                best_sim = sim;
            }
        }
    }
    if best_inliers < 10 {
        return None;
    }
    // Least-squares refinement over all inliers.
    let (mut mx, mut my, mut ux, mut uy, mut cnt) = (0.0f64, 0.0, 0.0, 0.0, 0.0);
    let mut mask = vec![false; n];
    for k in 0..n {
        let (px, py) = apply_sim(best_sim, src[k][0], src[k][1]);
        if (px - dst[k][0]).powi(2) + (py - dst[k][1]).powi(2) <= 2.25 {
            mask[k] = true;
            mx += src[k][0] as f64;
            my += src[k][1] as f64;
            ux += dst[k][0] as f64;
            uy += dst[k][1] as f64;
            cnt += 1.0;
        }
    }
    if cnt < 10.0 {
        return None;
    }
    (mx, my, ux, uy) = (mx / cnt, my / cnt, ux / cnt, uy / cnt);
    let (mut num_a, mut num_b, mut den) = (0.0f64, 0.0, 0.0);
    for k in 0..n {
        if !mask[k] {
            continue;
        }
        let (sx, sy) = (src[k][0] as f64 - mx, src[k][1] as f64 - my);
        let (dx, dy) = (dst[k][0] as f64 - ux, dst[k][1] as f64 - uy);
        num_a += sx * dx + sy * dy;
        num_b += sx * dy - sy * dx;
        den += sx * sx + sy * sy;
    }
    if den < 1e-3 {
        return None;
    }
    let (a, b) = ((num_a / den) as f32, (num_b / den) as f32);
    let tx = (ux - (a as f64 * mx - b as f64 * my)) as f32;
    let ty = (uy - (b as f64 * mx + a as f64 * my)) as f32;
    Some(([a, b, tx, ty], cnt as usize))
}
