//! Whether two looks at a page are the same page: its inside (the detector's quad, upright, its
//! inner 90%) sampled to a fixed 240 x 320, corners found there (FAST, the 9 of 16 test) and each
//! described by 256 brightness comparisons around it (BRIEF), then matched: the nearest in the
//! other look within 24 px of the same place (the quads put both in one frame, so no rotation or
//! homography is needed), clearly nearer than the next, and moved as most matches moved. A page
//! turned to another of text matches a few glyphs by chance; the same page held again, dozens.

/// The sampled page's size.
const W: usize = 240;
const H: usize = 320;
/// Corners kept (the strongest, at most a sixteenth of them in each of 16 cells, so they spread).
const KEEP: usize = 256;
/// FAST's step from the centre, and BRIEF's reach (its patch is twice that across).
const STEP: i32 = 20;
const REACH: i32 = 15;
/// How far a match may be from the same place, how near (bits of 256) it must be, and how far
/// from the matches' median shift (a page held again is a little off, curled a little more).
const NEAR: f32 = 24.0;
const BITS: u32 = 64;
const SHIFT: f32 = 5.0;
/// Matches that make it the same page (another page of text: under 10 in 78,817 pairs, the
/// same page held again: around 60); fewer corners than that and it can't say (a blank page).
pub const SAME: usize = 25;

/// A page's corners: where (in the 240 x 320 page) and their descriptions.
#[derive(Clone, Debug, Default)]
pub struct Signature {
    points: Vec<([f32; 2], [u64; 4])>,
}

impl Signature {
    /// The page within `quad` (TL, TR, BR, BL, normalised to the frame turned upright by
    /// `rotation`) in a luma plane `w` x `h`, rows `stride` apart.
    pub fn of(luma: &[u8], w: usize, h: usize, stride: usize, rotation: u32, quad: &[f32; 8]) -> Signature {
        // Upright to the frame as it is (the inverse of the detector's turn).
        let frame = |u: f32, v: f32| -> (f32, f32) {
            let (x, y) = match rotation % 360 {
                90 => (v, 1.0 - u),
                180 => (1.0 - u, 1.0 - v),
                270 => (1.0 - v, u),
                _ => (u, v),
            };
            (x * (w - 1) as f32, y * (h - 1) as f32)
        };
        let q: [[f32; 2]; 4] = std::array::from_fn(|i| [quad[i * 2], quad[i * 2 + 1]]);
        let (mx, my) = ((q[0][0] + q[1][0] + q[2][0] + q[3][0]) / 4.0, (q[0][1] + q[1][1] + q[2][1] + q[3][1]) / 4.0);
        let q = q.map(|p| [mx + (p[0] - mx) * 0.9, my + (p[1] - my) * 0.9]);
        let at = |x: f32, y: f32| -> f32 {
            let (x, y) = (x.clamp(0.0, (w - 1) as f32), y.clamp(0.0, (h - 1) as f32));
            let (x0, y0) = (x as usize, y as usize);
            let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
            let (fx, fy) = (x - x0 as f32, y - y0 as f32);
            let p = |x: usize, y: usize| luma[y * stride + x] as f32;
            (p(x0, y0) * (1.0 - fx) + p(x1, y0) * fx) * (1.0 - fy) + (p(x0, y1) * (1.0 - fx) + p(x1, y1) * fx) * fy
        };
        // Sampled across the quad (bilinearly between its corners: a page a little in perspective
        // is the same each time it's held so).
        let mut page = vec![0u8; W * H];
        for j in 0..H {
            let v = (j as f32 + 0.5) / H as f32;
            for i in 0..W {
                let u = (i as f32 + 0.5) / W as f32;
                let (a, b, c, d) = ((1.0 - u) * (1.0 - v), u * (1.0 - v), u * v, (1.0 - u) * v);
                let (x, y) = frame(a * q[0][0] + b * q[1][0] + c * q[2][0] + d * q[3][0], a * q[0][1] + b * q[1][1] + c * q[2][1] + d * q[3][1]);
                page[j * W + i] = at(x, y).round() as u8;
            }
        }
        let corners = fast(&page);
        // BRIEF reads a 3 x 3 mean (one pixel's noise flips a comparison).
        let mut smooth = vec![0u8; W * H];
        for y in 1..H - 1 {
            for x in 1..W - 1 {
                let s: u32 = (0..9).map(|k| page[(y + k / 3 - 1) * W + x + k % 3 - 1] as u32).sum();
                smooth[y * W + x] = (s / 9) as u8;
            }
        }
        let pairs = pattern();
        let points = corners
            .into_iter()
            .map(|(x, y)| {
                let mut d = [0u64; 4];
                for (k, &(a, b)) in pairs.iter().enumerate() {
                    let p = |(dx, dy): (i8, i8)| smooth[(y as i32 + dy as i32) as usize * W + (x as i32 + dx as i32) as usize];
                    if p(a) < p(b) {
                        d[k / 64] |= 1 << (k % 64);
                    }
                }
                ([x as f32, y as f32], d)
            })
            .collect();
        Signature { points }
    }

    /// How many corners it has.
    pub fn len(&self) -> usize {
        self.points.len()
    }

