//! Fill-and-sign signatures: drawn, typed and imported, placed as stamp annotations every
//! reader shows, moved and resized, undone, and drawn where they were put (upright on turned
//! pages, an image's paper transparent).

use reader_core::{CancelToken, Document, RenderRequest};
use reader_ops::Bytes;
use reader_ops::edit::sign::{self, Ink, Signature};
use reader_ops::edit::{self, EditDoc, Op, OpResult, SaveOptions};
use reader_ops::inspect::Inspector;
use std::sync::Arc;

/// Two 300 x 400 pages painted mid grey, the second turned 90 degrees.
fn doc() -> Vec<u8> {
    let content = "0.5 g 0 0 300 400 re f";
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 300 400] >>".into(),
        "<< /Type /Page /Parent 2 0 R /Contents 5 0 R >>".into(),
        "<< /Type /Page /Parent 2 0 R /Contents 5 0 R /Rotate 90 >>".into(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len() + 1),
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

/// A Z with a tail, drawn in a 200 x 60 pad.
fn scribble() -> Signature {
    let strokes = vec![vec![[10.0, 10.0], [90.0, 10.0], [10.0, 50.0], [90.0, 50.0], [150.0, 30.0], [190.0, 40.0]]];
    sign::drawn(&strokes, 3.0, [0.0, 0.0, 0.6]).unwrap()
}

fn place(d: &mut EditDoc, page: usize, rect: [f64; 4], sig: Signature) -> reader_ops::pdf::Ref {
    match d.apply(Op::AddSignature { page, rect, sig, id: "sig-1".into(), date: "D:20261127120000Z".into() }).unwrap() {
        OpResult::Annot(r) => r,
        other => panic!("{other:?}"),
    }
}

/// Pixels of page `p` at scale 1 that aren't the page's grey: their bounding box.
fn ink_box(doc: &Document, p: usize) -> Option<[u32; 4]> {
    let b = doc.render(&RenderRequest::page(p, 1.0), &CancelToken::new()).unwrap();
    let mut bx: Option<[u32; 4]> = None;
    for y in 0..b.height {
        for x in 0..b.width {
            let i = ((y * b.width + x) * 4) as usize;
            if (b.data[i] as i32 - 128).abs() > 40 || (b.data[i + 2] as i32 - 128).abs() > 40 {
                bx = Some(match bx {
                    None => [x, y, x, y],
                    Some(r) => [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)],
                });
            }
        }
    }
    bx
}

#[test]
fn drawn_signatures_go_where_they_are_put_on_plain_and_turned_pages() {
    let base = doc();
    let mut d = open(&base);
    let sig = scribble();
    let aspect = sig.size[0] / sig.size[1];
    // Page space is the page as shown: the turned page is 400 wide.
    let r0 = [40.0, 300.0, 40.0 + 60.0 * aspect as f64, 360.0];
    let r1 = [200.0, 40.0, 200.0 + 60.0 * aspect as f64, 100.0];
    place(&mut d, 0, r0, sig.clone());
    place(&mut d, 1, r1, sig);
    let saved = d.to_bytes(&SaveOptions::default()).unwrap();
    assert!(saved.starts_with(&base), "an incremental update");
    for doc in [&Document::from_bytes(saved.clone(), None).unwrap(), &Document::from_bytes(base.clone(), None).unwrap().with_overlay(d.overlay().unwrap()).unwrap()] {
        for (p, r) in [(0, r0), (1, r1)] {
            let b = ink_box(doc, p).expect("the signature is drawn");
            // Within the rectangle, and filling most of its width (upright: wider than tall).
            assert!(b[0] as f64 >= r[0] - 1.0 && b[2] as f64 <= r[2] + 1.0 && b[1] as f64 >= r[1] - 1.0 && b[3] as f64 <= r[3] + 1.0, "page {p}: ink {b:?} outside {r:?}");
            assert!((b[2] - b[0]) as f64 > (r[2] - r[0]) * 0.8 && b[2] - b[0] > b[3] - b[1], "page {p}: ink {b:?}");
        }
    }
    // Other readers' view: a stamp with an appearance, where it was put.
    let ins = Inspector::open(Arc::new(Bytes::Owned(saved)), None).unwrap();
    for p in [0, 1] {
        let a = ins.annotations(p).unwrap();
        assert_eq!(a.iter().map(|a| a.subtype.as_str()).collect::<Vec<_>>(), ["Stamp"]);
        assert!(a[0].appearance);
        assert_eq!(a[0].contents.as_deref(), Some("Signature"));
    }
}

