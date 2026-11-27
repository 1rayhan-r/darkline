//! Cropping and page sizes: crops on turned pages, ranges, cropping to what a corpus page draws,
//! removing a crop, resizing (scaled to fit, kept and centred; turned pages, UserUnit,
//! annotations moved with the content), incremental round trips checked with `qpdf`, how
//! printing treats them, and PDFium drawing what we draw (with `READER_PDFIUM_LIB`).

use reader_core::{Bitmap, CancelToken, Document, RenderRequest};
use reader_ops::Bytes;
use reader_ops::edit::crop::{self, Fit};
use reader_ops::edit::{self, EditDoc, Op, PageGeom, SaveOptions};
use reader_ops::print::{self, PrintOptions, Scale, Sheet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn pdf(objs: &[&str]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let x = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f\r\n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

fn stream(s: &str) -> String {
    format!("<< /Length {} >>\nstream\n{s}\nendstream", s.len())
}

fn open(b: &[u8]) -> EditDoc {
    edit::open(Arc::new(Bytes::Owned(b.to_vec())), None, None).unwrap()
}

fn shown(d: &EditDoc) -> Document {
    Document::from_bytes(d.to_bytes(&SaveOptions::default()).unwrap(), None).unwrap()
}

fn render(doc: &Document, page: usize, scale: f32) -> Bitmap {
    doc.render(&RenderRequest::page(page, scale), &CancelToken::new()).unwrap()
}

fn px(b: &Bitmap, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * b.width + x) * 4) as usize;
    [b.data[i], b.data[i + 1], b.data[i + 2]]
}

/// Share of pixels that differ by more than 48 in a channel.
fn differ(a: &Bitmap, b: &Bitmap) -> f64 {
    assert_eq!((a.width, a.height), (b.width, b.height), "sizes");
    let n = a.data.as_chunks::<4>().0.iter().zip(b.data.as_chunks::<4>().0).filter(|(p, q)| p.iter().zip(q.iter()).take(3).any(|(x, y)| x.abs_diff(*y) > 48)).count();
    n as f64 / (a.width * a.height) as f64
}

/// The pixels of `b` inside `r` (x, y, w, h).
fn region(b: &Bitmap, r: [u32; 4]) -> Bitmap {
    let mut data = Vec::with_capacity((r[2] * r[3] * 4) as usize);
    for y in r[1]..r[1] + r[3] {
        let i = ((y * b.width + r[0]) * 4) as usize;
        data.extend_from_slice(&b.data[i..i + (r[2] * 4) as usize]);
    }
    Bitmap { width: r[2], height: r[3], data, ..b.clone() }
}

/// A test's own temporary folder, removed when the test ends.
struct Tmp(PathBuf);

impl Tmp {
    fn new(test: &str) -> Tmp {
        let dir = std::env::temp_dir().join(format!("reader-crop-{}-{test}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Tmp(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn qpdf(path: &Path) {
    if let Ok(o) = std::process::Command::new("qpdf").arg("--check").arg(path).output() {
        assert!(o.status.success(), "qpdf --check: {}", String::from_utf8_lossy(&o.stdout));
    }
}

/// Three pages: 400 x 300 turned 90° (shown 300 x 400), A4-ish 300 x 400, and one with UserUnit 2.
/// Each draws coloured blocks at known places, and page 2 has a square annotation.
fn pages() -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R 5 0 R 8 0 R] /Count 3 /Resources << >> >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 300] /Rotate 90 /Contents 4 0 R >>".into(),
        stream("1 0 0 rg 0 0 100 50 re f 0 0 1 rg 300 250 100 50 re f 0 g 150 100 100 100 re f"),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Contents 6 0 R /Annots [7 0 R] >>".into(),
        stream("0 0.6 0 rg 20 20 260 360 re f"),
        "<< /Type /Annot /Subtype /Square /F 4 /Rect [100 100 140 140] /C [1 0 0] >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /UserUnit 2 /Contents 9 0 R >>".into(),
        stream("0 0 1 rg 0 0 300 400 re f"),
    ];
    pdf(&objs.iter().map(String::as_str).collect::<Vec<_>>())
}

