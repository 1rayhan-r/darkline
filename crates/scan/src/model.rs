//! A page model's frames and answers, the same on every platform: the app runs the model (LiteRT
//! on Android, Core ML on Apple: a runtime of the platform's own, kept out of this crate), the
//! core makes its input and reads its outputs.
//!
//! The input: the frame turned upright, letterboxed into a square of [`Letterbox::side`] (scaled to
//! fit, centred on grey 114), RGB 0 to 1, channels last. The outputs: six raw heads at a quarter of
//! the side (`grid`): two pages' boundary heatmaps (8 points each: the corners and the sides'
//! midpoints) and their sub-pixel offsets, four mask logits (page A, page B, spine, finger) and six
//! status logits (has a page, is a spread, page A exists and is in the frame, page B the same).
//!
//! Decoding is exact FP32 here rather than in the model, so every runtime and precision gets the
//! same corners (and the model needs no argmax or gather, which FP16 and the Neural Engine handle
//! badly): each point a soft-argmax over the 9 x 9 window round its heatmap's peak, plus its
//! offset; each page checked against its mask (IoU) and its status, then of the pages left the one
//! nearest the middle (aspect-correct), the cleaner of two within 0.02 of each other. 0.2 ms on a
//! Pixel 8a.

/// Where the frame went in the model's square input: its size there (`nw` x `nh`, from `ox`, `oy`),
/// all in the input's pixels, and the frame's own size (upright).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Letterbox {
    pub side: usize,
    pub ox: usize,
    pub oy: usize,
    pub nw: usize,
    pub nh: usize,
    pub w: usize,
    pub h: usize,
}

/// The model's input from an upright RGB8 frame (`w` x `h`, rows `stride` bytes apart) into `out`
/// (`side` x `side` x 3 floats): scaled by pixel area when smaller (bilinear when larger), as the
/// model was trained. None when the frame is shorter than its size says or `out` too small.
pub fn input(rgb: &[u8], w: usize, h: usize, stride: usize, side: usize, out: &mut [f32]) -> Option<Letterbox> {
    if w == 0 || h == 0 || side == 0 || stride < 3 * w || rgb.len() < stride * (h - 1) + 3 * w || out.len() < side * side * 3 {
        return None;
    }
    let sc = (side as f32 / w as f32).min(side as f32 / h as f32);
    let nw = ((w as f32 * sc).round() as usize).clamp(1, side);
    let nh = ((h as f32 * sc).round() as usize).clamp(1, side);
    let (ox, oy) = ((side - nw) / 2, (side - nh) / 2);
    out[..side * side * 3].fill(114.0 / 255.0);
    let xs = taps(w, nw, sc < 1.0);
    let ys = taps(h, nh, sc < 1.0);
    // Rows first (each source row once), then columns.
    let mut rows = vec![0f32; nw * 3];
    let mut acc = vec![0f32; nw * 3];
    let row = |y: usize, into: &mut [f32]| {
        let src = &rgb[y * stride..y * stride + 3 * w];
        for (x, t) in xs.iter().enumerate() {
            let mut p = [0f32; 3];
            for &(i, k) in t {
                for c in 0..3 {
                    p[c] += src[i * 3 + c] as f32 * k;
                }
            }
            into[x * 3..x * 3 + 3].copy_from_slice(&p);
        }
    };
    for (y, t) in ys.iter().enumerate() {
        acc.fill(0.0);
        for &(i, k) in t {
            row(i, &mut rows);
            for (a, r) in acc.iter_mut().zip(&rows) {
                *a += r * k;
            }
        }
        let dst = &mut out[((oy + y) * side + ox) * 3..((oy + y) * side + ox + nw) * 3];
        for (d, a) in dst.iter_mut().zip(&acc) {
            *d = a / 255.0;
        }
    }
    Some(Letterbox { side, ox, oy, nw, nh, w, h })
}

/// Each output pixel's source pixels and weights along one axis, `n` to `m`: by area covered
/// (shrinking) or bilinear at pixel centres (growing).
fn taps(n: usize, m: usize, area: bool) -> Vec<Vec<(usize, f32)>> {
    let s = n as f32 / m as f32;
    (0..m)
        .map(|o| {
            if area {
                let (a, b) = (o as f32 * s, (o as f32 + 1.0) * s);
                let mut t = Vec::new();
                for i in (a.floor() as usize)..(b.ceil() as usize).min(n) {
                    let k = (b.min(i as f32 + 1.0) - a.max(i as f32)).max(0.0);
                    if k > 0.0 {
                        t.push((i, k / (b - a)));
                    }
                }
                t
            } else {
                let x = ((o as f32 + 0.5) * s - 0.5).clamp(0.0, (n - 1) as f32);
                let i = x.floor() as usize;
                let f = x - i as f32;
                if i + 1 < n { vec![(i, 1.0 - f), (i + 1, f)] } else { vec![(i, 1.0)] }
            }
        })
        .collect()
}

