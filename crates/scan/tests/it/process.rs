//! Processing on real scans (the corpus's 300 dpi book, its pages as the scanner's JPEGs, here at
//! half resolution to stay cheap) and on pages made to a known answer: the skew measured, the
//! feeder's backing cropped, the upright turn found, blank pages found without taking any page
//! with something on it for blank, the colour class, and the scanner's JPEG kept.

use reader_ops::inspect::{ExtractMode, Inspector, PixelData};
use reader_scan::process::{ColourChoice, Options, process};
use reader_scan::{ColourMode, Format, Image, Page, Pixels, Side};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

pub fn corpus(name: &str) -> Option<std::path::PathBuf> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus").join(name);
    p.exists().then_some(p)
}

/// RGB pixels at 150 dpi.
#[derive(Clone)]
pub struct Rgb {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

impl Rgb {
    pub fn page(&self, dpi: f32) -> Page {
        Page { page: 0, side: Side::Front, image: Image { format: Format::Raw(Pixels::Rgb8), width: self.w, height: self.h, data: self.data.clone() }, dpi: [dpi; 2], blank: None }
    }

    fn at(&self, x: f64, y: f64) -> [u8; 3] {
        let (x0, y0) = (x.floor() as i64, y.floor() as i64);
        let (fx, fy) = (x - x0 as f64, y - y0 as f64);
        let p = |xx: i64, yy: i64, k: usize| -> f64 {
            if xx < 0 || yy < 0 || xx >= self.w as i64 || yy >= self.h as i64 { 255.0 } else { self.data[((yy as usize) * self.w as usize + xx as usize) * 3 + k] as f64 }
        };
        [0, 1, 2].map(|k| ((p(x0, y0, k) * (1.0 - fx) + p(x0 + 1, y0, k) * fx) * (1.0 - fy) + (p(x0, y0 + 1, k) * (1.0 - fx) + p(x0 + 1, y0 + 1, k) * fx) * fy).round() as u8)
    }

    /// Its content turned so lines slope `deg` down to the right.
    pub fn skewed(&self, deg: f64) -> Rgb {
        let (s, c) = (-deg.to_radians()).sin_cos();
        let (cx, cy) = (self.w as f64 / 2.0, self.h as f64 / 2.0);
        let mut data = Vec::with_capacity(self.data.len());
        for y in 0..self.h {
            for x in 0..self.w {
                let (dx, dy) = (x as f64 + 0.5 - cx, y as f64 + 0.5 - cy);
                data.extend(self.at(cx + c * dx - s * dy - 0.5, cy + s * dx + c * dy - 0.5));
            }
        }
        Rgb { data, ..*self }
    }

    /// Its content turned a quarter clockwise `q` times.
    pub fn turned(&self, q: u32) -> Rgb {
        let mut r = self.clone();
        for _ in 0..q % 4 {
            let (w, h) = (r.w as usize, r.h as usize);
            let mut data = vec![0u8; w * h * 3];
            for y in 0..h {
                for x in 0..w {
                    // (x, y) goes to (h - 1 - y, x) in an h-wide image.
                    let (nx, ny) = (h - 1 - y, x);
                    data[(ny * h + nx) * 3..][..3].copy_from_slice(&r.data[(y * w + x) * 3..][..3]);
                }
            }
            r = Rgb { w: h as u32, h: w as u32, data };
        }
        r
    }