#[test]
fn a_crop_on_a_turned_page_shows_exactly_that_part() {
    let mut d = open(&pages());
    let before = render(&shown(&d), 0, 1.0);
    // Page space: from the shown (turned) page's top-left.
    let r = [40.0, 60.0, 240.0, 330.0];
    d.apply(Op::Crop { boxes: vec![(0, r)] }).unwrap();
    let after = shown(&d);
    let s = after.page_size(0).unwrap();
    assert_eq!((s.w, s.h), (200.0, 270.0));
    let a = render(&after, 0, 1.0);
    let want = region(&before, [40, 60, 200, 270]);
    assert!(differ(&a, &want) < 0.002, "{}", differ(&a, &want));
    // Hidden, not removed: removing the crop brings it all back.
    d.apply(Op::Uncrop { pages: vec![0] }).unwrap();
    let back = render(&shown(&d), 0, 1.0);
    assert!(differ(&back, &before) < 0.001);
}

#[test]
fn a_range_crops_only_its_pages() {
    let mut d = open(&pages());
    let pick = reader_core::parse_page_range("2-3", 3).unwrap();
    d.apply(Op::Crop { boxes: pick.iter().map(|&p| (p, [10.0, 10.0, 110.0, 110.0])).collect() }).unwrap();
    let doc = shown(&d);
    assert_eq!(doc.page_size(0).unwrap().w, 300.0, "page 1 is as it was");
    assert_eq!((doc.page_size(1).unwrap().w, doc.page_size(2).unwrap().h), (100.0, 100.0));
}

#[test]
fn auto_crop_keeps_everything_a_page_draws() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let mut checked = 0;
    for (f, page) in [("attention.pdf", 0), ("attention.pdf", 2), ("progit.pdf", 10), ("udhr_chn.pdf", 1), ("scan_harryallen.pdf", 5), ("f1040.pdf", 0)] {
        let path = root.join(f);
        let Ok(doc) = Document::open(&path) else { continue };
        let b = crop::content_bounds(&doc, page).unwrap().expect("the page draws something");
        let size = doc.page_size(page).unwrap();
        assert!(b[0] >= 0.0 && b[1] >= 0.0 && b[2] <= size.w as f64 + 0.01 && b[3] <= size.h as f64 + 0.01, "{f}: {b:?} inside {size:?}");
        let mut d = edit::open(Arc::new(Bytes::open(&path).unwrap()), None, Some(&path)).unwrap();
        d.apply(Op::Crop { boxes: vec![(page, b)] }).unwrap();
        // Every pixel the page drew is still drawn.
        let full = render(&doc, page, 1.0);
        let cropped = render(&shown(&d), page, 1.0);
        let r = [b[0].floor() as u32, b[1].floor() as u32, cropped.width, cropped.height];
        let r = [r[0], r[1], r[2].min(full.width - r[0]), r[3].min(full.height - r[1])];
        let kept = region(&full, r);
        let ink = |bm: &Bitmap| bm.data.as_chunks::<4>().0.iter().filter(|p| p[0].min(p[1]).min(p[2]) < 245).count();
        assert!(ink(&kept) as f64 >= ink(&full) as f64 * 0.995, "{f} page {}: ink lost ({} of {})", page + 1, ink(&kept), ink(&full));
        checked += 1;
    }
    eprintln!("auto-crop checked on {checked} corpus pages");
}

