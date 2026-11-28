//! Pages encoded as a PDF holds them: black and white as lossless JBIG2 (generic region) or CCITT
//! G4, whichever is smaller; grey and colour as JPEG.
//!
//! Never lossy JBIG2: its symbol substitution can swap one character for another (Xerox's
//! copiers turned 6s into 8s in 2013), and Germany's BSI TR-03138 rules it out for scans that
//! must stay faithful. The encoder is built without its symbol-dictionary feature.

use crate::{Error, ErrorKind, Pixels, Result};

/// How a page's image is encoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    /// `DCTDecode`.
    Jpeg,
    /// `JBIG2Decode`, a generic region (no globals), lossless.
    Jbig2,
    /// `CCITTFaxDecode`, `K -1`.
    G4,
}

/// A page's image, encoded.
#[derive(Clone, PartialEq)]
pub struct Encoded {
    pub encoding: Encoding,
    pub width: u32,
    pub height: u32,
    pub pixels: Pixels,
    pub dpi: f32,
    pub data: Vec<u8>,
    /// The scanner's own bytes, unchanged.
    pub unchanged: bool,
}

impl std::fmt::Debug for Encoded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Encoded({:?} {:?} {}x{} @{} dpi, {} bytes{})", self.encoding, self.pixels, self.width, self.height, self.dpi, self.data.len(), if self.unchanged { ", unchanged" } else { "" })
    }
}

pub(crate) fn jpeg(data: &[u8], w: u32, h: u32, ch: u8, dpi: f32, quality: u8) -> Result<Encoded> {
    let mut out = Vec::new();
    let mut e = jpeg_encoder::Encoder::new(&mut out, quality);
    e.set_optimized_huffman_tables(true);
    e.set_density(jpeg_encoder::Density::Inch { x: dpi.round() as u16, y: dpi.round() as u16 });
    let ty = if ch == 1 { jpeg_encoder::ColorType::Luma } else { jpeg_encoder::ColorType::Rgb };
    e.encode(data, w as u16, h as u16, ty).map_err(|e| Error::new(ErrorKind::Failed, format!("JPEG: {e}")))?;
    Ok(Encoded { encoding: Encoding::Jpeg, width: w, height: h, pixels: if ch == 1 { Pixels::Grey8 } else { Pixels::Rgb8 }, dpi, data: out, unchanged: false })
}

/// `ink` (one byte a pixel, 1 black) as lossless JBIG2 or G4, whichever is smaller.
pub(crate) fn bilevel(ink: &[u8], w: u32, h: u32, dpi: f32) -> Result<Encoded> {
    let jb = jbig2enc_rust::encode_single_image_lossless(ink, w, h, true).map(|r| r.page_data).map_err(|e| Error::new(ErrorKind::Failed, format!("JBIG2: {e}")));
    let g4 = g4(ink, w, h);
    let (encoding, data) = match jb {
        Ok(jb) if jb.len() <= g4.len() => (Encoding::Jbig2, jb),
        _ => (Encoding::G4, g4),
    };
    Ok(Encoded { encoding, width: w, height: h, pixels: Pixels::Bilevel, dpi, data, unchanged: false })
}

pub(crate) fn g4(ink: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut e = fax::encoder::Encoder::new(fax::VecWriter::new());
    for row in ink.chunks_exact(w as usize).take(h as usize) {
        let _ = e.encode_line(row.iter().map(|&b| if b == 1 { fax::Color::Black } else { fax::Color::White }), w);
    }
    match e.finish() {
        Ok(wr) => wr.finish(),
        Err(never) => match never {},
    }
}

