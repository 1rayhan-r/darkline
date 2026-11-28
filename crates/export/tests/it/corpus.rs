//! Corpus files: what the evaluation found broken stays fixed.

use reader_core::{CancelToken, Document};
use reader_export::{Options, export};

fn md(name: &str, pages: std::ops::Range<usize>) -> Option<String> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus").join(name);
    let doc = Document::open(&path).ok()?;
    let pages: Vec<usize> = pages.filter(|&p| p < doc.page_count()).collect();
    let mut out = Vec::new();
    export(&doc, &pages, &Options::default(), None, &CancelToken::new(), &mut out).unwrap();
    Some(String::from_utf8(out).unwrap())
}

#[test]
fn attention_tables_title_and_compounds() {
    let Some(m) = md("attention.pdf", 0..15) else { return };
    assert!(m.contains("# Attention Is All You Need"), "the title");
    assert!(m.contains("## 1 Introduction") && m.contains("### 3.2 Attention"));
    assert!(m.matches("\n| --- |").count() >= 4, "Tables 1-4");
    assert!(m.contains("sequence-aligned") && m.contains("English-to-German"), "compounds keep their hyphens");
    assert!(!m.contains("Provided proper attribution") || !m.contains("| 2023 |"), "the arXiv stamp is no table");
}

#[test]
fn pdf32000_ruled_tables_and_no_footer() {
    let Some(m) = md("pdf32000_2008.pdf", 19..39) else { return };
    assert!(m.contains("| ASCIIHexDecode | no | Decodes data encoded in an ASCII hexadecimal representation, reproducing the original binary data. |"), "Table 6, a cell over several lines");
    assert!(!m.contains("Adobe Systems Incorporated 2008"), "the running footer");
}

#[test]
fn progit_code_keeps_its_lines() {
    let Some(m) = md("progit.pdf", 29..49) else { return };
    assert!(m.contains("\x60\x60\x60\n$ git help <verb>\n$ git <verb> --help\n$ man git-<verb>\n\x60\x60\x60"), "a fenced block, a line each");
}

#[test]
fn every_page_of_a_long_document_converts() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/pdf_reference_1-7.pdf");
    let Ok(doc) = Document::open(&path) else { return };
    let pages: Vec<usize> = (0..doc.page_count()).collect();
    let (_, report) = reader_export::convert(&doc, &pages, &Options::default(), None, &CancelToken::new()).unwrap();
    assert!(report.failed_pages.is_empty(), "{:?}", report.failed_pages);
    assert!(report.blocks.headings > 500 && report.blocks.tables > 500, "{:?}", report.blocks);
}

#[test]
fn cjk_without_justification_spaces() {
    let Some(m) = md("udhr_chn.pdf", 0..7) else { return };
    let cjk = |c: char| ('\u{4E00}'..='\u{9FFF}').contains(&c);
    let chars: Vec<char> = m.chars().collect();
    let spaced = chars.windows(3).filter(|w| cjk(w[0]) && w[1] == ' ' && cjk(w[2])).count();
    assert_eq!(spaced, 0);
}
