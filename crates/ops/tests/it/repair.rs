//! A damaged file, read repaired: reported, never appended to, and written whole as a copy
//! that reads without repairs and shows the same pages.

use reader_ops::Bytes;
use reader_ops::edit::{self, EditDoc, Op, SaveOptions, repair};
use std::path::Path;
use std::sync::Arc;
use crate::common::Tmp;

/// Three pages, each with its own text; `startxref` pointing at `xref_at` when given (a broken
/// cross-reference offset), else at the real table.
fn three_pages(xref_at: Option<usize>) -> Vec<u8> {
    three_pages_with(xref_at, false)
}

/// `three_pages`; `lf_before`: laid out as Microsoft Print to PDF writes, each object after a
/// line feed of its own that its offset points at.
fn three_pages_with(xref_at: Option<usize>, lf_before: bool) -> Vec<u8> {
    let mut objs = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 /MediaBox [0 0 200 300] >>".to_string(),
    ];
    for p in 0..3 {
        objs.push(format!("<< /Type /Page /Parent 2 0 R /Contents {} 0 R >>", 6 + p));
    }
    for p in 0..3 {
        let content = format!("BT /F1 12 Tf 20 250 Td (page {p}) Tj ET");
        objs.push(format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()));
    }
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        if lf_before {
            out.extend_from_slice(format!("\n{} 0 obj\n{o}\nendobj", i + 1).as_bytes());
        } else {
            out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
    }
    if lf_before {
        out.push(b'\n');
    }
    let x = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f\r\n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n", objs.len() + 1, xref_at.unwrap_or(x)).as_bytes());
    out
}

fn open(path: &Path) -> EditDoc {
    edit::open(Arc::new(Bytes::open(path).unwrap()), None, Some(path)).unwrap()
}

fn a_damaged_file_is_rewritten_never_appended_to() {
    let dir = Tmp::new("repair-damaged");
    let f = dir.join("broken.pdf");
    let original = three_pages(Some(7));
    std::fs::write(&f, &original).unwrap();
    let mut doc = open(&f);
    let d = repair::check(&doc);
    assert!(d.damaged, "{d:?}");
    assert_eq!(d.repairs.iter().map(|r| r.kind.as_str()).collect::<Vec<_>>(), ["xref_rebuilt"]);
    assert_eq!(d.pages_found, 3);

    // Save after an edit: a rewrite, though an update could have been appended.
    doc.apply(Op::Rotate { pages: vec![1], degrees: 90, absolute: false }).unwrap();
    let r = doc.save(&f, true, &SaveOptions::default()).unwrap();
    assert_eq!(r.mode, "rewrite", "{}", r.reason);
    assert!(r.reason.contains("damaged"), "{}", r.reason);
    let again = open(&f);
    assert!(!repair::check(&again).damaged, "the rewrite reads without repairs");
    assert_eq!(again.page_count(), 3);
}

fn a_repaired_copy_reads_sound_with_the_same_pages() {
    let dir = Tmp::new("repair-copy");
    let f = dir.join("broken.pdf");
    let original = three_pages(Some(7));
    std::fs::write(&f, &original).unwrap();
    let doc = open(&f);
    let out = dir.join("fixed.pdf");
    let r = repair::write(&doc, &out, false).unwrap();
    assert_eq!(r.mode, "rewrite");
    assert_eq!(std::fs::read(&f).unwrap(), original, "the damaged file is left as it is");
    let copy = open(&out);
    assert!(!repair::check(&copy).damaged);
    repair::verify(&doc, &copy).unwrap();
    for p in 0..3 {
        let text = reader_core::Document::open(&out).unwrap().text_page(p).unwrap().text();
        assert!(text.contains(&format!("page {p}")), "page {p}: {text:?}");
    }
    // Nothing left beside it.
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
}

/// Offsets at the white space before their objects, as Microsoft Print to PDF's all are (at the
/// line feed ending the line before): sound, as qpdf and PDFium read them. Read as a broken table,
/// every such file was "repaired" on opening.
fn offsets_at_the_line_feed_before_objects_are_sound() {
    let dir = Tmp::new("repair-lf");
    let f = dir.join("printed.pdf");
    std::fs::write(&f, three_pages_with(None, true)).unwrap();
    let d = repair::check(&open(&f));
    assert!(!d.damaged, "{d:?}");
    assert_eq!(d.pages_found, 3);
}

/// The page Insert blank page adds (a source of its own) reads sound. Its cross-reference entries
/// were 19 bytes, not 20: read as a broken table, rebuilt by a scan.
fn a_blank_page_reads_sound() {
    let dir = Tmp::new("repair-blank");
    let f = dir.join("blank.pdf");
    std::fs::write(&f, edit::blank_pdf(612.0, 792.0)).unwrap();
    let d = repair::check(&open(&f));
    assert!(!d.damaged, "{d:?}");
    assert_eq!(d.pages_found, 1);
}

/// Repair: a damaged file is rewritten, never appended to; its repaired copy reads sound with the
/// same pages; offsets at the white space before objects are no damage; a blank page made to
/// insert reads sound.
#[test]
fn a_damaged_file_is_repaired() {
    let cases: &[(&str, fn())] = &[
        ("a_damaged_file_is_rewritten_never_appended_to", a_damaged_file_is_rewritten_never_appended_to),
        ("a_repaired_copy_reads_sound_with_the_same_pages", a_repaired_copy_reads_sound_with_the_same_pages),
        ("offsets_at_the_line_feed_before_objects_are_sound", offsets_at_the_line_feed_before_objects_are_sound),
        ("a_blank_page_reads_sound", a_blank_page_reads_sound),
    ];
    for (name, case) in cases {
        eprintln!("case: {name}");
        case();
    }
}
