//! `Pdf::repairs`: what reading a damaged file needed, and nothing for a sound one.

use crate::object::{ObjectIdentifier, Stream};
use crate::{Pdf, Repair};

/// A two-page file; `length` is the content stream's `/Length`, `count` the tree's `/Count`.
fn file(length: usize, count: usize, good_startxref: bool) -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Kids [3 0 R 4 0 R] /Count {count} >>"),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 5 0 R >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>".to_string(),
        format!("<< /Length {length} >>\nstream\n0 0 m 10 10 l S\nendstream"),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f\r\n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
    }
    let start = if good_startxref { xref } else { xref / 2 };
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

fn content(pdf: &Pdf) -> Option<Stream<'_>> {
    pdf.xref().get::<Stream<'_>>(ObjectIdentifier::new(5, 0))
}

#[test]
fn a_sound_file_needs_none() {
    let pdf = Pdf::new(file(15, 2, true)).unwrap();
    assert!(content(&pdf).is_some());
    assert_eq!(pdf.pages().len(), 2);
    assert_eq!(pdf.repairs(), vec![]);
}

#[test]
fn a_broken_xref_is_rebuilt() {
    let pdf = Pdf::new(file(15, 2, false)).unwrap();
    assert_eq!(pdf.pages().len(), 2);
    assert!(matches!(pdf.repairs().as_slice(), [Repair::XrefRebuilt { objects }] if *objects >= 5), "{:?}", pdf.repairs());
}

#[test]
fn a_wrong_stream_length_is_noted_once_read() {
    let pdf = Pdf::new(file(9, 2, true)).unwrap();
    assert_eq!(pdf.repairs(), vec![], "nothing is read at open");
    assert_eq!(content(&pdf).unwrap().raw_data().as_ref(), b"0 0 m 10 10 l S");
    let _ = content(&pdf);
    assert_eq!(pdf.repairs(), vec![Repair::StreamLength { count: 1 }]);
}

#[test]
fn a_lost_end_is_noted() {
    // The file's end is gone; an earlier section (with its own startxref) remains.
    let mut data = file(15, 2, true);
    data.extend_from_slice(b"% the next update was here, and its trailer\n");
    data.extend(std::iter::repeat_n(b'%', 2048));
    data.push(b'\n');
    let pdf = Pdf::new(data).unwrap();
    assert_eq!(pdf.pages().len(), 2);
    assert_eq!(pdf.repairs(), vec![Repair::Truncated]);
}

#[test]
fn a_page_tree_with_wrong_counts_is_walked() {
    let pdf = Pdf::new(file(15, 5, true)).unwrap();
    assert_eq!(pdf.pages().len(), 2);
    assert_eq!(pdf.repairs(), vec![Repair::PageTree { searched: false }]);
}
