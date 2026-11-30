//! A scan's text layer: its words where their letters are, whatever boxes the recogniser gave.

use reader_ops::Bytes;
use reader_ops::edit::{EditDoc, LayerWord, Op};
use reader_ops::pdf::{SaveOptions, Source};
use std::sync::Arc;

fn blank_page() -> Vec<u8> {
    let objs = ["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 >>", "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>"];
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

/// A word's box, top-left clockwise, in points from the page's top-left.
fn word(text: &str, x0: f64, x1: f64) -> LayerWord {
    let (y0, y1) = (100.0, 114.0);
    LayerWord { text: text.into(), quad: [[x0, y0], [x1, y0], [x1, y1], [x0, y1]] }
}

/// Vision's box for a word can take in the word before it ("things" from where "more" starts, as on
/// the owner's book page): the letters of the two words interleaved ("tmohreings") in the text,
/// a search and a copy. Each word's letters now sit within its own part of the line.
#[test]
fn an_ocr_word_whose_box_takes_in_its_neighbour_keeps_its_letters_apart() {
    let mut d = EditDoc::open(Arc::new(Source::open(Arc::new(Bytes::Owned(blank_page())), None, 0).unwrap()));
    let words = vec![word("There", 60.0, 90.0), word("are", 95.0, 113.0), word("more", 118.0, 142.0), word("things", 117.0, 186.0), word("I", 191.0, 195.0)];
    d.apply(Op::AddTextLayer { page: 0, words }).unwrap();
    let mut out = Vec::new();
    d.save_to(&mut out, &SaveOptions::default()).unwrap();
    let doc = reader_core::Document::from_bytes(out, None).unwrap();
    let tp = doc.text_page(0).unwrap();
    assert!(tp.text().contains("There are more things I"), "{:?}", tp.text());
    let at = |c: char, nth: usize| tp.chars.iter().filter(|g| g.c == c).nth(nth).unwrap().quad.bbox();
    // "things" starts after "more" ends: its t right of more's e.
    assert!(at('t', 0).x0 >= at('e', 3).x1 - 0.5, "t at {:?}, more's e at {:?}", at('t', 0), at('e', 3));
}