#[test]
fn moved_resized_and_undone() {
    let mut d = open(&doc());
    let r = place(&mut d, 0, [20.0, 20.0, 120.0, 50.0], scribble());
    d.apply(Op::SetAnnotRect { page: 0, annot: r, rect: [100.0, 200.0, 300.0, 260.0], date: "D:20261127120100Z".into() }).unwrap();
    let rect = |d: &EditDoc| edit::annots::list(d, 0).unwrap()[0].rect.map(|v| v.round());
    assert_eq!(rect(&d), [100.0, 200.0, 300.0, 260.0]);
    let preview = Document::from_bytes(doc(), None).unwrap().with_overlay(d.overlay().unwrap()).unwrap();
    let b = ink_box(&preview, 0).unwrap();
    assert!(b[0] >= 99 && b[1] >= 199 && b[2] - b[0] > 150, "{b:?}");
    d.undo().unwrap();
    assert_eq!(rect(&d), [20.0, 20.0, 120.0, 50.0]);
    d.undo().unwrap();
    assert!(edit::annots::list(&d, 0).unwrap().is_empty());
    assert!(d.apply(Op::SetAnnotRect { page: 0, annot: r, rect: [0.0, 0.0, 10.0, 10.0], date: String::new() }).is_err());
}

fn font() -> Vec<u8> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/desktop/assets/DancingScript.ttf")).unwrap()
}

#[test]
fn typed_signatures_are_outlines() {
    let sig = sign::typed("Ada Lovelace", &font(), [0.0; 3]).unwrap();
    let Ink::Outlines { segs } = &sig.ink else { panic!() };
    assert!(segs.len() > 100 && sig.size[0] > 3.0 * sig.size[1], "{} segments, {:?}", segs.len(), sig.size);
    let (w, h, px) = sign::render(&sig, 60).unwrap();
    assert_eq!(h, 60);
    let dark = px.as_chunks::<4>().0.iter().filter(|c| c[0] < 100).count();
    assert!(dark > (w * h / 30) as usize, "{dark} dark pixels of {}", w * h);
    // No font goes into the file.
    let mut d = open(&doc());
    place(&mut d, 0, [20.0, 20.0, 20.0 + 30.0 * sig.size[0] as f64 / sig.size[1] as f64, 50.0], sig);
    let saved = d.to_bytes(&SaveOptions::default()).unwrap();
    assert!(!saved.windows(5).any(|w| w == b"/Font"));
    assert!(sign::typed("  ", &font(), [0.0; 3]).is_err());
}

/// A signature photographed on off-white paper under uneven light: dark blue strokes on paper
/// shading from (235, 232, 225) to 40 levels darker across the page.
fn photo() -> Vec<u8> {
    let (w, h) = (400u32, 160u32);
    let mut px = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            let on = (y as i32 - 80 - ((x as f32 / 30.0).sin() * 40.0) as i32).abs() < 4 && (40..360).contains(&x);
            let shade = (x * 40 / w) as u8;
            px.extend_from_slice(&if on { [20, 30, 110] } else { [235 - shade, 232 - shade, 225 - shade] });
        }
    }
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().unwrap().write_image_data(&px).unwrap();
    out
}

#[test]
fn imported_images_lose_their_paper() {
    let sig = sign::image("photo.png", &photo()).unwrap();
    // Cropped to the strokes (320 of 400 wide, ~90 of 160 tall, plus a margin).
    let Ink::Image { png } = &sig.ink else { panic!() };
    assert!(!png.is_empty());
    let ratio = sig.size[0] / sig.size[1];
    assert!(ratio > 2.8 && ratio < 4.5, "{:?}", sig.size);
    // Placed over grey: the paper doesn't cover it; the ink shows dark blue.
    let mut d = open(&doc());
    let r = [20.0, 20.0, 20.0 + 60.0 * ratio as f64, 80.0];
    place(&mut d, 0, r, sig);
    let saved = Document::from_bytes(d.to_bytes(&SaveOptions::default()).unwrap(), None).unwrap();
    let b = saved.render(&RenderRequest::page(0, 1.0), &CancelToken::new()).unwrap();
    let px = |x: u32, y: u32| {
        let i = ((y * b.width + x) * 4) as usize;
        [b.data[i], b.data[i + 1], b.data[i + 2]]
    };
    let inside: Vec<[u8; 3]> = (r[1] as u32..r[3] as u32).flat_map(|y| (r[0] as u32..r[2] as u32).map(move |x| (x, y))).map(|(x, y)| px(x, y)).collect();
    let grey = inside.iter().filter(|c| c.iter().all(|&v| (v as i32 - 128).abs() < 12)).count();
    let blue = inside.iter().filter(|c| c[2] > c[0] + 30 && c[0] < 90).count();
    assert!(grey * 2 > inside.len(), "the paper covers the page: {grey} of {} grey", inside.len());
    assert!(blue > 100, "{blue} ink pixels");
    assert!(sign::image("blank.png", &{
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, 10, 10);
        e.set_color(png::ColorType::Rgb);
        e.write_header().unwrap().write_image_data(&[250; 300]).unwrap();
        out
    })
    .is_err());
}