/// How the heads' values are laid out: channels last (LiteRT, as converted from ONNX) or first
/// (Core ML, ONNX).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    ChannelsLast,
    ChannelsFirst,
}

/// The model's six outputs for one input, each `grid` x `grid` (status: 6 values).
pub struct Heads<'a> {
    pub hm_a: &'a [f32],
    pub hm_b: &'a [f32],
    pub off_a: &'a [f32],
    pub off_b: &'a [f32],
    pub masks: &'a [f32],
    pub status: &'a [f32],
    pub grid: usize,
    pub layout: Layout,
}

/// One kind of page's thresholds: has a page (probability), in the frame (probability), mask IoU,
/// and how far in from the frame's edges every corner must be (of its size).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gate {
    pub has: f32,
    pub inside: f32,
    pub iou: f32,
    pub margin: f32,
}

/// The thresholds for a book's page and for anything else.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gates {
    pub book: Gate,
    pub doc: Gate,
}

impl Default for Gates {
    /// The 352 px student's operating point (student-a25-preview-1's spec, calibrated on real
    /// negatives and floored): has 0.70, in 0.82, IoU 0.72, margin 0.010, book and document alike.
    fn default() -> Gates {
        let g = Gate { has: 0.70, inside: 0.82, iou: 0.72, margin: 0.010 };
        Gates { book: g, doc: g }
    }
}

/// What the model saw: a page (TL, TR, BR, BL, x then y, normalised to the upright frame), a page
/// it won't give because it runs past the frame's edge (or isn't sure it's in), or no page.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Answer {
    Page([f32; 8]),
    Out,
    #[default]
    None,
}

/// The page the model's `heads` show for an input made as `lb` says, by `gates`.
pub fn decode(heads: &Heads, lb: &Letterbox, gates: &Gates) -> Answer {
    let g = heads.grid;
    let n = g * g;
    if g < 2 || heads.hm_a.len() < 8 * n || heads.hm_b.len() < 8 * n || heads.off_a.len() < 16 * n || heads.off_b.len() < 16 * n || heads.masks.len() < 4 * n || heads.status.len() < 6 {
        return Answer::None;
    }
    let at = |c: usize, ch: usize, y: usize, x: usize| match heads.layout {
        Layout::ChannelsLast => (y * g + x) * ch + c,
        Layout::ChannelsFirst => c * n + y * g + x,
    };
    let st: [f32; 6] = std::array::from_fn(|i| sigmoid(heads.status[i]));
    let [has, spread, exists_b, in_a, in_b] = [st[0], st[1], st[4], st[3], st[5]];
    let page = |hm: &[f32], off: &[f32], mask: usize| {
        let lb8 = soft_argmax(hm, off, g, &at);
        let oct = canonical(lb8);
        let (iou, area) = mask_iou(&lb8, heads.masks, mask, g, lb, &at);
        // The 4 corners drawn against the mask too: see page_like.
        let (quad, _) = mask_iou(&[oct[0], oct[2], oct[4], oct[6]], heads.masks, mask, g, lb, &at);
        // Into the frame: out of the letterbox's input pixels.
        let q: [f32; 8] = std::array::from_fn(|i| {
            let p = oct[(i / 2) * 2];
            if i % 2 == 0 { (p[0] * lb.side as f32 - lb.ox as f32) / lb.nw.max(1) as f32 } else { (p[1] * lb.side as f32 - lb.oy as f32) / lb.nh.max(1) as f32 }
        });
        (q, iou.min(quad), area)
    };
    let (qa, iou_a, area_a) = page(heads.hm_a, heads.off_a, 0);
    let (qb, iou_b, area_b) = page(heads.hm_b, heads.off_b, 1);
    let book = spread >= 0.35 || (area_a + area_b >= 0.38 && area_b >= 0.04 && exists_b >= 0.35);
    let gate = if book { gates.book } else { gates.doc };
    if has < gate.has {
        return Answer::None;
    }
    let inside = |q: &[f32; 8]| q.iter().all(|&v| v >= gate.margin && v <= 1.0 - gate.margin);
    let mut out = false;
    let mut cands: Vec<([f32; 8], f32, f32)> = Vec::new();
    for (q, iou, area, p_in, b) in [(qa, iou_a, area_a, in_a, false), (qb, iou_b, area_b, in_b, true)] {
        if area < 0.030 || iou < gate.iou || (b && spread < 0.20) || !page_like(&q, lb.w as f32, lb.h as f32) {
            continue;
        }
        if p_in < gate.inside || !inside(&q) {
            out = true;
            continue;
        }
        cands.push((q, centre_dist(&q, lb.w as f32, lb.h as f32), iou * p_in));
    }
    let chosen = match cands.as_slice() {
        [] => return if out { Answer::Out } else { Answer::None },
        [a] => a.0,
        [a, b, ..] if (a.1 - b.1).abs() <= 0.02 => if a.2 >= b.2 { a.0 } else { b.0 },
        [a, b, ..] => if a.1 <= b.1 { a.0 } else { b.0 },
    };
    Answer::Page(chosen)
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x.clamp(-30.0, 30.0)).exp())
}

