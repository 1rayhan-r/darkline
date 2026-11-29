//! Finding a page in a camera's frames, live (Android's scanner; Apple's has Vision): the luma
//! plane sampled down to about 320 pixels wide and smoothed, the page told from what's around it by
//! its light (Otsu's threshold: paper is lighter than a desk), the largest light region's outline
//! (its hull) fitted with the four corners that hold the most of it, scored by how fully it fills
//! them, how it stands out, and its size; then smoothed across frames, held a moment when lost, and
//! called steady once it has stayed put and sharp for a few frames (auto-capture). A few
//! milliseconds a 640 × 480 frame on a phone; no allocation past the first frame's.
//!
//! A light page on a light desk, or a page past the frame's edges, isn't found: the camera's
//! shutter works all the same, and the corners are set by hand.

/// The frame's working width.
const WORK: usize = 320;
/// Frames a page is held after it's lost (half a second at 30 fps).
const HOLD: u32 = 15;
/// Frames it must stay put to be steady (about a quarter of a second).
const STEADY: u32 = 8;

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
}

/// One camera's detector: its smoothing and holding across frames, and its buffers.
#[derive(Default)]
pub struct Detector {
    small: Vec<u8>,
    blur: Vec<u8>,
    label: Vec<u32>,
    stack: Vec<u32>,
    last: Option<[f32; 8]>,
    lost: u32,
    still: u32,
}

impl Detector {
    pub fn new() -> Detector {
        Detector::default()
    }

    /// Forget what it saw.
    pub fn reset(&mut self) {
        (self.last, self.lost, self.still) = (None, 0, 0);
    }

    /// Look at a frame: `luma`'s `w` × `h` bytes, rows `stride` apart, turned `rotation` degrees
    /// from upright. None when the plane is shorter than its size says.
    pub fn look(&mut self, luma: &[u8], w: usize, h: usize, stride: usize, rotation: u32) -> Option<Seen> {
        if w < 16 || h < 16 || stride < w || luma.len() < stride.checked_mul(h - 1)?.checked_add(w)? || w > 1 << 14 || h > 1 << 14 {
            return None;
        }
        // Sampled down (nearest, over a step's square: means of 2 x 2 for some smoothing) to WORK wide.
        let step = (w / WORK).max(1);
        let (sw, sh) = (w / step, h / step);
        self.small.clear();
        self.small.reserve(sw * sh);
        let half = (step / 2).max(1).min(step);
        for y in 0..sh {
            let (r0, r1) = (&luma[y * step * stride..], &luma[(y * step + half.min(h - 1 - y * step)) * stride..]);
            for x in 0..sw {
                let (a, b) = (x * step, x * step + half.min(w - 1 - x * step));
                self.small.push(((r0[a] as u32 + r0[b] as u32 + r1[a] as u32 + r1[b] as u32) / 4) as u8);
            }
        }
        box3(&self.small, &mut self.blur, sw, sh);
        let mean = self.blur.iter().map(|&v| v as u64).sum::<u64>() / self.blur.len() as u64;
        let dark = mean < 40;
        let raw = if dark { None } else { self.find(sw, sh) };
        // Sharpness where the page is: blur from a moving hand or a focus hunt.
        let sharp = raw.is_some_and(|q| sharpness(&self.small, sw, sh, &q) >= 40.0);
        let raw = raw.map(|q| upright(q, sw as f32, sh as f32, rotation));
        let quad = match (raw, self.last) {
            (Some(q), Some(l)) if moved(&q, &l) < 0.05 => {
                let m = moved(&q, &l);
                self.still = if m < 0.012 && sharp { self.still + 1 } else { 0 };
                Some(std::array::from_fn(|i| l[i] * 0.5 + q[i] * 0.5))
            }
            (Some(q), _) => {
                self.still = 0;
                Some(q)
            }
            (None, Some(l)) if self.lost < HOLD => {
                self.lost += 1;
                self.still = 0;
                return Some(Seen { quad: Some(l), steady: false, small: false, dark });
            }
            (None, _) => None,
        };
        self.lost = 0;
        self.last = quad;
        let small = quad.is_some_and(|q| area(&q) < 0.35);
        Some(Seen { quad, steady: quad.is_some() && self.still >= STEADY && !small, small, dark })
    }

