//! Redaction through the shared engine: images found under areas (on pages turned since), painted
//! again without undoing an earlier redaction, and the text under areas proven gone.

use reader_core::{CancelToken, Document, RenderRequest};
use reader_ops::Bytes;
use reader_ops::edit::{self, EditDoc, Op, SaveOptions, redact};
use std::sync::Arc;

/// A 200 x 200 page: a 4 x 4 white image over the whole page, then "SECRET" and "public" in
/// Helvetica.
fn doc() -> Vec<u8> {
    let img: Vec<u8> = vec![255; 4 * 4 * 3];
    let text = "BT /F1 20 Tf 20 150 Td (SECRET) Tj 0 -100 Td (public) Tj ET";
    let content = format!("q 200 0 0 200 0 0 cm /Im1 Do Q {text}");
    let mut objs: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Resources << /XObject << /Im1 5 0 R >> /Font << /F1 6 0 R >> >> >>".to_vec(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()).into_bytes(),
    ];
    let mut im = format!("<< /Type /XObject /Subtype /Image /Width 4 /Height 4 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Length {} >>\nstream\n", img.len()).into_bytes();
    im.extend_from_slice(&img);
    im.extend_from_slice(b"\nendstream");
    objs.push(im);
    objs.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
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

fn apply(d: &mut EditDoc, areas: Vec<(usize, Vec<[f64; 4]>)>) {
    let images = redact::images_under(d, &areas).unwrap();
    assert_eq!(images.len(), 1, "the page image is under the area");
    d.apply(Op::Redact { areas, images, fill: None, terms: vec![], remove_hidden: false }).unwrap();
}

/// The saved page's pixel at a page point (1 px per point), with no boxes drawn (fill none).
fn pixel(bytes: Vec<u8>, x: u32, y: u32) -> [u8; 3] {
    let doc = Document::from_bytes(bytes, None).unwrap();
    let b = doc.render(&RenderRequest { annotations: false, ..RenderRequest::page(0, 1.0) }, &CancelToken::new()).unwrap();
    let i = ((y * b.width + x) * 4) as usize;
    [b.data[i], b.data[i + 1], b.data[i + 2]]
}

#[test]
fn a_second_redaction_keeps_the_first_ones_pixels() {
    let base = doc();
    let mut d = open(&base);
    apply(&mut d, vec![(0, vec![[0.0, 0.0, 100.0, 100.0]])]);
    apply(&mut d, vec![(0, vec![[100.0, 100.0, 200.0, 200.0]])]);
    let out = d.to_bytes(&SaveOptions::default()).unwrap();
    assert_eq!(pixel(out.clone(), 25, 25), [0, 0, 0], "the first area stays painted");
    assert_eq!(pixel(out.clone(), 175, 175), [0, 0, 0]);
    assert_eq!(pixel(out, 175, 25), [255, 255, 255]);
}

#[test]
fn images_are_found_on_pages_turned_since() {
    let mut d = open(&doc());
    d.apply(Op::Rotate { pages: vec![0], degrees: 90, absolute: false }).unwrap();
    // Turned 90 degrees clockwise: the image's top-left pixel is now at the page's top right.
    let images = redact::images_under(&d, &[(0, vec![[150.0, 0.0, 200.0, 50.0]])]).unwrap();
    assert_eq!(images.len(), 1);
    let tl = images[0].quad[0];
    assert!((tl[0] - 200.0).abs() < 0.01 && tl[1].abs() < 0.01, "{:?}", images[0].quad);
}

#[test]
fn the_text_under_an_area_is_gone() {
    let base = doc();
    let mut d = open(&base);
    let original = Document::from_bytes(base, None).unwrap();
    let tp = original.text_page(0).unwrap();
    let secret = tp.find("SECRET", Default::default());
    let area: Vec<[f64; 4]> = tp.range_rects(secret[0].start..secret[0].end).iter().map(|r| [r.x0 as f64 - 0.5, r.y0 as f64 - 0.5, r.x1 as f64 + 0.5, r.y1 as f64 + 0.5]).collect();
    let areas = vec![(0, area)];
    assert_eq!(redact::leftover(&original, &areas).unwrap(), (6, "SECRET".into()));
    apply(&mut d, areas.clone());
    // On the preview and on the written file.
    let preview = original.with_overlay(d.overlay().unwrap()).unwrap();
    let saved = Document::from_bytes(d.to_bytes(&SaveOptions::default()).unwrap(), None).unwrap();
    for doc in [&preview, &saved] {
        assert_eq!(redact::leftover(doc, &areas).unwrap().0, 0);
        let text = doc.text_page(0).unwrap().text();
        assert!(!text.contains("SECRET") && text.contains("public"), "{text:?}");
    }
}
