//! How OCR words join a page's own text (no OCR engine needed), and, on Apple platforms with
//! the `ocr` feature, recognition of a real scan.

use reader_core::{Granularity, OcrLine, OcrPage, OcrWord, Point, Quad, Rect, SearchOptions, Selection, Size, TextPage, TextPos};

fn word(text: &str, x0: f32, y0: f32, x1: f32, y1: f32) -> OcrWord {
    OcrWord { text: text.into(), quad: Quad::from_rect(Rect::new(x0, y0, x1, y1)), confidence: 0.99 }
}

fn scan() -> OcrPage {
    OcrPage {
        lines: vec![
            OcrLine { words: vec![word("NATIONAL", 60.0, 60.0, 150.0, 75.0), word("GLORY.", 155.0, 60.0, 240.0, 75.0)], block: 0, ..Default::default() },
            OcrLine { words: vec![word("illustrious", 20.0, 120.0, 120.0, 132.0), word("achieve-", 125.0, 120.0, 200.0, 132.0)], hyphenated: true, block: 1, ..Default::default() },
            OcrLine { words: vec![word("ments,", 20.0, 135.0, 80.0, 147.0), word("and", 85.0, 135.0, 110.0, 147.0)], block: 1, ..Default::default() },
        ],
        engine: "test".into(),
        ..Default::default()
    }
}

#[test]
fn ocr_words_select_copy_and_search_like_text() {
    let tp = TextPage::from_ocr(0, Size::new(300.0, 400.0), &scan());
    assert_eq!(tp.text(), "NATIONAL GLORY.\nillustrious achievements, and");
    assert!(tp.lines.iter().all(|l| l.ocr));
    // Search sees through the hyphenation.
    assert_eq!(tp.find("achievements", SearchOptions::default()).len(), 1);
    // A double-click selects a word, a triple-click a line.
    let i = tp.char_near(Point::new(100.0, 67.0)).unwrap();
    let w = Selection::start(&tp, i, Granularity::Word);
    assert_eq!(tp.text_range(w.anchor_start.index..w.anchor_end.index), "NATIONAL");
    let l = Selection::start(&tp, tp.char_near(Point::new(30.0, 140.0)).unwrap(), Granularity::Line);
    assert_eq!(tp.text_range(l.anchor_start.index..l.anchor_end.index), "ments, and");
    let _ = TextPos::default();
}

#[test]
fn ocr_words_over_native_text_are_dropped_and_blocks_go_in_reading_order() {
    // Native text: a caption above a figure, and a paragraph below it.
    let glyph = |c: &str, x: f32, y: f32| reader_core::RawGlyph { text: c.into(), quad: Quad::from_rect(Rect::new(x, y, x + 8.0, y + 10.0)), size: 10.0, ..Default::default() };
    let mut glyphs = Vec::new();
    for (i, c) in "Above".chars().enumerate() {
        glyphs.push(glyph(&c.to_string(), 20.0 + i as f32 * 8.0, 20.0));
    }
    for (i, c) in "Below".chars().enumerate() {
        glyphs.push(glyph(&c.to_string(), 20.0 + i as f32 * 8.0, 300.0));
    }
    let native = TextPage::from_glyphs(0, Size::new(300.0, 400.0), &glyphs);
    let ocr = OcrPage {
        lines: vec![
            // Duplicates the native word "Above": dropped.
            OcrLine { words: vec![word("Above", 20.0, 20.0, 60.0, 30.0)], block: 0, ..Default::default() },
            // A label inside the figure.
            OcrLine { words: vec![word("Softmax", 100.0, 150.0, 160.0, 162.0)], block: 1, ..Default::default() },
        ],
        ..Default::default()
    };
    let merged = native.with_ocr(&ocr);
    assert_eq!(merged.text(), "Above\nSoftmax\nBelow");
    assert_eq!(merged.source, reader_core::TextSource::Mixed);
}

#[cfg(all(feature = "ocr", target_vendor = "apple"))]
#[test]
fn a_real_scan_becomes_searchable_text() {
    use reader_core::{CancelToken, Document, OcrEngine, OcrParams};
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/bench/scan_300dpi_imageonly.pdf");
    let Ok(doc) = Document::open(&path) else { return };
    assert!(doc.text_page(11).unwrap().chars.is_empty(), "an image-only page has no text of its own");
    let engine = OcrEngine::platform_default(None, Vec::new(), false).unwrap();
    let o = doc.recognize(11, &engine, OcrParams::default(), &CancelToken::new()).unwrap();
    assert!(o.word_count() > 300, "{} words", o.word_count());
    let text = doc.text_page(11).unwrap().text();
    assert!(text.starts_with("NATIONAL GLORY."), "{}", &text[..80]);
    assert!(text.contains("illustrious achievements"), "hyphenation is joined for copy");
    let mut hits = 0;
    doc.search("national glory", SearchOptions::default(), 11..12, &CancelToken::new(), |_, h| {
        hits += h.len();
        true
    })
    .unwrap();
    assert!(hits >= 2, "{hits} hits");
}
