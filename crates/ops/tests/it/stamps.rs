//! Stamps as annotations: a standard stamp drawn as outlines in a full appearance, so any reader
//! shows and prints it; turned about its centre; words of one's own filled in when placed (long
//! words widen the box, other scripts shaped); image stamps keeping their transparency; and the
//! library kept, exported and imported (hostile files refused).

use super::common::Tmp;
use reader_core::{CancelToken, Document, RenderRequest};
use reader_ops::Bytes;
use reader_ops::edit::stamps::{self, Border, Design, Fill, Library, Look, Standard};
use reader_ops::edit::{self, EditDoc, Op, SaveOptions};
use reader_ops::pdf::Obj;
use std::sync::Arc;

/// One blank 300 x 400 page.
fn page() -> Vec<u8> {
    let objs = ["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 300 400] >>", "<< /Type /Page /Parent 2 0 R >>"];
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

fn shown(d: &EditDoc) -> Document {
    Document::from_bytes(d.to_bytes(&SaveOptions::default()).unwrap(), None).unwrap()
}

fn fill() -> Fill {
    Fill { word: "Approved".into(), name: "Ada Lovelace".into(), date: "1 Dec 2026".into(), page: 1, pages: 1 }
}

fn approved() -> Look {
    stamps::resolve(&Design::Standard(Standard::Approved), &fill())
}

fn add(d: &mut EditDoc, look: Look, angle: f64) {
    d.apply(Op::AddStamp { page: 0, center: [150.0, 200.0], width: 120.0, angle, look, author: "Ada Lovelace".into(), id: "reader-0011223344556677".into(), date: "D:20261201120000Z".into() }).unwrap();
}

/// Pixels of page 0 (1x) close to `rgb`: inside page-space box `b`, and outside it.
fn pixels(doc: &Document, rgb: [f32; 3], b: [u32; 4]) -> (usize, usize) {
    let bm = doc.render(&RenderRequest::page(0, 1.0), &CancelToken::new()).unwrap();
    let target = rgb.map(|c| c * 255.0);
    let (mut inside, mut outside) = (0, 0);
    for y in 0..bm.height {
        for x in 0..bm.width {
            let i = ((y * bm.width + x) * 4) as usize;
            let d: f32 = (0..3).map(|k| (bm.data[i + k] as f32 - target[k]).abs()).sum();
            if d < 90.0 {
                if x >= b[0] && x < b[2] && y >= b[1] && y < b[3] { inside += 1 } else { outside += 1 }
            }
        }
    }
    (inside, outside)
}

#[test]
fn a_standard_stamp_is_drawn_for_every_reader() {
    let look = approved();
    assert_eq!(look.words(), "Approved, Ada Lovelace · 1 Dec 2026");
    let mut d = open(&page());
    add(&mut d, look, 0.0);
    let doc = shown(&d);
    let list = doc.annots(0);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].subtype, "Stamp");
    // Its words are its subject, as Acrobat keeps a stamp's, for screen readers: no /Contents,
    // which Acrobat takes for a note on it (a marker beside it), and not a comment here.
    assert_eq!((list[0].contents.as_deref(), list[0].listed()), (None, false));
    assert_eq!(stamps::words_of(&d, edit::annots::at(&d, 0, 0).unwrap()), "Approved, Ada Lovelace · 1 Dec 2026");
    {
        let dict = d.get_dict(edit::annots::at(&d, 0, 0).unwrap()).unwrap();
        assert!(dict.get(b"Contents").is_none());
        assert!(matches!(dict.get(b"Subj"), Some(Obj::Str(_))));
        assert_eq!(dict.name(b"IT"), Some(b"Stamp".as_slice()));
    }
    // One placed before, its words in /Contents, is still read by them.
    let a = edit::annots::at(&d, 0, 0).unwrap();
    let mut old = d.get_dict(a).unwrap().clone();
    let subj = old.remove(b"Subj").unwrap();
    old.set("Contents", subj);
    d.set(a, Obj::Dict(old));
    assert_eq!(stamps::words_of(&d, a), "Approved, Ada Lovelace · 1 Dec 2026");
    assert_eq!(shown(&d).annots(0)[0].contents, None);
    assert_eq!(list[0].author.as_deref(), Some("Ada Lovelace"));
    // Readers know it by its standard name; it prints; its appearance is a form of its own.
    let a = edit::annots::at(&d, 0, 0).unwrap();
    let dict = d.get_dict(a).unwrap();
    assert_eq!(dict.name(b"Name"), Some(b"Approved".as_slice()));
    assert!(matches!(dict.get(b"F"), Some(Obj::Int(4))));
    assert!(stamps::placed(&d, a).is_some());
    // Drawn green, centred where it was put (y 200 from the top), nowhere else.
    let r = list[0].rect;
    assert!((r[0] + r[2] - 300.0).abs() < 1.0 && (r[1] + r[3] - 400.0).abs() < 1.0, "{r:?}");
    assert!(((r[2] - r[0]) - 120.0).abs() < 0.5, "{r:?}");
    let (inside, outside) = pixels(&doc, stamps::GREEN, [85, 170, 215, 230]);
    assert!(inside > 300 && outside == 0, "inside {inside}, outside {outside}");
}

