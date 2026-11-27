//! Text extraction, reading order, RTL, search and selection on the corpus (skipped when the
//! corpus isn't fetched: scripts/fetch-corpus.sh).

use reader_core::{Document, Granularity, Point, SearchOptions, Selection, TextPos};

fn open(name: &str) -> Option<Document> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus").join(name);
    p.exists().then(|| Document::open(p).unwrap())
}

#[test]
fn paper_text_reads_in_order_with_spaces() {
    let Some(doc) = open("attention.pdf") else { return };
    let tp = doc.text_page(0).unwrap();
    let text = tp.text();
    assert!(text.starts_with("Provided proper attribution is provided, Google hereby grants permission to\n"), "{}", &text[..120]);
    assert!(text.contains("Attention Is All You Need\nAshish Vaswani∗\nGoogle Brain\navaswani@google.com"));
    assert!(text.contains("We propose a new simple network architecture, the Transformer,"));
}

#[test]
fn arabic_reads_right_to_left() {
    let Some(doc) = open("udhr_ar.pdf") else { return };
    let text = doc.text_page(4).unwrap().text();
    assert!(text.starts_with("الأمم\nالمتحدة"), "{}", &text[..60]);
}

#[test]
fn search_finds_across_the_page_with_rects() {
    let Some(doc) = open("attention.pdf") else { return };
    let tp = doc.text_page(0).unwrap();
    let hits = tp.find("transformer", SearchOptions::default());
    // Twice in the abstract, once in the first footnote.
    assert_eq!(hits.len(), 3);
    assert!(hits.iter().all(|h| h.rects.len() == 1 && !h.rects[0].is_empty()));
    assert_eq!(tp.find("Transformer", SearchOptions { case_sensitive: true, whole_word: true, ..Default::default() }).len(), 3);
    assert_eq!(tp.find("Transform", SearchOptions { whole_word: true, ..Default::default() }).len(), 0);
    // Whitespace in the query matches a line break.
    assert_eq!(tp.find("permission to reproduce", SearchOptions::default()).len(), 1);
}

#[test]
fn selection_by_drag_word_and_line() {
    let Some(doc) = open("attention.pdf") else { return };
    let tp = doc.text_page(0).unwrap();
    // "Ashish Vaswani∗" spans x 132.9..203.9, y 232.9..244.9 in page space.
    let a = tp.caret_at(Point::new(130.0, 239.0));
    let mut sel = Selection::start(&tp, a, Granularity::Char);
    sel.extend(&tp, tp.caret_at(Point::new(309.0, 261.0)));
    assert_eq!(doc.selection_text(&sel).unwrap(), "Ashish Vaswani∗\nGoogle Brain\navaswani@google.com\nNoam Shazeer∗\nGoogle Brain\nnoam@google.com");
    let w = tp.char_near(Point::new(150.0, 239.0)).unwrap();
    assert_eq!(doc.selection_text(&Selection::start(&tp, w, Granularity::Word)).unwrap(), "Ashish");
    let l = tp.char_near(Point::new(150.0, 250.0)).unwrap();
    assert_eq!(doc.selection_text(&Selection::start(&tp, l, Granularity::Line)).unwrap(), "Google Brain");
    // Across pages.
    let end = TextPos::new(1, 14);
    let across = Selection { anchor_start: TextPos::new(0, tp.chars.len() - 6), anchor_end: end, focus: end, granularity: Granularity::Char };
    let s = doc.selection_text(&across).unwrap();
    assert!(s.ends_with("1 Introduction"), "{s}");
}

#[test]
fn scans_are_image_only() {
    let Some(doc) = open("scan_harryallen.pdf") else { return };
    assert_eq!(doc.analyze(0).unwrap().kind, reader_core::PageKind::ImageOnly);
}
