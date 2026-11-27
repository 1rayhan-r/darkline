//! Pages from images: inserted into a document's own page tree (images dropped in the sidebar;
//! an incremental update), or a new document (`from-images`, images dropped on an empty
//! window). JPEG kept byte for byte, PNG with its alpha, pages in the order given and sized to
//! the image.

use reader_core::{CancelToken, Document, RenderRequest};
use reader_ops::Bytes;
use reader_ops::edit::picture::ImageData;
use reader_ops::edit::{self, EditDoc, ImageInput, Op, PageSize, SaveOptions, natural_page};
use std::path::Path;
use std::sync::Arc;

/// Two 300 x 400 pages, white then black; the tree sets /Rotate 90, which the second page
/// overrides with 0 and the first inherits.
fn doc() -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 300 400] /Rotate 90 /Resources << >> >>",
        "<< /Type /Page /Parent 2 0 R /Contents 5 0 R >>",
        "<< /Type /Page /Parent 2 0 R /Contents 6 0 R /Rotate 0 >>",
        "<< /Length 0 >>\nstream\n\nendstream",
        "<< /Length 20 >>\nstream\n0 g 0 0 300 400 re f\nendstream",
    ];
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

/// 128 x 64 pixels of green, no recorded resolution: a 128 x 64 point page.
fn jpeg() -> Vec<u8> {
    let px: Vec<u8> = (0..128 * 64).flat_map(|_| [20u8, 200, 20]).collect();
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 90).encode(&px, 128, 64, jpeg_encoder::ColorType::Rgb).unwrap();
    out
}

/// 200 x 100 pixels at 144 dpi (a 100 x 50 point page): red, the right quarter transparent.
fn png() -> Vec<u8> {
    let (w, h) = (200u32, 100u32);
    let px: Vec<u8> = (0..h).flat_map(|_| (0..w).flat_map(|x| [230u8, 20, 20, if x >= 150 { 0 } else { 255 }])).collect();
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.set_pixel_dims(Some(png::PixelDimensions { xppu: 5669, yppu: 5669, unit: png::Unit::Meter }));
    e.write_header().unwrap().write_image_data(&px).unwrap();
    out
}

fn images() -> Vec<ImageData> {
    vec![ImageData { name: "a.jpg".into(), bytes: Arc::new(jpeg()) }, ImageData { name: "b.png".into(), bytes: Arc::new(png()) }]
}

/// The colour of page `p` at page-space point (x, y), at scale 1.
fn at(doc: &Document, p: usize, x: f64, y: f64) -> [u8; 3] {
    let b = doc.render(&RenderRequest::page(p, 1.0), &CancelToken::new()).unwrap();
    let i = ((y as u32 * b.width + x as u32) * 4) as usize;
    [b.data[i], b.data[i + 1], b.data[i + 2]]
}

fn sizes(doc: &Document) -> Vec<(f32, f32)> {
    (0..doc.page_count()).map(|p| doc.page_size(p).map(|s| (s.w.round(), s.h.round())).unwrap()).collect()
}