/// The 8 points of one page, normalised to the input: each heatmap's peak, then a softmax over the
/// 9 x 9 window round it of the cells' centres plus their offsets (tanh-bounded, 1.5 cells at most).
fn soft_argmax(hm: &[f32], off: &[f32], g: usize, at: &impl Fn(usize, usize, usize, usize) -> usize) -> [[f32; 2]; 8] {
    const R: usize = 4;
    let inv = 1.0 / g as f32;
    let scale = 1.5 * inv;
    std::array::from_fn(|k| {
        let (mut best, mut by, mut bx) = (f32::NEG_INFINITY, 0, 0);
        for y in 0..g {
            for x in 0..g {
                let v = hm[at(k, 8, y, x)];
                if v > best {
                    (best, by, bx) = (v, y, x);
                }
            }
        }
        let (mut sw, mut sx, mut sy) = (0f32, 0f32, 0f32);
        for y in by.saturating_sub(R)..(by + R + 1).min(g) {
            for x in bx.saturating_sub(R)..(bx + R + 1).min(g) {
                let wt = (hm[at(k, 8, y, x)] - best).exp();
                sw += wt;
                sx += wt * ((x as f32 + 0.5) * inv + off[at(2 * k, 16, y, x)] * scale);
                sy += wt * ((y as f32 + 0.5) * inv + off[at(2 * k + 1, 16, y, x)] * scale);
            }
        }
        let s = 1.0 / sw.max(1e-8);
        [(sx * s).clamp(0.0, 1.0), (sy * s).clamp(0.0, 1.0)]
    })
}

/// The points clockwise (corner, midpoint, corner...), the top-left corner first.
fn canonical(p: [[f32; 2]; 8]) -> [[f32; 2]; 8] {
    let c = [p[0], p[2], p[4], p[6]];
    let area: f32 = (0..4).map(|i| c[i][0] * c[(i + 1) % 4][1] - c[(i + 1) % 4][0] * c[i][1]).sum::<f32>() * 0.5;
    let p = if area < 0.0 { [p[0], p[7], p[6], p[5], p[4], p[3], p[2], p[1]] } else { p };
    let tl = (0..4).min_by(|&a, &b| (p[a * 2][0] + p[a * 2][1]).total_cmp(&(p[b * 2][0] + p[b * 2][1]))).unwrap_or(0);
    std::array::from_fn(|i| p[(i + 2 * tl) % 8])
}

/// A page's outline (its points, the input's) against its mask (above 0.45): their IoU on the
/// grid, and the outline's area, of the frame's part of the input.
fn mask_iou(p: &[[f32; 2]], masks: &[f32], ch: usize, g: usize, lb: &Letterbox, at: &impl Fn(usize, usize, usize, usize) -> usize) -> (f32, f32) {
    let poly: Vec<[i32; 2]> = p.iter().map(|q| [(q[0] * g as f32).round() as i32, (q[1] * g as f32).round() as i32]).collect();
    let fill = filled(&poly, g);
    // sigmoid(v) >= 0.45
    let on = (0.45f32 / 0.55).ln();
    let (mut inter, mut union, mut area) = (0u32, 0u32, 0u32);
    for y in 0..g {
        for x in 0..g {
            let (m, b) = (fill[y * g + x], masks[at(ch, 4, y, x)] >= on);
            inter += (m && b) as u32;
            union += (m || b) as u32;
            area += m as u32;
        }
    }
    let frame = (lb.nw * lb.nh) as f32 * (g as f32 / lb.side as f32).powi(2);
    (inter as f32 / union.max(1) as f32, area as f32 / frame.max(1.0))
}

