//! Markup annotations: written as standard annotations, read back (by the editor and by the
//! inspector the CLI's `annotations` uses), changed, removed, undone, and drawn.

use reader_core::{CancelToken, Document, RenderRequest};
use reader_ops::Bytes;
use reader_ops::edit::annots::{self, Markup, Shape};
use reader_ops::edit::{self, EditDoc, Op, OpResult, SaveOptions};
use reader_ops::inspect::Inspector;
use std::sync::Arc;

/// Two 300 x 400 pages, the second turned 90 degrees.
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

fn m(shape: Shape, color: [f64; 3], contents: Option<&str>) -> Markup {
    let opacity = if matches!(shape, Shape::Highlight(_)) { 0.4 } else { 1.0 };
    Markup { shape, color, opacity, width: 2.0, contents: contents.map(String::from) }
}

fn add(d: &mut EditDoc, page: usize, markup: Markup) -> reader_ops::pdf::Ref {
    let (id, date) = annots::stamp();
    match d.apply(Op::AddMarkup { page, markup, id, date }).unwrap() {
        OpResult::Annot(r) => r,
        other => panic!("{other:?}"),
    }
}

fn kinds() -> Vec<Markup> {
    vec![
        m(Shape::Highlight(vec![[20.0, 30.0, 200.0, 44.0], [20.0, 46.0, 120.0, 60.0]]), [1.0, 0.85, 0.0], Some("look")),
        m(Shape::Underline(vec![[20.0, 80.0, 150.0, 94.0]]), [0.0, 0.4, 1.0], None),
        m(Shape::StrikeOut(vec![[20.0, 110.0, 150.0, 124.0]]), [0.9, 0.1, 0.1], None),
        m(Shape::Note([200.0, 150.0]), [1.0, 0.85, 0.0], Some("A note, with ünïcode")),
        m(Shape::Ink(vec![vec![[30.0, 200.0], [60.0, 220.0], [90.0, 205.0]], vec![[40.0, 240.0]]]), [0.1, 0.1, 0.1], None),
        m(Shape::Square([120.0, 200.0, 220.0, 260.0]), [0.0, 0.6, 0.2], None),
        m(Shape::Arrow([40.0, 300.0], [200.0, 340.0]), [0.6, 0.2, 0.8], Some("this one")),
    ]
}

fn close(a: &Markup, b: &Markup) -> bool {
    let near = |x: f64, y: f64| (x - y).abs() < 0.01;
    let pts = |s: &Shape| -> Vec<f64> {
        match s {
            Shape::Highlight(r) | Shape::Underline(r) | Shape::StrikeOut(r) => r.iter().flatten().copied().collect(),
            Shape::Note(p) => p.to_vec(),
            Shape::Ink(st) => st.iter().flatten().flatten().copied().collect(),
            Shape::Square(r) => r.to_vec(),
            Shape::Arrow(x, y) => x.iter().chain(y).copied().collect(),
        }
    };
    std::mem::discriminant(&a.shape) == std::mem::discriminant(&b.shape)
        && pts(&a.shape).len() == pts(&b.shape).len()
        && pts(&a.shape).iter().zip(pts(&b.shape)).all(|(x, y)| near(*x, y))
        && a.color.iter().zip(b.color).all(|(x, y)| near(*x, y))
        && near(a.opacity, b.opacity)
        && a.contents == b.contents
}

#[test]
fn every_kind_reads_back_on_plain_and_turned_pages() {
    let base = doc();
    let mut d = open(&base);
    for page in [0, 1] {
        for k in kinds() {
            add(&mut d, page, k);
        }
    }
    // Through the edit's overlay, then from the saved file.
    let saved = d.to_bytes(&SaveOptions::default()).unwrap();
    for e in [&d, &open(&saved)] {
        for page in [0, 1] {
            let got = annots::list(e, page).unwrap();
            assert_eq!(got.len(), kinds().len());
            for (g, want) in got.iter().zip(kinds()) {
                let have = g.markup.as_ref().unwrap_or_else(|| panic!("{} not read as markup", g.subtype));
                assert!(close(have, &want), "page {page}: {have:?} != {want:?}");
            }
        }
    }
    // The inspector (the CLI's annotations command) sees standard annotations in page space.
    let ins = Inspector::open(Arc::new(Bytes::Owned(saved)), None).unwrap();
    for page in [0, 1] {
        let a = ins.annotations(page).unwrap();
        let types: Vec<&str> = a.iter().map(|a| a.subtype.as_str()).collect();
        assert_eq!(types, ["Highlight", "Underline", "StrikeOut", "Text", "Ink", "Square", "Line"]);
        assert!(a.iter().all(|a| a.appearance));
        assert_eq!(a[0].contents.as_deref(), Some("look"));
        assert_eq!(a[3].contents.as_deref(), Some("A note, with ünïcode"));
        // Quads: top-left, top-right, bottom-right, bottom-left of the marked lines.
        assert_eq!(a[0].quads[0], [[20.0, 30.0], [200.0, 30.0], [200.0, 44.0], [20.0, 44.0]]);
        assert_eq!(a[1].color.as_deref(), Some([0.0f32, 0.4, 1.0].as_slice()));
    }
}