#[test]
fn a_stamp_turns_about_its_centre() {
    let mut d = open(&page());
    add(&mut d, approved(), 0.0);
    let a = edit::annots::at(&d, 0, 0).unwrap();
    let rect = |d: &EditDoc| edit::annots::list(d, 0).unwrap()[0].rect;
    let r0 = rect(&d);
    d.apply(Op::TurnStamp { page: 0, annot: a, angle: 90.0, date: "D:20261201".into() }).unwrap();
    let r1 = rect(&d);
    let (w0, h0, w1, h1) = (r0[2] - r0[0], r0[3] - r0[1], r1[2] - r1[0], r1[3] - r1[1]);
    assert!((w1 - h0).abs() < 0.5 && (h1 - w0).abs() < 0.5, "{r0:?} {r1:?}");
    assert!(((r1[0] + r1[2]) - (r0[0] + r0[2])).abs() < 0.5 && ((r1[1] + r1[3]) - (r0[1] + r0[3])).abs() < 0.5);
    assert_eq!(stamps::placed(&d, a).unwrap().angle, 90.0);
    // Drawn standing up: green in a tall box around the centre.
    let (inside, outside) = pixels(&shown(&d), stamps::GREEN, [115, 135, 185, 265]);
    assert!(inside > 300 && outside == 0, "inside {inside}, outside {outside}");
    // 15 degrees: a box a little larger both ways; undone, as it was.
    d.apply(Op::TurnStamp { page: 0, annot: a, angle: 15.0, date: "D:20261201".into() }).unwrap();
    let r2 = rect(&d);
    assert!(r2[2] - r2[0] > h0 && r2[3] - r2[1] > h0);
    d.undo().unwrap();
    d.undo().unwrap();
    assert_eq!(rect(&d), r0);
}

#[test]
fn opacity_draws_a_stamp_lighter_and_undoes() {
    let mut d = open(&page());
    add(&mut d, approved(), 0.0);
    let a = edit::annots::at(&d, 0, 0).unwrap();
    let box_ = [60, 160, 240, 240];
    let (solid, _) = pixels(&shown(&d), stamps::GREEN, box_);
    d.apply(Op::StampOpacity { page: 0, annot: a, opacity: 0.3, date: "D:20261201".into() }).unwrap();
    assert_eq!(stamps::placed(&d, a).unwrap().opacity, 0.3);
    let (faint, _) = pixels(&shown(&d), stamps::GREEN, box_);
    assert!(solid > 300 && faint < solid / 10, "solid {solid}, faint {faint}");
    // Again: the same graphics state set anew, not stacked.
    d.apply(Op::StampOpacity { page: 0, annot: a, opacity: 1.0, date: "D:20261201".into() }).unwrap();
    assert_eq!(pixels(&shown(&d), stamps::GREEN, box_).0, solid);
    d.undo().unwrap();
    d.undo().unwrap();
    assert_eq!(stamps::placed(&d, a).unwrap().opacity, 1.0);
    assert!(d.apply(Op::StampOpacity { page: 0, annot: a, opacity: 0.0, date: "D:20261201".into() }).is_err());
}

