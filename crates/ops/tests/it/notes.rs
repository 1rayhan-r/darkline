//! Notes as other apps write them: listed with their words, author, date, colour, replies and
//! review state; deleted with their replies; edited keeping their icon; and left for the viewer
//! to draw (the no-zoom render flag) while print and export still draw them.

use reader_core::{CancelToken, Document, RenderRequest};
use reader_ops::Bytes;
use reader_ops::edit::annots::{self, Shape};
use reader_ops::edit::{self, EditDoc, Op, SaveOptions};
use reader_ops::pdf::Obj;
use std::sync::Arc;

/// One 300 x 400 page with a note as PDF editors write one (a Comment icon drawn black, a pop-up,
/// a reply and a hidden Accepted state) and a second note of ours.
fn doc() -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 300 400] >>",
        "<< /Type /Page /Parent 2 0 R /Contents 10 0 R /Annots [4 0 R 5 0 R 6 0 R 7 0 R 8 0 R] >>",
        "<< /Type /Annot /Subtype /Text /Name /Comment /Rect [50 300 70 320] /F 4 /Contents (First\rsecond) /T (Ada) /M (D:20260303140500+01'00') /C [1 0.8 0] /Popup 7 0 R /AP << /N 9 0 R >> >>",
        "<< /Type /Annot /Subtype /Text /IRT 4 0 R /Rect [50 300 70 320] /F 28 /Contents (A reply) /T (Ben) /M (D:20260304) >>",
        "<< /Type /Annot /Subtype /Text /IRT 4 0 R /State (Accepted) /StateModel (Review) /Rect [50 300 70 320] /F 30 /T (Ben) >>",
        "<< /Type /Annot /Subtype /Popup /Parent 4 0 R /Rect [80 250 200 320] >>",
        "<< /Type /Annot /Subtype /Text /Name /Note /Rect [200 100 220 120] /F 4 /Contents (Other) /C [0 0 1] >>",
        "<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Length 18 >>\nstream\n0 g 0 0 20 20 re f\nendstream",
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

#[test]
fn notes_are_listed_with_their_replies() {
    let d = Document::from_bytes(doc(), None).unwrap();
    let list = d.annots(0);
    // The pop-up isn't something to pick; the hidden state is listed, as a reply.
    assert_eq!(list.iter().map(|a| a.index).collect::<Vec<_>>(), [0, 1, 2, 4]);
    let note = &list[0];
    assert!(note.note());
    assert_eq!(note.contents.as_deref(), Some("First\nsecond"));
    assert_eq!(note.author.as_deref(), Some("Ada"));
    assert_eq!(note.modified.as_deref(), Some("2026-03-03T14:05:00+01:00"));
    assert_eq!(note.color, Some([1.0, 0.8, 0.0]));
    assert_eq!(note.reply_to, None);
    assert_eq!((list[1].reply_to, list[1].contents.as_deref(), list[1].modified.as_deref()), (Some(0), Some("A reply"), Some("2026-03-04T00:00:00")));
    assert_eq!((list[2].reply_to, list[2].state.as_deref()), (Some(0), Some("Accepted")));
    // A click on the icon picks the note, not the reply drawn over it.
    assert_eq!(d.annot_at(0, [60.0, 90.0]).map(|a| a.index), Some(0));
}

#[test]
fn a_note_goes_with_its_replies() {
    let mut d = open(&doc());
    let note = annots::at(&d, 0, 0).unwrap();
    d.apply(Op::DeleteAnnots { items: vec![(0, note)] }).unwrap();
    let shown = Document::from_bytes(d.to_bytes(&SaveOptions::default()).unwrap(), None).unwrap();
    let left = shown.annots(0);
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0].contents.as_deref(), Some("Other"));
    // Nothing else is left in /Annots either: the pop-up went too.
    assert_eq!(annots::list(&d, 0).unwrap().len(), 1);
}

#[test]
fn another_apps_icon_is_kept() {
    let mut d = open(&doc());
    let note = annots::at(&d, 0, 0).unwrap();
    let old_ap = d.get_dict(note).unwrap().get(b"AP").cloned();
    let m = annots::list(&d, 0).unwrap().into_iter().find(|a| a.annot == note).and_then(|a| a.markup).unwrap();
    assert!(matches!(m.shape, Shape::Note(_)));
    // New words: the icon and its drawing stay.
    let worded = annots::Markup { contents: Some("Changed".into()), ..m.clone() };
    d.apply(Op::EditMarkup { page: 0, annot: note, markup: worded, date: "D:20261201".into() }).unwrap();
    let a = d.get_dict(note).unwrap();
    assert_eq!(a.name(b"Name"), Some(b"Comment".as_slice()));
    assert_eq!(a.get(b"AP").cloned(), old_ap);
    // A new colour is drawn anew, still a Comment.
    let blue = annots::Markup { color: [0.0, 0.0, 1.0], ..m };
    d.apply(Op::EditMarkup { page: 0, annot: note, markup: blue, date: "D:20261201".into() }).unwrap();
    let a = d.get_dict(note).unwrap();
    assert_eq!(a.name(b"Name"), Some(b"Comment".as_slice()));
    assert!(a.get(b"AP").cloned() != old_ap);
    assert!(matches!(a.get(b"IRT"), None | Some(Obj::Null)));
}

/// The note's icon, at page point 60, 90 (2x): drawn by default, left out with the
/// no-zoom flag off (the desktop draws its own marker there).
#[test]
fn notes_are_left_to_the_viewer() {
    let d = Document::from_bytes(doc(), None).unwrap();
    let px = |no_zoom: bool| {
        let b = d.render(&RenderRequest { no_zoom, ..RenderRequest::page(0, 2.0) }, &CancelToken::new()).unwrap();
        let i = ((180 * b.width + 120) * 4) as usize;
        b.data[i..i + 3].iter().map(|&c| c as u32).sum::<u32>()
    };
    assert!(px(true) < 600, "the note's icon is drawn");
    assert_eq!(px(false), 765, "the note is left to the viewer: paper");
}