#[test]
fn edit_delete_undo() {
    let base = doc();
    let mut d = open(&base);
    let r = add(&mut d, 0, m(Shape::Square([10.0, 10.0, 50.0, 50.0]), [1.0, 0.0, 0.0], None));
    let n = add(&mut d, 0, m(Shape::Note([100.0, 100.0]), [1.0, 0.85, 0.0], Some("secret remark")));
    let moved = m(Shape::Square([20.0, 30.0, 90.0, 80.0]), [0.0, 0.0, 1.0], Some("moved"));
    d.apply(Op::EditMarkup { page: 0, annot: r, markup: moved.clone(), date: annots::stamp().1 }).unwrap();
    assert!(close(annots::list(&d, 0).unwrap()[0].markup.as_ref().unwrap(), &moved));
    // An edit appends; a removal rewrites, and the removed note's text is gone from the file.
    let inc = d.to_bytes(&SaveOptions::default()).unwrap();
    assert!(inc.starts_with(&base));
    d.apply(Op::DeleteAnnots { items: vec![(0, n)] }).unwrap();
    assert_eq!(annots::list(&d, 0).unwrap().len(), 1);
    let out = d.to_bytes(&SaveOptions::default()).unwrap();
    assert!(!out.starts_with(&base));
    assert!(!out.windows(13).any(|w| w == b"secret remark"));
    assert_eq!(Inspector::open(Arc::new(Bytes::Owned(out)), None).unwrap().annotations(0).unwrap().len(), 1);
    // Undo brings the note back, with the same object.
    d.undo().unwrap();
    let l = annots::list(&d, 0).unwrap();
    assert_eq!(l.iter().map(|a| a.annot).collect::<Vec<_>>(), [r, n]);
    d.undo().unwrap();
    assert!(close(l[0].markup.as_ref().unwrap(), &moved) && annots::list(&d, 0).unwrap()[0].markup.as_ref().unwrap().color == [1.0, 0.0, 0.0]);
    // Nothing to mark is refused and changes nothing.
    assert!(d.apply(Op::AddMarkup { page: 0, markup: m(Shape::Highlight(vec![]), [1.0; 3], None), id: "x".into(), date: "D:2026".into() }).is_err());
    assert_eq!(annots::list(&d, 0).unwrap().len(), 2);
}

#[test]
fn content_keys_ignore_annotations() {
    let mut d = open(&doc());
    let (pk, ck) = (d.page_keys(), d.content_keys());
    add(&mut d, 1, m(Shape::Square([10.0, 10.0, 50.0, 50.0]), [1.0, 0.0, 0.0], None));
    assert_eq!(d.page_keys()[0], pk[0]);
    assert_ne!(d.page_keys()[1], pk[1]);
    assert_eq!(d.content_keys(), ck);
    d.apply(Op::Rotate { pages: vec![1], degrees: 90, absolute: false }).unwrap();
    assert_ne!(d.content_keys()[1], ck[1]);
}

#[test]
fn previews_draw_the_marks() {
    let base = doc();
    let mut d = open(&base);
    add(&mut d, 0, m(Shape::Highlight(vec![[20.0, 30.0, 200.0, 60.0]]), [1.0, 0.85, 0.0], None));
    add(&mut d, 0, m(Shape::Square([100.0, 200.0, 200.0, 300.0]), [0.0, 0.0, 1.0], None));
    let original = Document::from_bytes(base, None).unwrap();
    let preview = original.with_overlay(d.overlay().unwrap()).unwrap();
    let saved = Document::from_bytes(d.to_bytes(&SaveOptions::default()).unwrap(), None).unwrap();
    for doc in [&preview, &saved] {
        let b = doc.render(&RenderRequest::page(0, 1.0), &CancelToken::new()).unwrap();
        let px = |x: u32, y: u32| {
            let i = ((y * b.width + x) * 4) as usize;
            [b.data[i], b.data[i + 1], b.data[i + 2]]
        };
        // Yellow at 40%, multiplied over white: light yellow; the outline blue; paper elsewhere.
        let h = px(100, 45);
        assert!(h[0] > 240 && h[1] > 220 && h[2] < 200, "highlight {h:?}");
        let s = px(100, 250);
        assert!(s[2] > 150 && s[0] < 100, "outline {s:?}");
        assert_eq!(px(250, 100), [255, 255, 255]);
    }
}
