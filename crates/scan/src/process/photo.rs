//! A phone's photo of a page made into a scanned page: cut along the page's corners and
//! flattened (a perspective warp), turned upright, at a resolution taken from the page's size,
//! then processed as a scanner's page is ([`super::process`]).

use super::raster::Raster;
use crate::{Error, ErrorKind, Format, Image, Page, Pixels, Result, Side};

/// A photo of a page.
#[derive(Clone, Copy, Debug)]
pub struct Photo<'a> {
    /// The camera's JPEG.
    pub jpeg: &'a [u8],
    /// The page's corners, TL, TR, BR, BL, x then y, normalised (0..1) to the photo turned upright;
    /// none: the whole photo.
    pub corners: Option<[f32; 8]>,
    /// Degrees the photo is turned from upright (the camera's): 0, 90, 180, 270.
    pub exif: u16,
    /// Quarter turns the person added, clockwise.
    pub turn: u8,
}

/// The most a flattened page is: 300 dpi (a phone's 12 MP photo of A4 is about 340), and 6000
/// pixels on its long side whatever its paper.
const MAX_DPI: f32 = 300.0;
const MAX_SIDE: f32 = 6000.0;

/// A4's and US Letter's height over width; a page within 4% of one is taken to be it.
const PAPERS: [(f32, f32); 2] = [(297.0 / 210.0, 11.69), (11.0 / 8.5, 11.0)];

fn bad(what: &str) -> Error {
    Error::new(ErrorKind::Failed, format!("a page's photo can't be used ({what})"))
}

/// The page in `p`, flattened and upright: RGB (or grey) pixels at a resolution from its size.
pub fn flatten(p: &Photo) -> Result<Page> {
    let src = Raster::decode(&Image { format: Format::Jpeg, width: 0, height: 0, data: p.jpeg.to_vec() })?;
    if !p.exif.is_multiple_of(90) {
        return Err(bad("its turn isn't a quarter turn"));
    }
    // The photo upright, in the corners' terms; its pixels stay as stored (a turned copy of a
    // 12 MP photo is 36 MB), the warp reading them through the turn (as Raster::turn's).
    let (q, w0, h0) = (p.exif / 90 % 4, src.w as f32, src.h as f32);
    let (sw, sh) = if q % 2 == 1 { (h0, w0) } else { (w0, h0) };
    let stored = |[x, y]: [f32; 2]| match q {
        1 => [y, h0 - x],
        2 => [w0 - x, h0 - y],
        3 => [w0 - y, x],
        _ => [x, y],
    };
    let c = p.corners.unwrap_or([0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0]);
    let pts: Vec<[f32; 2]> = (0..4).map(|i| [c[i * 2] * sw, c[i * 2 + 1] * sh]).collect();
    // Corners a little past the photo's edge are a hand's slip; far past, or not a page's shape, no.
    if c.iter().any(|v| !v.is_finite() || !(-0.1..=1.1).contains(v)) {
        return Err(bad("its corners are outside the photo"));
    }
    if !convex(&pts) || area(&pts) < 0.01 * sw * sh {
        return Err(bad("its corners don't make a page"));
    }
    let len = |a: [f32; 2], b: [f32; 2]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
    let mut w = len(pts[0], pts[1]).max(len(pts[3], pts[2]));
    let mut h = len(pts[0], pts[3]).max(len(pts[1], pts[2]));
    // A known paper's proportions, when it's close to one; its long side's inches give the dpi.
    let (long, short) = (w.max(h), w.min(h));
    let paper = PAPERS.iter().find(|(r, _)| (long / short / r - 1.0).abs() < 0.04);
    if let Some((r, _)) = paper {
        if h >= w {
            h = w * r;
        } else {
            w = h * r;
        }
    }
    let inches = paper.map_or(11.69, |p| p.1);
    let mut dpi = w.max(h) / inches;
    let k = (MAX_DPI / dpi).min(MAX_SIDE / w.max(h)).min(1.0);
    (w, h, dpi) = ((w * k).round().max(1.0), (h * k).round().max(1.0), (dpi * k).max(72.0));
    let hm = homography([[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]], [0, 1, 2, 3].map(|i| stored(pts[i]))).ok_or_else(|| bad("its corners don't make a page"))?;
    let page = src.warp(w as u32, h as u32, &hm).turn(p.turn % 4);
    Ok(Page {
        page: 0,
        side: Side::Front,
        dpi: [dpi; 2],
        blank: None,
        image: Image { format: Format::Raw(if page.ch == 3 { Pixels::Rgb8 } else { Pixels::Grey8 }), width: page.w, height: page.h, data: page.data },
    })
}