#[test]
fn words_of_ones_own_fill_their_fields() {
    let design = Design::Words { text: "Paid {date}\nPage {page} of {pages}".into(), color: stamps::RED, border: Border::Double };
    let f = Fill { date: "1. Dez. 2026".into(), page: 2, pages: 5, ..fill() };
    let look = stamps::resolve(&design, &f);
    match &look {
        Look::Text { lines, border, .. } => {
            assert_eq!(lines, &["Paid 1. Dez. 2026", "Page 2 of 5"]);
            assert_eq!(*border, Border::Double);
        }
        _ => panic!("words"),
    }
    let mut d = open(&page());
    add(&mut d, look, 0.0);
    let (inside, _) = pixels(&shown(&d), stamps::RED, [80, 160, 220, 240]);
    assert!(inside > 200, "{inside}");
    // Longer words, a wider box.
    let word = |w: &str| stamps::draw(&stamps::resolve(&Design::Standard(Standard::Final), &Fill { word: w.into(), ..fill() })).unwrap().size[0];
    assert!(word("Genehmigt") > word("Final"));
    // Arabic, shaped, where the system has a font for it.
    match stamps::draw(&stamps::resolve(&Design::Standard(Standard::Approved), &Fill { word: "معتمد".into(), ..fill() })) {
        Ok(dr) => assert!(dr.size[0] > 40.0),
        Err(e) => assert!(e.to_string().contains("no font"), "{e}"),
    }
}

/// A 40 x 20 PNG: its left half opaque red, its right half transparent.
fn half_red() -> Vec<u8> {
    let mut px = vec![0u8; 40 * 20 * 4];
    for y in 0..20 {
        for x in 0..20 {
            px[(y * 40 + x) * 4..(y * 40 + x) * 4 + 4].copy_from_slice(&[220, 30, 30, 255]);
        }
    }
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, 40, 20);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(&px).unwrap();
    }
    out
}

#[test]
fn image_stamps_keep_their_transparency() {
    let Design::Image { png, .. } = stamps::image_design("logo.png", &half_red(), false, 1.0).unwrap() else { panic!("image") };
    // Cropped to the red half, its own transparency kept.
    let (w, h) = (u32::from_be_bytes(png[16..20].try_into().unwrap()), u32::from_be_bytes(png[20..24].try_into().unwrap()));
    assert!(w <= 24 && h == 20, "{w} x {h}");
    let mut d = open(&page());
    add(&mut d, Look::Image { png: png.clone(), opacity: 1.0, label: "Seal".into() }, 0.0);
    // Its label its subject, its intent an image stamp's.
    let a = edit::annots::at(&d, 0, 0).unwrap();
    assert_eq!(stamps::words_of(&d, a), "Seal");
    assert_eq!(d.get_dict(a).unwrap().name(b"IT"), Some(b"StampImage".as_slice()));
    let doc = shown(&d);
    let (red, _) = pixels(&doc, [220.0 / 255.0, 30.0 / 255.0, 30.0 / 255.0], [80, 120, 220, 280]);
    assert!(red > 1000, "{red}");
    // At half opacity, pink, not red.
    let mut d = open(&page());
    add(&mut d, Look::Image { png, opacity: 0.5, label: String::new() }, 0.0);
    let doc = shown(&d);
    assert_eq!(pixels(&doc, [220.0 / 255.0, 30.0 / 255.0, 30.0 / 255.0], [0, 0, 300, 400]).0, 0);
    assert!(pixels(&doc, [238.0 / 255.0, 143.0 / 255.0, 143.0 / 255.0], [80, 120, 220, 280]).0 > 1000);
    // Not an image: refused.
    assert!(stamps::image_design("x.png", b"not an image", false, 1.0).is_err());
}