    /// With a dark border (a feeder's backing) of these widths: left, top, right, bottom.
    pub fn framed(&self, [l, t, r, b]: [u32; 4]) -> Rgb {
        let (w, h) = (self.w + l + r, self.h + t + b);
        let mut data = vec![28u8; (w * h * 3) as usize];
        for y in 0..self.h {
            let dst = (((y + t) * w + l) * 3) as usize;
            data[dst..dst + (self.w * 3) as usize].copy_from_slice(&self.data[(y * self.w * 3) as usize..][..(self.w * 3) as usize]);
        }
        Rgb { w, h, data }
    }
}

/// Page `n` (1-based) of the corpus's 300 dpi book scan, at 150 dpi; `None` when the corpus
/// isn't fetched.
pub fn book_page(n: usize) -> Option<Rgb> {
    let bytes = std::fs::read(corpus("bench/scan_300dpi_imageonly.pdf")?).ok()?;
    let insp = Inspector::open(Arc::new(reader_ops::Bytes::Owned(bytes)), None).ok()?;
    image_of(&insp, n - 1, 2)
}

/// The largest image of a page, decoded, shrunk by `k`.
pub fn image_of(insp: &Inspector, page: usize, k: u32) -> Option<Rgb> {
    let r = insp.page_images(page, Some(ExtractMode::Decoded), &Mutex::new(HashSet::new())).ok()?;
    let (w, h, ch, data) = r.pixels.into_iter().find_map(|(_, px)| match px {
        PixelData::Raw { width, height, channels, data } if channels == 3 || channels == 1 => Some((width, height, channels as usize, data)),
        _ => None,
    })?;
    let (nw, nh) = (w / k, h / k);
    let mut out = Vec::with_capacity((nw * nh * 3) as usize);
    for y in 0..nh {
        for x in 0..nw {
            for c in 0..3 {
                let mut s = 0u32;
                for yy in 0..k {
                    for xx in 0..k {
                        let i = ((y * k + yy) * w + x * k + xx) as usize * ch;
                        s += data[i + c.min(ch - 1)] as u32;
                    }
                }
                out.push((s / (k * k)) as u8);
            }
        }
    }
    Some(Rgb { w: nw, h: nh, data: out })
}

fn only(f: impl FnOnce(&mut Options)) -> Options {
    let mut o = Options { straighten: false, crop: false, upright: false, detect_blank: false, colour: ColourChoice::Auto, keep_device_images: false };
    f(&mut o);
    o
}

#[test]
fn the_skew_of_a_real_scan_is_measured_and_straightened() {
    let Some(p) = book_page(15) else { return };
    let o = only(|o| o.straighten = true);
    // The page as scanned is straight to within what's worth turning.
    assert_eq!(process(&p.page(150.0), &o).unwrap().skew, 0.0);
    for deg in [2.0, -1.5, 3.7] {
        let got = process(&p.skewed(deg).page(150.0), &o).unwrap().skew;
        assert!((got as f64 - deg).abs() <= 0.15, "skewed {deg}°, measured {got}°");
    }
}

#[test]
fn the_feeders_dark_backing_is_cropped_and_a_page_without_any_isnt() {
    let Some(p) = book_page(15) else { return };
    let o = only(|o| o.crop = true);
    let r = process(&p.framed([30, 22, 18, 40]).page(150.0), &o).unwrap();
    assert!(r.cropped && r.image.width.abs_diff(p.w) <= 3 && r.image.height.abs_diff(p.h) <= 3, "{} × {} from {} × {}", r.image.width, r.image.height, p.w, p.h);
    assert!(!process(&p.page(150.0), &o).unwrap().cropped);
}

#[test]
fn a_turned_page_is_shown_upright() {
    let Some(p) = book_page(15) else { return };
    let o = only(|o| o.upright = true);
    // Content turned a quarter clockwise q times is shown with /Rotate 360 - 90q.
    for (q, rotate) in [(0, 0), (1, 270), (2, 180), (3, 90)] {
        assert_eq!(process(&p.turned(q).page(150.0), &o).unwrap().rotate, rotate, "turned {q} quarters");
    }
}

#[test]
fn no_page_of_a_real_scan_with_something_on_it_is_taken_for_blank() {
    let Some(path) = corpus("bench/scan_300dpi_imageonly.pdf") else { return };
    let insp = Inspector::open(Arc::new(reader_ops::Bytes::Owned(std::fs::read(path).unwrap())), None).unwrap();
    let o = only(|o| o.detect_blank = true);
    // Covers, endpapers, an engraving, a title page, a stamp over show-through, text pages.
    for n in [1, 2, 3, 4, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 35, 36, 37, 38, 39, 40] {
        let p = image_of(&insp, n - 1, 2).unwrap();
        assert!(!process(&p.page(150.0), &o).unwrap().blank, "page {n} was taken for blank");
    }
}

/// White paper, 150 dpi A4, with paper noise and feeder dust.
fn paper() -> Rgb {
    let (w, h) = (1240u32, 1754u32);
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for i in 0..w * h {
        let n = (i.wrapping_mul(2_654_435_761) >> 28) as u8;
        data.extend([236 + n / 2; 3]);
    }
    let mut r = Rgb { w, h, data };
    for k in 0..40u32 {
        // Dust: specks of 1-2 pixels (under 0.3 mm).
        let (x, y) = (50 + (k * 97) % (w - 100), 50 + (k * 389) % (h - 100));
        for (dx, dy) in [(0, 0), (1, 0)] {
            r.data[(((y + dy) * w + x + dx) * 3) as usize..][..3].copy_from_slice(&[90; 3]);
        }
    }
    r
}

#[test]
fn blank_paper_with_dust_and_show_through_is_blank_and_a_page_number_isnt() {
    let o = only(|o| o.detect_blank = true);
    let mut p = paper();
    assert!(process(&p.page(150.0), &o).unwrap().blank);
    // Show-through: the book's text, mirrored, at an eighth of its contrast.
    if let Some(text) = book_page(15) {
        for y in 0..p.h.min(text.h) {
            for x in 0..p.w.min(text.w) {
                let t = text.data[((y * text.w + (text.w - 1 - x)) * 3) as usize] as i32;
                let i = ((y * p.w + x) * 3) as usize;
                let v = (p.data[i] as i32 - (200 - t).max(0) / 8).clamp(0, 255) as u8;
                p.data[i..i + 3].copy_from_slice(&[v; 3]);
            }
        }
        assert!(process(&p.page(150.0), &o).unwrap().blank, "show-through alone is blank");
    }
    // A page number: two digits 3 mm high, dark grey, at the foot.
    for (dx, y0) in [(0u32, 1650u32), (14, 1650)] {
        for y in y0..y0 + 18 {
            for x in 610 + dx..614 + dx {
                p.data[((y * p.w + x) * 3) as usize..][..3].copy_from_slice(&[70; 3]);
            }
        }
    }
    assert!(!process(&p.page(150.0), &o).unwrap().blank, "a page number isn't blank");
}

#[test]
fn text_on_aged_paper_is_black_and_white_and_a_colour_cover_or_photo_is_colour() {
    let o = only(|_| {});
    let Some(text) = book_page(15) else { return };
    assert_eq!(process(&text.page(150.0), &o).unwrap().class, ColourMode::BlackAndWhite);
    assert_eq!(process(&book_page(39).unwrap().page(150.0), &o).unwrap().class, ColourMode::Colour);
    if let Some(path) = corpus("bench/photo_menu.pdf") {
        let insp = Inspector::open(Arc::new(reader_ops::Bytes::Owned(std::fs::read(path).unwrap())), None).unwrap();
        assert_eq!(process(&image_of(&insp, 0, 4).unwrap().page(75.0), &o).unwrap().class, ColourMode::Colour);
    }
    // A grey photo-like ramp in a white page: grey.
    let mut p = paper();
    for y in 400..900 {
        for x in 200..1000 {
            let v = (60 + (x - 200) / 5 + ((x * 7 + y * 13) % 23)) as u8;
            p.data[((y * p.w + x) * 3) as usize..][..3].copy_from_slice(&[v; 3]);
        }
    }
    assert_eq!(process(&p.page(150.0), &o).unwrap().class, ColourMode::Grey);
}

/// A colour photo-like JPEG `w` × `h`: smooth gradients, no lines.
pub fn colour_jpeg(w: u16, h: u16) -> Vec<u8> {
    let (fw, fh) = (w as f32, h as f32);
    let px: Vec<u8> = (0..h as u32).flat_map(|y| (0..w as u32).flat_map(move |x| {
        let (u, v) = (x as f32 / fw, y as f32 / fh);
        [(120.0 + 120.0 * u) as u8, (200.0 - 80.0 * v) as u8, (140.0 + 100.0 * (u * v)) as u8]
    })).collect();
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 85).encode(&px, w, h, jpeg_encoder::ColorType::Rgb).unwrap();
    out
}

#[test]
fn the_scanners_jpeg_is_kept_when_nothing_changes_it() {
    let jpeg = colour_jpeg(400, 560);
    let page = |dpi: f32| Page { page: 0, side: Side::Front, image: Image::jpeg(jpeg.clone()).unwrap(), dpi: [dpi; 2], blank: None };
    let r = process(&page(200.0), &Options::default()).unwrap();
    assert!(r.image.unchanged && r.image.data == jpeg && r.class == ColourMode::Colour, "{:?}", r.image);
    // At 300 dpi it's brought to 200, unless the scanner's images are to be kept.
    let r = process(&page(300.0), &Options::default()).unwrap();
    assert!(!r.image.unchanged && r.image.width == 267, "{:?}", r.image);
    let r = process(&page(300.0), &Options { keep_device_images: true, ..Options::default() }).unwrap();
    assert!(r.image.unchanged && r.image.data == jpeg);
}