/// Black and white from the normalised grey (see [`super::analyse::normalize`]): thresholded
/// where its histogram splits (Otsu, kept between 38% and 78%), lone specks dropped. One byte a
/// pixel, 1 black.
pub(crate) fn threshold(norm: &[u8], w: u32, h: u32) -> Vec<u8> {
    let (wu, hu) = (w as usize, h as usize);
    let mut hist = [0u32; 256];
    for &v in norm {
        hist[v as usize] += 1;
    }
    let t = otsu(&hist).clamp(96, 200);
    let mut ink: Vec<u8> = norm.iter().map(|&v| (v < t) as u8).collect();
    // A black pixel with no black neighbour is a speck.
    for y in 0..hu {
        for x in 0..wu {
            if ink[y * wu + x] == 0 {
                continue;
            }
            let lonely = (y.saturating_sub(1)..(y + 2).min(hu)).all(|yy| (x.saturating_sub(1)..(x + 2).min(wu)).all(|xx| (xx == x && yy == y) || ink[yy * wu + xx] == 0));
            if lonely {
                ink[y * wu + x] = 0;
            }
        }
    }
    ink
}

pub(crate) fn otsu(hist: &[u32; 256]) -> u8 {
    let total: f64 = hist.iter().map(|&n| n as f64).sum();
    let sum: f64 = hist.iter().enumerate().map(|(i, &n)| i as f64 * n as f64).sum();
    let (mut wb, mut sb, mut best, mut t) = (0.0, 0.0, 0.0, 128u8);
    for (i, &n) in hist.iter().enumerate() {
        wb += n as f64;
        if wb == 0.0 {
            continue;
        }
        let wf = total - wb;
        if wf == 0.0 {
            break;
        }
        sb += i as f64 * n as f64;
        let (mb, mf) = (sb / wb, (sum - sb) / wf);
        let between = wb * wf * (mb - mf).powi(2);
        if between > best {
            best = between;
            t = i as u8;
        }
    }
    t.saturating_add(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Text-like ink: lines of bars of varying length, with gaps and lone dots.
    fn ink(w: u32, h: u32) -> Vec<u8> {
        (0..h).flat_map(|y| (0..w).map(move |x| (y % 40 < 22 && x > 30 && x < w - 30 && (x * 7 + y * 3) % 50 < 37) as u8 | ((x * 13 + y * 17) % 997 == 0) as u8)).collect()
    }

    struct Rows {
        w: usize,
        out: Vec<u8>,
        x: usize,
    }

    impl hayro_jbig2::Decoder for Rows {
        fn push_pixel(&mut self, black: bool) {
            if self.x < self.w {
                self.out.push(black as u8);
            }
            self.x += 1;
        }
        fn push_pixel_chunk(&mut self, black: bool, n: u32) {
            for _ in 0..8 * n {
                self.push_pixel(black);
            }
        }
        fn next_line(&mut self) {
            self.x = 0;
        }
    }

    impl hayro_ccitt::Decoder for Rows {
        fn push_row(&mut self, changes: &[u32]) {
            let mut black = false;
            let mut at = 0;
            for &c in changes.iter().chain(std::iter::once(&(self.w as u32))) {
                self.out.extend(std::iter::repeat_n(black as u8, c as usize - at));
                at = c as usize;
                black = !black;
            }
        }
    }

    #[test]
    fn jbig2_and_g4_give_back_every_pixel() {
        let (w, h) = (613, 401);
        let src = ink(w, h);
        let jb = jbig2enc_rust::encode_single_image_lossless(&src, w, h, true).unwrap().page_data;
        let page = hayro_jbig2::Page::new_embedded(&jb, None, &hayro_jbig2::DecodeSettings::default()).unwrap();
        let mut rows = Rows { w: w as usize, out: Vec::new(), x: 0 };
        page.decode(&mut rows).unwrap();
        assert!(rows.out == src, "JBIG2 changed pixels");
        let g4 = g4(&src, w, h);
        let settings = hayro_ccitt::DecodeSettings { columns: w, rows: h, end_of_block: true, end_of_line: false, rows_are_byte_aligned: false, encoding: hayro_ccitt::EncodingMode::Group4, strict: true };
        let mut rows = Rows { w: w as usize, out: Vec::new(), x: 0 };
        hayro_ccitt::decode(&g4, &mut rows, &mut hayro_ccitt::DecoderContext::new(settings)).unwrap();
        assert!(rows.out == src, "G4 changed pixels");
        // The smaller of the two is kept.
        let b = bilevel(&src, w, h, 300.0).unwrap();
        assert_eq!(b.data.len(), jb.len().min(g4.len()));
    }
}
