//! Adding images to pages: drawn upright where they're put (also on turned pages), found again
//! in the saved file, moved, resized, removed, undone; JPEG kept as it is, PNG transparency kept.

use reader_core::{CancelToken, Document, RenderRequest};
use reader_ops::Bytes;
use reader_ops::edit::picture::{self, ImageData};
use reader_ops::edit::{self, EditDoc, Op, SaveOptions};
use std::sync::Arc;

/// Two 300 x 400 white pages, the second turned 90 degrees.
fn doc() -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 300 400] >>",
        "<< /Type /Page /Parent 2 0 R /Contents 5 0 R >>",
        "<< /Type /Page /Parent 2 0 R /Contents 5 0 R /Rotate 90 >>",
        "<< /Length 0 >>\nstream\n\nendstream",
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

fn open(b: &[u8]) -> EditDoc {
    edit::open(Arc::new(Bytes::Owned(b.to_vec())), None, None).unwrap()
}

/// 40 x 20 pixels: the top half red, the bottom half blue; the right quarter transparent.
fn png() -> Vec<u8> {
    let (w, h) = (40u32, 20u32);
    let mut px = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let c = if y < h / 2 { [230, 20, 20] } else { [20, 20, 230] };
            px.extend_from_slice(&[c[0], c[1], c[2], if x >= 30 { 0 } else { 255 }]);
        }
    }
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().unwrap().write_image_data(&px).unwrap();
    out
}

fn image(name: &str, bytes: Vec<u8>) -> ImageData {
    ImageData { name: name.into(), bytes: Arc::new(bytes) }
}

/// The colour of page `p` at page-space point (x, y), at scale 1.
fn at(doc: &Document, p: usize, x: f64, y: f64) -> [u8; 3] {
    let b = doc.render(&RenderRequest::page(p, 1.0), &CancelToken::new()).unwrap();
    let i = ((y as u32 * b.width + x as u32) * 4) as usize;
    [b.data[i], b.data[i + 1], b.data[i + 2]]
}

fn red(c: [u8; 3]) -> bool {
    c[0] > 180 && c[2] < 80
}
fn blue(c: [u8; 3]) -> bool {
    c[2] > 180 && c[0] < 80
}
fn white(c: [u8; 3]) -> bool {
    c.iter().all(|v| *v > 240)
}

#[test]
fn placed_upright_on_plain_and_turned_pages_and_found_again() {
    let base = doc();
    let mut d = open(&base);
    // Page space is the page as shown: the turned page is 400 wide, 300 tall.
    let (r0, r1) = ([20.0, 30.0, 180.0, 110.0], [200.0, 40.0, 360.0, 120.0]);
    d.apply(Op::AddImage { page: 0, rect: r0, image: image("a.png", png()), id: "one".into() }).unwrap();
    d.apply(Op::AddImage { page: 1, rect: r1, image: image("a.png", png()), id: "two".into() }).unwrap();
    let saved = d.to_bytes(&SaveOptions::default()).unwrap();
    assert!(saved.starts_with(&base), "an incremental update");
    let doc = Document::from_bytes(saved.clone(), None).unwrap();
    for (p, r) in [(0, r0), (1, r1)] {
        let (x, w, top, bottom) = (r[0] + (r[2] - r[0]) * 0.3, r[2] - r[0], r[1] + 10.0, r[3] - 10.0);
        assert!(red(at(&doc, p, x, top)) && blue(at(&doc, p, x, bottom)), "page {p}: not upright");
        // The transparent quarter shows the page.
        assert!(white(at(&doc, p, r[0] + w * 0.9, top)), "page {p}: transparency lost");
        assert!(white(at(&doc, p, r[2] + 5.0, top)) && white(at(&doc, p, x, r[3] + 5.0)), "page {p}: drawn outside");
    }
    // Found again from the saved file alone.
    let e = open(&saved);
    for (p, id, r) in [(0, "one", r0), (1, "two", r1)] {
        let got = picture::placed(&e, p).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, id);
        assert!(got[0].rect.iter().zip(r).all(|(a, b)| (a - b).abs() < 0.01), "{:?} != {r:?}", got[0].rect);
    }
}

#[test]
fn moved_resized_removed_and_undone() {
    let mut d = open(&doc());
    d.apply(Op::AddImage { page: 1, rect: [20.0, 20.0, 100.0, 60.0], image: image("a.png", png()), id: "x".into() }).unwrap();
    d.apply(Op::MoveImage { page: 1, id: "x".into(), rect: [150.0, 100.0, 390.0, 220.0] }).unwrap();
    let rect = |d: &EditDoc| picture::placed(d, 1).unwrap().first().map(|p| p.rect.map(|v| v.round()));
    assert_eq!(rect(&d), Some([150.0, 100.0, 390.0, 220.0]));
    let doc = Document::from_bytes(doc(), None).unwrap().with_overlay(d.overlay().unwrap()).unwrap();
    assert!(red(at(&doc, 1, 200.0, 120.0)) && blue(at(&doc, 1, 200.0, 200.0)) && white(at(&doc, 1, 50.0, 40.0)));
    d.apply(Op::RemoveImage { page: 1, id: "x".into() }).unwrap();
    assert_eq!(rect(&d), None);
    let gone = Document::from_bytes(doc_bytes(&d), None).unwrap();
    assert!(white(at(&gone, 1, 200.0, 120.0)));
    d.undo().unwrap();
    assert_eq!(rect(&d), Some([150.0, 100.0, 390.0, 220.0]));
    d.undo().unwrap();
    assert_eq!(rect(&d), Some([20.0, 20.0, 100.0, 60.0]));
    assert!(d.apply(Op::MoveImage { page: 0, id: "x".into(), rect: [0.0, 0.0, 10.0, 10.0] }).is_err());
    assert!(d.apply(Op::AddImage { page: 0, rect: [0.0, 0.0, 10.0, 10.0], image: image("n.txt", b"not an image".to_vec()), id: "y".into() }).is_err());
}

fn doc_bytes(d: &EditDoc) -> Vec<u8> {
    d.to_bytes(&SaveOptions::default()).unwrap()
}

/// A JPEG goes in as it is; its natural size follows its recorded resolution.
#[test]
fn jpeg_kept_as_it_is() {
    let mut jpg = Vec::new();
    let px: Vec<u8> = (0..64 * 32).flat_map(|i| if i % 64 < 32 { [200u8, 30, 30] } else { [30, 30, 200] }).collect();
    jpeg_encoder::Encoder::new(&mut jpg, 90).encode(&px, 64, 32, jpeg_encoder::ColorType::Rgb).unwrap();
    assert_eq!(picture::natural_size("a.jpg", &jpg).unwrap(), [48.0, 24.0]);
    let mut d = open(&doc());
    d.apply(Op::AddImage { page: 0, rect: [10.0, 10.0, 138.0, 74.0], image: image("a.jpg", jpg.clone()), id: "j".into() }).unwrap();
    let out = doc_bytes(&d);
    assert!(out.windows(jpg.len()).any(|w| w == jpg.as_slice()), "the JPEG was re-encoded");
}