    /// Whether it has none.
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// How many of this page's corners match the other's.
    pub fn matches(&self, other: &Signature) -> usize {
        let found: Vec<[f32; 2]> = self
            .points
            .iter()
            .filter_map(|(p, d)| {
                let (mut best, mut next, mut moved) = (u32::MAX, u32::MAX, [0.0, 0.0]);
                for (o, e) in &other.points {
                    if (o[0] - p[0]).abs() > NEAR || (o[1] - p[1]).abs() > NEAR {
                        continue;
                    }
                    let n = (0..4).map(|i| (d[i] ^ e[i]).count_ones()).sum::<u32>();
                    if n < best {
                        (best, next, moved) = (n, best, [o[0] - p[0], o[1] - p[1]]);
                    } else if n < next {
                        next = n;
                    }
                }
                (best <= BITS && (next == u32::MAX || best * 5 < next * 4)).then_some(moved)
            })
            .collect();
        if found.is_empty() {
            return 0;
        }
        // Those that moved as most did (the median shift, give or take SHIFT): the same page held
        // again moves as one; glyphs that match by chance on another page move every way.
        let median = |k: usize| {
            let mut v: Vec<f32> = found.iter().map(|f| f[k]).collect();
            v.sort_by(f32::total_cmp);
            v[v.len() / 2]
        };
        let (mx, my) = (median(0), median(1));
        found.iter().filter(|f| (f[0] - mx).abs() <= SHIFT && (f[1] - my).abs() <= SHIFT).count()
    }

    /// Clearly the same page; when it can't say (too few corners on either), not.
    pub fn same(&self, other: &Signature) -> bool {
        self.len() >= SAME && other.len() >= SAME && self.matches(other) >= SAME
    }
}

/// FAST corners of the page (9 contiguous of the 16 on a circle of radius 3 all brighter or all
/// darker than the centre by `STEP`), the locally strongest, as many as `KEEP` spread over 4 x 4
/// cells; at least `REACH` + 1 in from the edges (BRIEF's patch).
fn fast(page: &[u8]) -> Vec<(usize, usize)> {
    const CIRCLE: [(i32, i32); 16] = [(0, -3), (1, -3), (2, -2), (3, -1), (3, 0), (3, 1), (2, 2), (1, 3), (0, 3), (-1, 3), (-2, 2), (-3, 1), (-3, 0), (-3, -1), (-2, -2), (-1, -3)];
    let m = (REACH + 1) as usize;
    let mut score = vec![0u16; W * H];
    for y in m..H - m {
        for x in m..W - m {
            let c = page[y * W + x] as i32;
            // Nine in a row round the circle take in at least two of its four compass points and four
            // of its eight even ones: with fewer of those past STEP either way, no corner (most of a
            // page, paper or a stroke), and its ring isn't looked round.
            let compass = [page[(y - 3) * W + x], page[y * W + x + 3], page[(y + 3) * W + x], page[y * W + x - 3]].map(|p| p as i32 - c);
            let past = |sign: i32| compass.iter().filter(|&&d| d * sign > STEP).count() >= 2;
            let signs = [past(1), past(-1)];
            if signs == [false, false] {
                continue;
            }
            let ring: [i32; 16] = std::array::from_fn(|k| page[(y as i32 + CIRCLE[k].1) as usize * W + (x as i32 + CIRCLE[k].0) as usize] as i32 - c);
            let even = |sign: i32| (0..8).filter(|&k| ring[2 * k] * sign > STEP).count() >= 4;
            let signs = [signs[0] && even(1), signs[1] && even(-1)];
            if signs == [false, false] {
                continue;
            }
            for (sign, _) in [1, -1].into_iter().zip(signs).filter(|s| s.1) {
                // The longest run round the circle (twice round, so one across the start counts).
                let (mut run, mut best, mut sum) = (0, 0, 0);
                for k in 0..32 {
                    let d = ring[k % 16] * sign;
                    if d > STEP {
                        run += 1;
                        best = best.max(run);
                        if k < 16 {
                            sum += d - STEP;
                        }
                    } else {
                        run = 0;
                    }
                }
                if best >= 9 {
                    score[y * W + x] = score[y * W + x].max(sum.min(u16::MAX as i32) as u16);
                }
            }
        }
    }
    let mut found: Vec<(u16, usize, usize)> = Vec::new();
    for y in m..H - m {
        for x in m..W - m {
            let s = score[y * W + x];
            let around = |k: usize| score[(y + k / 3 - 1) * W + x + k % 3 - 1];
            if s > 0 && (0..9).all(|k| k == 4 || around(k) < s || (around(k) == s && k > 4)) {
                found.push((s, x, y));
            }
        }
    }
    found.sort_unstable_by_key(|f| std::cmp::Reverse(f.0));
    let mut cells = [0usize; 16];
    let mut kept = Vec::with_capacity(KEEP);
    for (_, x, y) in found {
        let cell = (y * 4 / H) * 4 + x * 4 / W;
        if cells[cell] < KEEP / 16 {
            cells[cell] += 1;
            kept.push((x, y));
        }
        if kept.len() == KEEP {
            break;
        }
    }
    kept
}

/// BRIEF's 256 comparisons: pairs of points within `REACH` of the corner, the same every time (a
/// fixed sequence, roughly Gaussian round it).
fn pattern() -> [((i8, i8), (i8, i8)); 256] {
    let mut s: u32 = 0x9e37_79b9;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        // The mean of three uniforms: near Gaussian, within REACH.
        let u = |v: u32| (v % (2 * REACH as u32 + 1)) as i32 - REACH;
        ((u(s) + u(s >> 8) + u(s >> 16)) / 3) as i8
    };
    std::array::from_fn(|_| ((next(), next()), (next(), next())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_with_too_few_corners_is_never_the_same() {
        // Blank, or a few marks: it can't say, so a page held again is let through (a duplicate,
        // never a page missed).
        let mut luma = vec![220u8; 640 * 480];
        for y in 200..230 {
            for x in 250..390 {
                luma[y * 640 + x] = 40;
            }
        }
        let quad = [0.2, 0.2, 0.8, 0.2, 0.8, 0.8, 0.2, 0.8];
        let s = Signature::of(&luma, 640, 480, 640, 0, &quad);
        assert!(s.len() < SAME && !s.same(&s), "{} corners", s.len());
    }
}
