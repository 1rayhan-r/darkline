//! Edit sessions: operations, undo and redo, incremental and full saves.

use reader_ops::Bytes;
use reader_ops::edit::{self, EditDoc, Op, SaveOptions};
use std::sync::Arc;

/// A two-page PDF written by hand (classic cross-reference table).
fn tiny() -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 200 300] >>",
        "<< /Type /Page /Parent 2 0 R /Contents 5 0 R >>",
        "<< /Type /Page /Parent 2 0 R /Contents 5 0 R /Rotate 90 >>",
        "<< /Length 0 >>\nstream\n\nendstream",
        "<< /Title (Tiny) >>",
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
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R /Info 6 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

fn open(b: Vec<u8>) -> EditDoc {
    edit::open(Arc::new(Bytes::Owned(b)), None, None).unwrap()
}

fn rotation(d: &EditDoc, page: usize) -> i64 {
    edit::PageGeom::of(d, d.page(page).unwrap()).rotate as i64
}

#[test]
fn undo_redo() {
    let mut d = open(tiny());
    d.apply(Op::Rotate { pages: vec![0], degrees: 90, absolute: false }).unwrap();
    d.apply(Op::Rotate { pages: vec![1], degrees: 90, absolute: false }).unwrap();
    assert_eq!((rotation(&d, 0), rotation(&d, 1)), (90, 180));
    d.undo().unwrap();
    assert_eq!((rotation(&d, 0), rotation(&d, 1)), (90, 90));
    d.undo().unwrap();
    assert_eq!((rotation(&d, 0), rotation(&d, 1)), (0, 90));
    assert!(!d.can_undo() && d.can_redo());
    d.redo().unwrap();
    assert_eq!(rotation(&d, 0), 90);
    // A new operation clears what could be redone.
    d.apply(Op::SetMetadata { changes: vec![("title".into(), Some("New".into()))], clear: false, strip_xmp: false }).unwrap();
    assert!(!d.can_redo());
    assert_eq!(edit::get_metadata(&d, false).title.as_deref(), Some("New"));
    d.undo().unwrap();
    assert_eq!(edit::get_metadata(&d, false).title.as_deref(), Some("Tiny"));
    // A failing operation changes nothing and isn't recorded.
    assert!(d.apply(Op::Rotate { pages: vec![7], degrees: 90, absolute: false }).is_err());
    assert_eq!(d.history().len(), 1);
}

#[test]
fn saves_net_changes_once() {
    let base = tiny();
    let mut d = open(base.clone());
    for _ in 0..5 {
        d.apply(Op::Rotate { pages: vec![0], degrees: 90, absolute: false }).unwrap();
    }
    let out = d.to_bytes(&SaveOptions::default()).unwrap();
    // One update section with the final state of the one page changed.
    assert!(out.starts_with(&base));
    let tail = &out[base.len()..];
    assert_eq!(tail.windows(5).filter(|w| w == b"%%EOF").count(), 1);
    assert_eq!(tail.windows(5).filter(|w| w == b" obj\n").count(), 1);
    let r = open(out);
    assert_eq!(rotation(&r, 0), 90 * 5 % 360);
    assert_eq!(rotation(&r, 1), 90);
}

#[test]
fn rewrite_and_pages() {
    let mut d = open(tiny());
    d.apply(Op::SetPages { picks: vec![edit::Pick { source: 0, page: 1, rotate: 0 }, edit::Pick { source: 0, page: 1, rotate: 90 }], options: Default::default() }).unwrap();
    let out = d.to_bytes(&SaveOptions::default()).unwrap();
    let r = reader_core::Document::from_bytes(out.clone(), None).unwrap();
    assert_eq!(r.page_count(), 2);
    let e = open(out);
    assert_eq!((rotation(&e, 0), rotation(&e, 1)), (90, 180));
    // The unused page 1 object is gone: 1 catalog, 1 pages, 2 pages, 1 content, 1 info.
    assert_eq!(e.source(0).trailer.size, 7);
}