#[test]
fn resizing_scales_to_fit_or_keeps_the_size_centred() {
    let a4 = Sheet::paper("a4").unwrap();
    let tmp = Tmp::new("fit");
    for fit in [Fit::Scale, Fit::Centre] {
        let mut d = open(&pages());
        d.apply(Op::Resize { pages: vec![1], size: [a4.0, a4.1], fit }).unwrap();
        let doc = shown(&d);
        let s = doc.page_size(1).unwrap();
        assert!((s.w as f64 - a4.0).abs() < 0.01 && (s.h as f64 - a4.1).abs() < 0.01, "{s:?}");
        // The same as the print layout putting the old page on that paper.
        let orig = open(&pages());
        let mut sheet = Sheet::new(a4.0, a4.1);
        sheet.scale = if fit == Fit::Scale { Scale::Fit } else { Scale::Actual };
        let out = tmp.path(&format!("layout-{fit:?}.pdf"));
        print::print_document(&orig, &PrintOptions { pages: vec![1], markups: true, sheet: Some(sheet), as_image: None }, &out).unwrap();
        let want = render(&Document::open(&out).unwrap(), 0, 1.0);
        let got = render(&doc, 1, 1.0);
        assert!(differ(&got, &want) < 0.003, "{fit:?}: {}", differ(&got, &want));
        // The annotation moved with the content.
        let annot = edit::annots::list(&d, 1).unwrap();
        let r = annot[0].rect;
        let k = if fit == Fit::Scale { (a4.0 / 300.0).min(a4.1 / 400.0) } else { 1.0 };
        assert!(((r[2] - r[0]) - 40.0 * k).abs() < 0.05, "annotation {r:?}");
    }
}

#[test]
fn resizing_respects_turned_pages_and_user_unit() {
    let mut d = open(&pages());
    let letter = [612.0, 792.0];
    d.apply(Op::Resize { pages: vec![0, 2], size: letter, fit: Fit::Scale }).unwrap();
    // Page 1 shows portrait (turned): portrait Letter as shown, its media box landscape.
    let g = PageGeom::of(&d, d.page(0).unwrap());
    assert_eq!(g.rotate, 90);
    assert_eq!(g.size(), (612.0, 792.0));
    assert_eq!(g.media, [0.0, 0.0, 792.0, 612.0]);
    // UserUnit 2: half as many units make Letter.
    let g = PageGeom::of(&d, d.page(2).unwrap());
    assert_eq!(g.size(), (306.0, 396.0));
    // The turned page's picture: its blocks scaled and centred as the print layout would.
    let doc = shown(&d);
    let mut sheet = Sheet::new(612.0, 792.0);
    sheet.scale = Scale::Fit;
    let tmp = Tmp::new("turned");
    let out = tmp.path("turned-layout.pdf");
    print::print_document(&open(&pages()), &PrintOptions { pages: vec![0], markups: true, sheet: Some(sheet), as_image: None }, &out).unwrap();
    let want = render(&Document::open(&out).unwrap(), 0, 1.0);
    assert!(differ(&render(&doc, 0, 1.0), &want) < 0.003);
}

#[test]
fn crops_and_sizes_save_incrementally_and_print_right() {
    let tmp = Tmp::new("save");
    let src = tmp.path("src.pdf");
    std::fs::write(&src, pages()).unwrap();
    let mut d = edit::open(Arc::new(Bytes::open(&src).unwrap()), None, Some(&src)).unwrap();
    d.apply(Op::Crop { boxes: vec![(1, [50.0, 50.0, 250.0, 350.0])] }).unwrap();
    d.apply(Op::Resize { pages: vec![2], size: [595.0, 842.0], fit: Fit::Centre }).unwrap();
    let out = tmp.path("saved.pdf");
    let r = d.save(&out, false, &SaveOptions { new_file: true, mode: edit::SaveMode::Incremental, ..Default::default() }).unwrap();
    assert_eq!(r.mode, "incremental");
    let original = std::fs::read(&src).unwrap();
    assert!(std::fs::read(&out).unwrap().starts_with(&original), "the original bytes kept");
    qpdf(&out);
    let doc = Document::open(&out).unwrap();
    assert_eq!((doc.page_size(1).unwrap().w, doc.page_size(1).unwrap().h), (200.0, 300.0));
    // Printing: the cropped file needs the writer (CoreGraphics and CUPS print the media box);
    // the job's page is the crop.
    let saved = edit::open(Arc::new(Bytes::open(&out).unwrap()), None, Some(&out)).unwrap();
    assert_eq!(print::needs_rewrite(&saved), Some("cropped pages"));
    let job = tmp.path("job.pdf");
    print::print_document(&saved, &PrintOptions::all(3), &job).unwrap();
    let j = Document::open(&job).unwrap();
    assert_eq!((j.page_size(1).unwrap().w, j.page_size(1).unwrap().h), (200.0, 300.0));
    // Removing the crop: back to the media box.
    let mut u = saved.clone();
    u.apply(Op::Uncrop { pages: vec![1] }).unwrap();
    let plain = tmp.path("uncropped.pdf");
    u.save(&plain, false, &SaveOptions { new_file: true, mode: edit::SaveMode::Incremental, ..Default::default() }).unwrap();
    qpdf(&plain);
    let p = edit::open(Arc::new(Bytes::open(&plain).unwrap()), None, Some(&plain)).unwrap();
    // No crop left; the UserUnit page still needs the writer (print systems ignore UserUnit).
    assert_eq!(print::needs_rewrite(&p), Some("UserUnit"));
    assert_eq!(Document::open(&plain).unwrap().page_size(1).unwrap().w, 300.0);
}