/// Warp an upright RGB8 preview buffer (`sw` × `sh`) along normalised `corners` directly into an
/// output `Page` of exact size `out_w` × `out_h` (matching a primary flattened page for burst merge).
pub fn flatten_rgb_to(rgb: &[u8], sw: u32, sh: u32, corners: Option<[f32; 8]>, out_w: u32, out_h: u32, dpi: f32) -> Result<Page> {
    if sw == 0 || sh == 0 || out_w == 0 || out_h == 0 || rgb.len() < (sw as usize * sh as usize * 3) {
        return Err(bad("preview frame size"));
    }
    let c = corners.unwrap_or([0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0]);
    if c.iter().any(|v| !v.is_finite() || !(-0.1..=1.1).contains(v)) {
        return Err(bad("preview corners outside frame"));
    }
    let pts: [[f32; 2]; 4] = std::array::from_fn(|i| [c[i * 2] * sw as f32, c[i * 2 + 1] * sh as f32]);
    if !convex(&pts) {
        return Err(bad("preview corners not convex"));
    }
    let (wf, hf) = (out_w as f32, out_h as f32);
    let hm = homography([[0.0, 0.0], [wf, 0.0], [wf, hf], [0.0, hf]], pts).ok_or_else(|| bad("preview homography"))?;
    let src = Raster { w: sw, h: sh, ch: 3, data: rgb[..sw as usize * sh as usize * 3].to_vec() };
    let warped = src.warp(out_w, out_h, &hm);
    Ok(Page {
        page: 0,
        side: Side::Front,
        dpi: [dpi; 2],
        blank: None,
        image: Image { format: Format::Raw(Pixels::Rgb8), width: warped.w, height: warped.h, data: warped.data },
    })
}

fn cross(o: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

/// Every turn the same way (clockwise on screen) and none flat.
fn convex(p: &[[f32; 2]]) -> bool {
    (0..4).all(|i| cross(p[i], p[(i + 1) % 4], p[(i + 2) % 4]) > 0.0)
}

fn area(p: &[[f32; 2]]) -> f32 {
    (0..4).map(|i| p[i][0] * p[(i + 1) % 4][1] - p[(i + 1) % 4][0] * p[i][1]).sum::<f32>().abs() / 2.0
}

/// The projective map taking `from`'s four points to `to`'s (8 coefficients, the ninth 1).
pub(crate) fn homography(from: [[f32; 2]; 4], to: [[f32; 2]; 4]) -> Option<[f64; 8]> {
    let mut m = [[0f64; 9]; 8];
    for i in 0..4 {
        let ([x, y], [u, v]) = (from[i].map(f64::from), to[i].map(f64::from));
        m[i * 2] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u];
        m[i * 2 + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v];
    }
    // Gaussian elimination with partial pivoting.
    for col in 0..8 {
        let piv = (col..8).max_by(|&a, &b| m[a][col].abs().total_cmp(&m[b][col].abs()))?;
        if m[piv][col].abs() < 1e-9 {
            return None;
        }
        m.swap(col, piv);
        for r in 0..8 {
            if r != col {
                let (f, pivot) = (m[r][col] / m[col][col], m[col]);
                for (v, p) in m[r][col..].iter_mut().zip(&pivot[col..]) {
                    *v -= f * p;
                }
            }
        }
    }
    let h: [f64; 8] = std::array::from_fn(|i| m[i][8] / m[i][i]);
    h.iter().all(|v| v.is_finite()).then_some(h)
}
