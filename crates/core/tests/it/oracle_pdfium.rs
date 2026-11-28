//! PDFium as the oracle: our text and pixels against PDFium's on the corpus. Opt-in, since
//! PDFium is a native library we never ship:
//!   READER_PDFIUM_LIB=/path/to/libpdfium.dylib cargo test --release -p reader-core --test it oracle_pdfium -- --nocapture
//! (prebuilt libraries: https://github.com/bblanchon/pdfium-binaries)

use pdfium_render::prelude::*;
use reader_core::{CancelToken, Document, RenderRequest};
use unicode_normalization::UnicodeNormalization;

fn squash(s: &str) -> Vec<char> {
    s.nfkc().filter(|c| !c.is_whitespace()).collect()
}

fn similarity(a: &[char], b: &[char]) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + (ca != cb) as usize).min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    1.0 - prev[b.len()] as f64 / a.len().max(b.len()) as f64
}

/// Mean SSIM on luminance over 8x8 windows (the benchmark's fidelity metric).
fn ssim(a: &[u8], b: &[u8], w: usize, h: usize) -> f64 {
    let l = |d: &[u8], x: usize, y: usize| {
        let i = (y * w + x) * 4;
        0.299 * d[i] as f64 + 0.587 * d[i + 1] as f64 + 0.114 * d[i + 2] as f64
    };
    let (c1, c2) = ((0.01f64 * 255.0).powi(2), (0.03f64 * 255.0).powi(2));
    let (mut total, mut n) = (0.0, 0);
    for wy in (0..h.saturating_sub(7)).step_by(8) {
        for wx in (0..w.saturating_sub(7)).step_by(8) {
            let (mut sa, mut sb, mut saa, mut sbb, mut sab) = (0.0, 0.0, 0.0, 0.0, 0.0);
            for y in wy..wy + 8 {
                for x in wx..wx + 8 {
                    let (p, q) = (l(a, x, y), l(b, x, y));
                    sa += p;
                    sb += q;
                    saa += p * p;
                    sbb += q * q;
                    sab += p * q;
                }
            }
            let k = 64.0;
            let (ma, mb) = (sa / k, sb / k);
            let (va, vb, cov) = (saa / k - ma * ma, sbb / k - mb * mb, sab / k - ma * mb);
            total += ((2.0 * ma * mb + c1) * (2.0 * cov + c2)) / ((ma * ma + mb * mb + c1) * (va + vb + c2));
            n += 1;
        }
    }
    if n == 0 { 1.0 } else { total / n as f64 }
}

/// Pages below the SSIM bar that were reviewed by eye and are fine, with why.
const REVIEWED: &[(&str, usize, &str)] = &[
    ("bench/gen/text_udhr_eng.pdf", 1, "dense 10 pt text; hayro's glyphs are slightly lighter than PDFium's, same shapes and positions"),
    ("bench/gen/text_udhr_eng.pdf", 2, "as page 1"),
];

#[test]
fn text_and_pixels_agree_with_pdfium() {
    let Some(lib) = std::env::var_os("READER_PDFIUM_LIB") else {
        eprintln!("READER_PDFIUM_LIB not set: skipping the PDFium oracle");
        return;
    };
    let pdfium = Pdfium::new(Pdfium::bind_to_library(lib).expect("load PDFium"));
    let corpus = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let files = ["attention.pdf", "progit.pdf", "pdf_reference_1-7.pdf", "f1040.pdf", "udhr_chn.pdf", "bench/gen/text_udhr_eng.pdf", "bench/gen/text_udhr_jpn.pdf", "bench/gen/text_udhr_kor.pdf"];
    let mut low = Vec::new();
    for f in files {
        let path = corpus.join(f);
        if !path.exists() {
            continue;
        }
        let doc = Document::open(&path).unwrap();
        let theirs = pdfium.load_pdf_from_file(&path, None).unwrap();
        for p in [0usize, doc.page_count() / 2].into_iter().filter(|p| *p < doc.page_count()) {
            let page = theirs.pages().get(p as i32).unwrap();
            let t_ours = squash(&doc.text_page(p).unwrap().text());
            let t_theirs = squash(&page.text().unwrap().all());
            let text = similarity(&t_ours, &t_theirs);
            let ours = doc.render(&RenderRequest::page(p, 2.0), &CancelToken::new()).unwrap();
            let cfg = PdfRenderConfig::new().set_target_size(ours.width as i32, ours.height as i32).render_form_data(true);
            let bm = page.render_with_config(&cfg).unwrap();
            let px = if bm.width() as u32 == ours.width && bm.height() as u32 == ours.height {
                ssim(&ours.data, &bm.as_rgba_bytes(), ours.width as usize, ours.height as usize)
            } else {
                f64::NAN
            };
            eprintln!("{f} page {}: text {text:.3}, SSIM {px:.3}", p + 1);
            let reviewed = REVIEWED.iter().any(|(rf, rp, _)| *rf == f && *rp == p + 1);
            if text < 0.95 || ((px.is_nan() || px < 0.95) && !reviewed) {
                low.push(format!("{f} page {}: text {text:.3}, SSIM {px:.3}", p + 1));
            }
        }
    }
    assert!(low.is_empty(), "pages to review by eye: {low:#?}");
}