/// A polygon filled on a `g` x `g` grid, its edges included (as a rasteriser fills with integer
/// vertices): the rows' crossings, then the edges drawn.
fn filled(poly: &[[i32; 2]], g: usize) -> Vec<bool> {
    let mut m = vec![false; g * g];
    let gi = g as i32;
    let mut set = |x: i32, y: i32| {
        if (0..gi).contains(&x) && (0..gi).contains(&y) {
            m[(y * gi + x) as usize] = true;
        }
    };
    let n = poly.len();
    for y in 0..gi {
        let mut xs: Vec<f32> = Vec::new();
        for i in 0..n {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            if (a[1] <= y && b[1] > y) || (b[1] <= y && a[1] > y) {
                xs.push(a[0] as f32 + (y - a[1]) as f32 * (b[0] - a[0]) as f32 / (b[1] - a[1]) as f32);
            }
        }
        xs.sort_by(f32::total_cmp);
        for [a, b] in xs.as_chunks::<2>().0 {
            for x in a.ceil() as i32..=b.floor() as i32 {
                set(x, y);
            }
        }
    }
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let steps = (b[0] - a[0]).abs().max((b[1] - a[1]).abs()).max(1);
        for s in 0..=steps {
            let x = a[0] + ((b[0] - a[0]) as f32 * s as f32 / steps as f32).round() as i32;
            let y = a[1] + ((b[1] - a[1]) as f32 * s as f32 / steps as f32).round() as i32;
            set(x, y);
        }
    }
    m
}

/// Whether a page's four corners (normalised to a `w` x `h` frame) are a page's shape: convex, every
/// side at least a tenth of the longest (no corner folded onto another), every angle 20 to 160 degrees.
/// Not the research's decode, and neither is the IoU of the 4 corners with the mask (the lower of it
/// and the 8-point outline's meets the gate): a corner the model can't see (a hand over it, a page
/// turning) can peak on the other page's corner, and the 8-point outline, its sides' midpoints still
/// on the page, passes the mask's IoU while the quad drawn is a triangle. In the owner's test footage
/// these two caught the 2 worst of 261 pages chosen (a triangle; a corner on the other page) and no
/// right one; corners on the other page that still overlap the mask (3 more) are the model's to fix.
fn page_like(q: &[f32; 8], w: f32, h: f32) -> bool {
    let p: [[f32; 2]; 4] = std::array::from_fn(|i| [q[i * 2] * w, q[i * 2 + 1] * h]);
    let side = |i: usize| ((p[(i + 1) % 4][0] - p[i][0]).powi(2) + (p[(i + 1) % 4][1] - p[i][1]).powi(2)).sqrt();
    let sides: [f32; 4] = std::array::from_fn(side);
    let longest = sides.iter().fold(0.0f32, |a, &b| a.max(b));
    if longest <= 0.0 || sides.iter().any(|&s| s < 0.1 * longest) {
        return false;
    }
    let turn = |i: usize| {
        let (a, b, c) = (p[(i + 3) % 4], p[i], p[(i + 1) % 4]);
        let (u, v) = ([a[0] - b[0], a[1] - b[1]], [c[0] - b[0], c[1] - b[1]]);
        (u[0] * v[1] - u[1] * v[0], (u[0] * v[0] + u[1] * v[1]) / (sides[(i + 3) % 4] * sides[i]))
    };
    let t: [(f32, f32); 4] = std::array::from_fn(turn);
    // cos 20 degrees: no angle under 20 or over 160.
    let cos20 = 0.9397;
    (t.iter().all(|x| x.0 > 0.0) || t.iter().all(|x| x.0 < 0.0)) && t.iter().all(|x| x.1.abs() <= cos20)
}

/// How far a page's centre is from the frame's, in a frame of its own proportions (of its diagonal).
fn centre_dist(q: &[f32; 8], w: f32, h: f32) -> f32 {
    let (cx, cy) = ((q[0] + q[2] + q[4] + q[6]) / 4.0, (q[1] + q[3] + q[5] + q[7]) / 4.0);
    let diag = (w * w + h * h).sqrt().max(1.0);
    let (dx, dy) = ((cx - 0.5) * w / diag, (cy - 0.5) * h / diag);
    (dx * dx + dy * dy).sqrt()
}
