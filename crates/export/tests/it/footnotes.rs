//! A real bug's guard: reader_export::flow numbered a window's footnotes from 1, so two windows'
//! notes shared numbers and a reading view opened another window's note for a mark (attention.pdf:
//! page 8's "5" opened page 1's "∗"). Notes are numbered once per document now.

use reader_core::{CancelToken, Document};
use reader_export::{Block, Pass, flow};

/// A PDF from object bodies (each without `N 0 obj`).
fn pdf(objs: &[String]) -> Vec<u8> {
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

/// Footnotes are numbered once per document: two windows with a note each (each "1" on its
/// page) give page 1's note 1001 and page 2's 2001, flowed alone or together, and each mark
/// refers to its own page's note.
#[test]
fn footnotes_keep_their_number_in_any_window() {
    let page = |which: &str| {
        let line = |y: i32, s: &str| format!("BT /F1 10 Tf 72 {y} Td ({s}) Tj ET\n");
        let mut c = String::new();
        // Each page's own words: lines two pages share are a running head's.
        for (k, words) in [format!("The {which} page reads as running text, long enough to be the body of the"), format!("document, with more words on the {which} page so that it reads as a paragraph,")].iter().enumerate() {
            c += &line(700 - 14 * k as i32, words);
        }
        // The mark raised and smaller, straight after the line's last word.
        c += &format!("BT /F1 10 Tf 72 672 Td (and the {which} page's last line refers to a note) Tj /F1 6 Tf 4 Ts (1) Tj 0 Ts ET\n");
        for (k, words) in [format!("Then the {which} page goes on as running text, long enough to be the body of"), format!("the document, so that the {which} page's note is set apart from the words above.")].iter().enumerate() {
            c += &line(640 - 14 * k as i32, words);
        }
        c += &format!("BT /F1 7 Tf 72 60 Td (1 The {which} page's note says where the words above come from.) Tj ET\n");
        c
    };
    let (one, two) = (page("first"), page("second"));
    let bytes = pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 5 0 R /Resources << /Font << /F1 7 0 R >> >> >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R /Resources << /Font << /F1 7 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{one}\nendstream", one.len()),
        format!("<< /Length {} >>\nstream\n{two}\nendstream", two.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ]);
    let path = std::env::temp_dir().join(format!("reader-export-notes-{}.pdf", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    let doc = Document::open(&path).unwrap();
    let cancel = CancelToken::new();
    let pass = Pass::sample(&doc, &cancel).unwrap();
    // Each footnote's number, and the notes its pages' text refers to.
    let notes = |pages: &[usize]| {
        let f = flow(&doc, pages, &pass, &cancel).unwrap();
        let ns: Vec<u32> = f.blocks.iter().filter_map(|b| if let Block::Footnote { n, .. } = b.block { Some(n) } else { None }).collect();
        let refs: Vec<u32> = f.blocks.iter().filter_map(|b| if let Block::Para(t) = &b.block { Some(t) } else { None }).flatten().filter_map(|s| s.note).collect();
        (ns, refs)
    };
    let (alone1, alone2, both) = (notes(&[0]), notes(&[1]), notes(&[0, 1]));
    let _ = std::fs::remove_file(&path);
    assert_eq!(alone1, (vec![1001], vec![1001]));
    assert_eq!(alone2, (vec![2001], vec![2001]));
    assert_eq!(both, (vec![1001, 2001], vec![1001, 2001]));
}