/// `qpdf --check` passes, where qpdf is installed.
fn qpdf_ok(path: &Path) {
    match std::process::Command::new("qpdf").arg("--check").arg(path).output() {
        Ok(o) => assert!(o.status.success(), "qpdf --check: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)),
        Err(_) => eprintln!("qpdf not installed: skipped"),
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn inserted_between_pages_in_order_sized_kept_and_saved_incrementally() {
    let dir = std::env::temp_dir().join(format!("image-pages-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("doc.pdf");
    let base = doc();
    std::fs::write(&path, &base).unwrap();
    let mut d = edit::open(Arc::new(Bytes::Owned(base.clone())), None, Some(&path)).unwrap();
    assert!(d.can_insert_pages_in_place());
    d.apply(Op::InsertImages { at: 1, images: images() }).unwrap();
    assert_eq!(d.page_count(), 4);
    assert_eq!(d.history().len(), 1, "one edit");

    // What the viewer shows (the overlay over the file) has the new pages too.
    let shown = Document::from_bytes(base.clone(), None).unwrap().with_overlay(d.overlay().unwrap()).unwrap();
    assert_eq!(sizes(&shown), [(400.0, 300.0), (128.0, 64.0), (100.0, 50.0), (300.0, 400.0)]);

    let r = d.save(&path, true, &SaveOptions::default()).unwrap();
    assert_eq!(r.mode, "incremental", "{}", r.reason);
    let saved = std::fs::read(&path).unwrap();
    assert_eq!(&saved[..base.len()], base.as_slice(), "the original bytes are kept (an update appended)");
    qpdf_ok(&path);
    assert!(contains(&saved, &jpeg()), "the JPEG went in byte for byte");
    assert!(contains(&saved, b"/SMask"), "the PNG keeps its alpha");

    let out = Document::open(&path).unwrap();
    // Page sizes: the image pages don't inherit the tree's /Rotate 90; the others are unchanged.
    assert_eq!(sizes(&out), [(400.0, 300.0), (128.0, 64.0), (100.0, 50.0), (300.0, 400.0)]);
    // Order and content: green, then red with its transparent quarter white, then black.
    let c = at(&out, 1, 64.0, 32.0);
    assert!(c[1] > 150 && c[0] < 80, "page 2 is the JPEG: {c:?}");
    let c = at(&out, 2, 30.0, 25.0);
    assert!(c[0] > 180 && c[1] < 80, "page 3 is the PNG: {c:?}");
    assert!(at(&out, 2, 90.0, 25.0).iter().all(|v| *v > 240), "the PNG's transparent part shows the white page");
    assert!(at(&out, 3, 150.0, 200.0).iter().all(|v| *v < 20), "the original second page follows");

    // Undo and redo.
    d.undo().unwrap();
    assert_eq!(d.page_count(), 2);
    d.redo().unwrap();
    assert_eq!(d.page_count(), 4);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn later_page_edits_keep_the_inserted_pages() {
    let base = doc();
    let mut d = edit::open(Arc::new(Bytes::Owned(base)), None, None).unwrap();
    d.apply(Op::InsertImages { at: 99, images: images() }).unwrap();
    assert_eq!(d.page_count(), 4, "past the end appends");
    // Delete the first page, move the PNG page first.
    let p = d.picks();
    d.apply(Op::SetPages { picks: vec![p[3], p[1], p[2]], options: Default::default() }).unwrap();
    assert!(!d.can_insert_pages_in_place(), "the page list changed: inserting goes through new sources");
    let out = Document::from_bytes(d.to_bytes(&SaveOptions::default()).unwrap(), None).unwrap();
    assert_eq!(sizes(&out), [(100.0, 50.0), (300.0, 400.0), (128.0, 64.0)]);
}

#[test]
fn a_new_document_from_images() {
    let inputs: Vec<ImageInput> = images().into_iter().map(|i| ImageInput { name: i.name, bytes: (*i.bytes).clone() }).collect();
    let d: EditDoc = edit::images_to_pdf(&inputs, PageSize::Natural).unwrap();
    let bytes = d.to_bytes(&SaveOptions::default()).unwrap();
    assert!(contains(&bytes, &jpeg()), "the JPEG went in byte for byte");
    assert!(contains(&bytes, b"/SMask"));
    let out = Document::from_bytes(bytes.clone(), None).unwrap();
    assert_eq!(sizes(&out), [(128.0, 64.0), (100.0, 50.0)]);
    let path = std::env::temp_dir().join(format!("from-images-{}.pdf", std::process::id()));
    std::fs::write(&path, &bytes).unwrap();
    qpdf_ok(&path);
    std::fs::remove_file(&path).ok();
}

#[test]
fn page_sizes_follow_the_resolution_within_bounds() {
    assert_eq!(natural_page(300, 150, Some(150.0)), (144.0, 72.0));
    assert_eq!(natural_page(300, 150, None), (300.0, 150.0), "72 dpi without a recorded one");
    // An icon grows to an inch on its long side; a huge scan shrinks to 200 inches.
    assert_eq!(natural_page(16, 8, None), (72.0, 36.0));
    assert_eq!(natural_page(40_000, 20_000, Some(72.0)), (14_400.0, 7_200.0));
    // A sliver keeps a few points; a nonsense resolution is ignored.
    assert_eq!(natural_page(20_000, 1, None).1, 3.0);
    assert_eq!(natural_page(300, 150, Some(0.0)), (300.0, 150.0));
}