#[test]
fn resizing_never_touches_the_content_streams() {
    let mut d = open(&pages());
    d.apply(Op::Resize { pages: vec![0, 1, 2], size: [612.0, 792.0], fit: Fit::Scale }).unwrap();
    let bytes = d.to_bytes(&SaveOptions::default()).unwrap();
    // The original streams are there as they were stored, wrapped by two new ones per page.
    for s in ["1 0 0 rg 0 0 100 50 re f 0 0 1 rg 300 250 100 50 re f 0 g 150 100 100 100 re f", "0 0.6 0 rg 20 20 260 360 re f"] {
        assert!(bytes.windows(s.len()).any(|w| w == s.as_bytes()), "{s}");
    }
}

/// PDFium draws our cropped and resized pages as we do (`READER_PDFIUM_LIB`).
#[test]
fn pdfium_agrees() {
    use pdfium_render::prelude::*;
    let Some(lib) = std::env::var_os("READER_PDFIUM_LIB") else {
        eprintln!("READER_PDFIUM_LIB not set: skipping the PDFium check");
        return;
    };
    let pdfium = Pdfium::new(Pdfium::bind_to_library(lib).expect("load PDFium"));
    let mut d = open(&pages());
    d.apply(Op::Crop { boxes: vec![(0, [40.0, 60.0, 240.0, 330.0])] }).unwrap();
    d.apply(Op::Resize { pages: vec![1], size: [595.28, 841.89], fit: Fit::Scale }).unwrap();
    d.apply(Op::Resize { pages: vec![2], size: [612.0, 792.0], fit: Fit::Centre }).unwrap();
    let bytes = d.to_bytes(&SaveOptions::default()).unwrap();
    let ours = Document::from_bytes(bytes.clone(), None).unwrap();
    let theirs = pdfium.load_pdf_from_byte_vec(bytes, None).unwrap();
    for i in 0..3 {
        let a = render(&ours, i, 1.0);
        let page = theirs.pages().get(i as i32).unwrap();
        // The same pixel grid as ours, so the page's shape (crop, new size) must agree too.
        assert!(((page.width().value as f64) - a.width as f64).abs() < 1.0 && ((page.height().value as f64) - a.height as f64).abs() < 1.0, "page {} size", i + 1);
        let cfg = PdfRenderConfig::new().set_target_size(a.width as i32, a.height as i32).render_form_data(true).render_annotations(true);
        let b = Bitmap { data: page.render_with_config(&cfg).unwrap().as_rgba_bytes(), ..a.clone() };
        let x = differ(&a, &b);
        assert!(x < 0.01, "page {}: PDFium differs on {x}", i + 1);
        let _ = px(&a, 0, 0);
    }
}
