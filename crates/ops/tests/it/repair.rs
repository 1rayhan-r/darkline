//! A damaged file, read repaired: reported, never appended to, and written whole as a copy
//! that reads without repairs and shows the same pages (docs/decisions.md, Save policy).

use reader_ops::Bytes;
use reader_ops::edit::{self, EditDoc, Op, SaveOptions, repair};
use std::path::Path;
use std::sync::Arc;

/// Three pages, each with its own text; `startxref` pointing at `xref_at` when given (a broken
/// cross-reference offset), else at the real table.
fn three_pages(xref_at: Option<usize>) -> Vec<u8> {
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
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let x = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f\r\n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n", objs.len() + 1, xref_at.unwrap_or(x)).as_bytes());
    out
}

/// An empty directory of the test's own.
fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("reader-repair-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn open(path: &Path) -> EditDoc {
    edit::open(Arc::new(Bytes::open(path).unwrap()), None, Some(path)).unwrap()
}

#[test]
fn a_sound_file_has_nothing_to_repair() {
    let dir = scratch("sound");
    let f = dir.join("sound.pdf");
    std::fs::write(&f, three_pages(None)).unwrap();
    let doc = open(&f);
    let d = repair::check(&doc);
    assert!(!d.damaged && d.repairs.is_empty() && d.objects_lost == 0, "{d:?}");
    assert_eq!(d.pages_found, 3);
    // And a save after an edit still appends, as before.
    let mut doc = doc;
    doc.apply(Op::Rotate { pages: vec![0], degrees: 90, absolute: false }).unwrap();
    let r = doc.save(&f, true, &SaveOptions::default()).unwrap();
    assert_eq!(r.mode, "incremental", "{}", r.reason);
}

#[test]
fn a_damaged_file_is_rewritten_never_appended_to() {
    let dir = scratch("damaged");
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

#[test]
fn a_repaired_copy_reads_sound_with_the_same_pages() {
    let dir = scratch("copy");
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
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_tree_whose_counts_lie_is_rebuilt() {
    let dir = scratch("counts");
    let f = dir.join("counts.pdf");
    let data = String::from_utf8(three_pages(None)).unwrap().replace("/Count 3", "/Count 7");
    // Same length (one digit for one), so the offsets hold.
    std::fs::write(&f, data).unwrap();
    let doc = open(&f);
    let d = repair::check(&doc);
    assert!(d.damaged && d.repairs.iter().any(|r| r.kind == "page_tree"), "{d:?}");
    let out = dir.join("fixed.pdf");
    repair::write(&doc, &out, false).unwrap();
    let copy = open(&out);
    assert!(!repair::check(&copy).damaged);
    assert_eq!(copy.page_count(), 3);
}