    /// The page in the working frame (pixels, TL, TR, BR, BL), if there's one.
    fn find(&mut self, w: usize, h: usize) -> Option<[f32; 8]> {
        let t = otsu(&self.blur);
        // The largest light region (4-connected).
        self.label.clear();
        self.label.resize(w * h, 0);
        let (mut best, mut best_n, mut id) = (0u32, 0usize, 0u32);
        for start in 0..w * h {
            if self.blur[start] <= t || self.label[start] != 0 {
                continue;
            }
            id += 1;
            let mut n = 0;
            self.stack.clear();
            self.stack.push(start as u32);
            self.label[start] = id;
            while let Some(p) = self.stack.pop() {
                let p = p as usize;
                n += 1;
                let (x, y) = (p % w, p / w);
                for (ok, q) in [(x > 0, p.wrapping_sub(1)), (x + 1 < w, p + 1), (y > 0, p.wrapping_sub(w)), (y + 1 < h, p + w)] {
                    if ok && self.label[q] == 0 && self.blur[q] > t {
                        self.label[q] = id;
                        self.stack.push(q as u32);
                    }
                }
            }
            if n > best_n {
                (best, best_n) = (id, n);
            }
        }
        if best_n < w * h / 10 {
            return None;
        }
        // Its outline: each row's ends, then their hull.
        let mut pts = Vec::with_capacity(2 * h);
        for y in 0..h {
            let row = &self.label[y * w..][..w];
            if let (Some(a), Some(b)) = (row.iter().position(|&l| l == best), row.iter().rposition(|&l| l == best)) {
                pts.push([a as f32, y as f32]);
                pts.push([b as f32 + 1.0, y as f32]);
            }
        }
        let hull = hull(pts);
        if hull.len() < 4 {
            return None;
        }
        let q = corners(&hull)?;
        let qa = area_px(&q);
        // A page fills its corners (a hand or a shadow cut in doesn't: under 85%), is a fair part of
        // the frame, and stands out from what's around it.
        if (best_n as f32) < qa * 0.85 || qa < (w * h) as f32 * 0.08 {
            return None;
        }
        let inside = best_n as f32;
        let (mut out_sum, mut out_n, mut in_sum) = (0u64, 0u64, 0u64);
        for (i, &v) in self.blur.iter().enumerate() {
            if self.label[i] == best {
                in_sum += v as u64;
            } else {
                out_sum += v as u64;
                out_n += 1;
            }
        }
        // Something around it to stand out from (an even frame splits at nothing).
        if out_n < (w * h / 50) as u64 || (in_sum as f32 / inside) - (out_sum as f32 / out_n as f32) < 25.0 {
            return None;
        }
        Some([q[0][0], q[0][1], q[1][0], q[1][1], q[2][0], q[2][1], q[3][0], q[3][1]])
    }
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

/// Otsu's threshold of `v`.
fn otsu(v: &[u8]) -> u8 {
    let mut hist = [0u64; 256];
    for &p in v {
        hist[p as usize] += 1;
    }
    let total = v.len() as f64;
    let sum: f64 = hist.iter().enumerate().map(|(i, &n)| i as f64 * n as f64).sum();
    let (mut wb, mut sb, mut best, mut t) = (0f64, 0f64, 0f64, 0u8);
    for (i, &n) in hist.iter().enumerate() {
        wb += n as f64;
        if wb == 0.0 || wb == total {
            continue;
        }
        sb += i as f64 * n as f64;
        let (mb, mf) = (sb / wb, (sum - sb) / (total - wb));
        let between = wb * (total - wb) * (mb - mf) * (mb - mf);
        if between > best {
            (best, t) = (between, i as u8);
        }
    }
    t
}

fn cross(o: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

/// The convex hull (Andrew's monotone chain), clockwise on screen (y down).
fn hull(mut p: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let mut h: Vec<[f32; 2]> = Vec::with_capacity(p.len() * 2);
    for pass in 0..2 {
        let start = h.len();
        let iter: Box<dyn Iterator<Item = &[f32; 2]>> = if pass == 0 { Box::new(p.iter()) } else { Box::new(p.iter().rev()) };
        for &q in iter {
            while h.len() >= start + 2 && cross(h[h.len() - 2], h[h.len() - 1], q) <= 0.0 {
                h.pop();
            }
            h.push(q);
        }
        h.pop();
    }
    h
}

/// Four of the hull's points holding the most area, as TL, TR, BR, BL.
fn corners(hull: &[[f32; 2]]) -> Option<[[f32; 2]; 4]> {
    let n = hull.len();
    // Start from the extremes of x + y and x - y, then move each corner along the hull while the
    // area grows.
    let pick = |f: &dyn Fn(&[f32; 2]) -> f32| (0..n).max_by(|&a, &b| f(&hull[a]).total_cmp(&f(&hull[b])));
    let mut idx = [pick(&|p| -(p[0] + p[1]))?, pick(&|p| p[0] - p[1])?, pick(&|p| p[0] + p[1])?, pick(&|p| p[1] - p[0])?];
    let quad = |idx: &[usize; 4]| area_px(&idx.map(|i| hull[i]));
    for _ in 0..4 {
        let mut better = false;
        for k in 0..4 {
            let mut best = quad(&idx);
            for cand in 0..n {
                let mut t = idx;
                t[k] = cand;
                let a = quad(&t);
                if a > best + 0.5 {
                    (best, idx[k], better) = (a, cand, true);
                }
            }
        }
        if !better {
            break;
        }
    }
    let q = idx.map(|i| hull[i]);
    Some(order(q))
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

/// The most any corner moved, normalised.
fn moved(a: &[f32; 8], b: &[f32; 8]) -> f32 {
    (0..4).map(|i| ((a[i * 2] - b[i * 2]).powi(2) + (a[i * 2 + 1] - b[i * 2 + 1]).powi(2)).sqrt()).fold(0.0, f32::max)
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

/// The variance of a Laplacian over the quad's inner box: low when the frame is blurred.
fn sharpness(v: &[u8], w: usize, h: usize, q: &[f32; 8]) -> f32 {
    let xs = [q[0], q[2], q[4], q[6]];
    let ys = [q[1], q[3], q[5], q[7]];
    let (x0, x1) = (xs.iter().cloned().fold(f32::MAX, f32::min), xs.iter().cloned().fold(f32::MIN, f32::max));
    let (y0, y1) = (ys.iter().cloned().fold(f32::MAX, f32::min), ys.iter().cloned().fold(f32::MIN, f32::max));
    let (mx, my) = ((x1 - x0) * 0.15, (y1 - y0) * 0.15);
    let (ax, bx) = (((x0 + mx) as usize).max(1), ((x1 - mx) as usize).min(w - 1));
    let (ay, by) = (((y0 + my) as usize).max(1), ((y1 - my) as usize).min(h - 1));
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
