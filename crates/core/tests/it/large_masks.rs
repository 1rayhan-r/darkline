//! A 1-bit image mask much larger than it's drawn is decoded straight to about that size (the
//! packed bits box-filtered, vendor/hayro-interpret): the result must match what the full-size
//! mask would show, solid areas solid and fine detail as its share of grey.

use reader_core::{CancelToken, Document, RenderRequest};

const N: usize = 2000;

/// A page drawing an N x N /ImageMask over 400 x 400 points: in the top half the left side
/// paints and the right doesn't; the bottom half alternates columns. `decode` is the mask's
/// /Decode (`[0 1]`: a 0 bit paints).
fn mask_pdf(decode: &str) -> Vec<u8> {
    let paints = decode == "[0 1]";
    let row_bytes = N / 8;
    let mut data = vec![0u8; row_bytes * N];
    for y in 0..N {
        for x in 0..N {
            let paint = if y < N / 2 { x < N / 2 } else { x % 2 == 0 };
            // A painting sample is 0 under [0 1], 1 under [1 0].
            if paint != paints {
                data[y * row_bytes + x / 8] |= 0x80 >> (x % 8);
            }
        }
    }
    let image = format!("<< /Type /XObject /Subtype /Image /Width {N} /Height {N} /ImageMask true /BitsPerComponent 1 /Decode {decode} /Length {} >>", data.len());
    let content = b"q 0 g 400 0 0 400 0 0 cm /Im0 Do Q";
    let mut objs: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 400] /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
        [format!("<< /Length {} >>\nstream\n", content.len()).into_bytes(), content.to_vec(), b"\nendstream".to_vec()].concat(),
        [format!("{image}\nstream\n").into_bytes(), data, b"\nendstream".to_vec()].concat(),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter_mut().enumerate() {
        offs.push(out.len());
        out.extend(format!("{} 0 obj\n", i + 1).bytes());
        out.append(o);
        out.extend(b"\nendobj\n");
    }
    let x = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offs.len() + 1).bytes());
    for o in offs {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).bytes());
    out
}

/// Mean grey (0-255) over a box of the rendered page, in pixels.
fn mean(bm: &reader_core::Bitmap, x0: u32, y0: u32, x1: u32, y1: u32) -> f64 {
    let mut sum = 0u64;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * bm.width + x) * 4) as usize;
            sum += (bm.data[i] as u64 + bm.data[i + 1] as u64 + bm.data[i + 2] as u64) / 3;
        }
    }
    sum as f64 / ((x1 - x0) * (y1 - y0)) as f64
}

#[test]
fn a_large_mask_drawn_small_keeps_its_areas_and_its_grey() {
    for decode in ["[0 1]", "[1 0]"] {
        let doc = Document::from_bytes(mask_pdf(decode), None).unwrap();
        // 400 pixels for 2000 samples: five to a pixel each way.
        let bm = doc.render(&RenderRequest::page(0, 1.0), &CancelToken::new()).unwrap();
        assert_eq!((bm.width, bm.height), (400, 400));
        let (painted, clear, fine) = (mean(&bm, 20, 20, 180, 180), mean(&bm, 220, 20, 380, 180), mean(&bm, 20, 220, 380, 380));
        assert!(painted < 20.0, "{decode}: the painted quarter is {painted}");
        assert!(clear > 235.0, "{decode}: the clear quarter is {clear}");
        assert!((fine - 127.5).abs() < 25.0, "{decode}: alternating columns come out {fine}, not mid-grey");
    }
}