#[test]
fn paper_comes_out_of_a_photo() {
    // Dark ink on light grey paper: the paper goes transparent, the ink stays.
    let (w, h) = (120u32, 60u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let ink = (20..100).contains(&x) && (25..35).contains(&y);
            let v = if ink { 30 } else { 225 };
            px[((y * w + x) * 4) as usize..((y * w + x) * 4 + 4) as usize].copy_from_slice(&[v, v, v, 255]);
        }
    }
    let mut src = Vec::new();
    {
        let mut e = png::Encoder::new(&mut src, w, h);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(&px).unwrap();
    }
    let Design::Image { png, .. } = stamps::image_design("seal.png", &src, true, 1.0).unwrap() else { panic!("image") };
    let mut dec = png::Decoder::new(std::io::Cursor::new(&png));
    dec.set_transformations(png::Transformations::EXPAND);
    let mut r = dec.read_info().unwrap();
    let mut buf = vec![0; r.output_buffer_size().unwrap()];
    let info = r.next_frame(&mut buf).unwrap();
    let alpha: Vec<u8> = buf[..info.buffer_size()].chunks(4).map(|c| c[3]).collect();
    assert!(alpha.iter().filter(|a| **a > 200).count() > 400, "the ink stays");
    assert!(alpha[0] == 0, "the paper goes");
}

#[test]
fn the_library_keeps_exports_and_imports() {
    let tmp = Tmp::new("stamps-library");
    let dir = tmp.path("mine");
    let mut lib = Library::open(&dir);
    assert!(lib.stamps.is_empty());
    lib.set_name("Ada Lovelace").unwrap();
    let paid = lib.add("Paid", Design::Words { text: "Paid {date}".into(), color: stamps::GREEN, border: Border::Box }).unwrap();
    let seal_design = stamps::image_design("logo.png", &half_red(), false, 0.8).unwrap();
    let seal = lib.add("Seal", seal_design.clone()).unwrap();
    assert!(lib.add("Empty", Design::Words { text: "  ".into(), color: stamps::GREEN, border: Border::Box }).is_err());
    // Kept: reopened, the same.
    let again = Library::open(&dir);
    assert_eq!(again.name, "Ada Lovelace");
    assert_eq!(again.stamps.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(), ["Paid", "Seal"]);
    assert_eq!(again.get(&seal).unwrap().design, seal_design);
    // Exported and imported elsewhere; imported again, nothing new.
    let file = tmp.path("mine.stamps");
    again.export(&file).unwrap();
    let mut other = Library::open(&tmp.path("other"));
    assert_eq!(other.import(&file).unwrap(), 2);
    assert_eq!(other.import(&file).unwrap(), 0);
    assert_eq!(other.stamps[1].design, seal_design);
    // Removed: gone, and its picture with it.
    let mut lib = Library::open(&dir);
    lib.remove(&seal).unwrap();
    assert!(!dir.join(format!("{seal}.png")).exists());
    assert_eq!(Library::open(&dir).stamps.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), [paid.as_str()]);
    // Hostile files: refused or skipped, never a panic.
    let bad = tmp.path("bad.stamps");
    std::fs::write(&bad, b"not json").unwrap();
    assert!(other.import(&bad).is_err());
    std::fs::write(&bad, br#"{"reader-stamps":1,"stamps":[{"label":"x","design":{"Image":{"opacity":1.0}},"png":"bm90IGEgcG5n"}]}"#).unwrap();
    assert_eq!(other.import(&bad).unwrap(), 0);
    std::fs::write(&bad, br#"{"reader-stamps":9,"stamps":[]}"#).unwrap();
    assert!(other.import(&bad).is_err());
    // A list naming a file outside the folder: that stamp isn't read.
    std::fs::write(dir.join("stamps.json"), br#"{"name":"","stamps":[{"id":"../../etc/passwd","label":"x","design":{"Image":{"opacity":1.0}}}]}"#).unwrap();
    assert!(Library::open(&dir).stamps.is_empty());
}

#[test]
fn a_looks_picture_is_transparent_around_it() {
    let (w, h, px) = stamps::render(&approved(), 64).unwrap();
    assert!(w > h && h >= 60);
    assert_eq!(px[3], 0, "transparent in the corner");
    assert!(px.chunks(4).filter(|c| c[3] > 200).count() > 500);
}
