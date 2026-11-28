#![cfg(feature = "pdf")]
//! Scanned pages into documents: a run as a new PDF and into an open one, every pixel of a black
//! and white page and every byte of the scanner's JPEG kept, the page turned upright, and the
//! text layer found by text and search but drawing nothing.

use crate::process::{colour_jpeg, corpus, image_of};
use reader_core::{CancelToken, Document, RenderRequest};
use reader_ops::edit::{EditDoc, LayerWord, Op, SaveOptions, scans_to_pdf};
use reader_ops::inspect::{ExtractMode, Inspector, PixelData};
use reader_scan::process::{ColourChoice, Options, process};
use reader_scan::*;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

/// A run from the fake scanner: two sheets, both sides, black and white at 100 dpi.
fn run() -> Vec<Page> {
    let mut s = fake::Scanner::new("F", fake::Script { sheets: 2, ..fake::Script::default() });
    let mut pages = Vec::new();
    let settings = Settings { source: Source::Feeder, duplex: true, colour: ColourMode::BlackAndWhite, dpi: 100, size: Some(Size::A4) };
    s.scan(&settings, &Cancel::new(), &mut |e| {
        if let Event::Page(p) = e {
            pages.push(p);
        }
    })
    .unwrap();
    pages
}

fn exact() -> Options {
    Options { straighten: false, crop: false, upright: false, detect_blank: false, colour: ColourChoice::BlackAndWhite, keep_device_images: false }
}

fn bytes(d: &EditDoc) -> Vec<u8> {
    d.to_bytes(&SaveOptions { new_file: true, ..SaveOptions::default() }).unwrap()
}

#[test]
fn a_run_becomes_a_new_document_with_every_pixel_and_byte_kept() {
    let run = run();
    let mut pages: Vec<_> = run.iter().map(|p| process(p, &exact()).unwrap()).collect();
    let jpeg = colour_jpeg(400, 560);
    pages.push(process(&Page { page: 4, side: Side::Front, image: Image::jpeg(jpeg.clone()).unwrap(), dpi: [200.0; 2], blank: None }, &Options::default()).unwrap());
    let pdf = bytes(&scans_to_pdf(&pages.iter().map(|p| p.scan_page()).collect::<Vec<_>>()).unwrap());
    let doc = Document::from_bytes(pdf.clone(), None).unwrap();
    assert_eq!(doc.page_count(), 5);
    let a4 = doc.page_size(0).unwrap();
    assert!((a4.w - 595.3).abs() < 1.0 && (a4.h - 841.9).abs() < 1.0, "{a4:?}");
    let insp = Inspector::open(Arc::new(reader_ops::Bytes::Owned(pdf)), None).unwrap();
    // The black and white pages decode (JBIG2 or G4, through the engine's own decoders) to the
    // scanner's pixels, every one.
    for (i, p) in run.iter().enumerate() {
        let r = insp.page_images(i, Some(ExtractMode::Decoded), &Mutex::new(HashSet::new())).unwrap();
        let Some((_, PixelData::Raw { width, data, .. })) = r.pixels.into_iter().next() else { panic!("page {i} has no image") };
        assert_eq!(width, p.image.width);
        let stride = Pixels::Bilevel.row_bytes(width);
        let want: Vec<u8> = (0..p.image.height as usize).flat_map(|y| (0..width as usize).map(move |x| (y, x))).map(|(y, x)| if p.image.data[y * stride + x / 8] >> (7 - x % 8) & 1 == 1 { 0 } else { 255 }).collect();
        assert!(data == want, "page {i} changed pixels");
    }
    // The colour page is the scanner's JPEG, byte for byte.
    let r = insp.page_images(4, Some(ExtractMode::Original), &Mutex::new(HashSet::new())).unwrap();
    assert!(matches!(&r.pixels[0].1, PixelData::Encoded { bytes, .. } if *bytes == jpeg));
}

#[test]
fn a_new_document_of_scanned_pages_takes_their_text_layers() {
    // The pages of a document made from scratch, before it is ever saved, are pages operations
    // can name (the CLI lays recognised text over a new scan this way).
    let pages: Vec<_> = run().iter().map(|p| process(p, &exact()).unwrap().scan_page()).collect();
    let mut d = scans_to_pdf(&pages).unwrap();
    assert_eq!(d.page_count(), 4);
    for p in 0..4 {
        let word = LayerWord { text: format!("Page{}", p + 1), quad: [[100.0, 100.0], [200.0, 100.0], [200.0, 120.0], [100.0, 120.0]] };
        d.apply(Op::AddTextLayer { page: p, words: vec![word] }).unwrap();
    }
    let doc = Document::from_bytes(bytes(&d), None).unwrap();
    assert_eq!(doc.page_count(), 4);
    assert!(doc.text_page(3).unwrap().text().contains("Page4"));
}

#[test]
fn a_run_goes_into_an_open_document_after_a_page_turned_upright() {
    let first = bytes(&scans_to_pdf(&[process(&run()[0], &exact()).unwrap().scan_page()]).unwrap());
    let mut d = EditDoc::open(Arc::new(reader_ops::edit::Source::open(Arc::new(reader_ops::Bytes::Owned(first)), None, 0).unwrap()));
    let mut more: Vec<_> = run().iter().take(2).map(|p| process(p, &exact()).unwrap().scan_page()).collect();
    more[1].rotate = 90;
    d.apply(Op::InsertScans { at: 1, pages: more }).unwrap();
    let doc = Document::from_bytes(d.to_bytes(&SaveOptions::default()).unwrap(), None).unwrap();
    assert_eq!(doc.page_count(), 3);
    let (upright, turned) = (doc.page_size(1).unwrap(), doc.page_size(2).unwrap());
    assert!(turned.w > turned.h && upright.h > upright.w, "{upright:?} {turned:?}");
}

#[test]
fn a_text_layer_is_found_by_text_and_search_and_draws_nothing() {
    // A real scanned page, turned a quarter (its words in page space all the same).
    let page = corpus("bench/scan_300dpi_imageonly.pdf").and_then(|p| image_of(&Inspector::open(Arc::new(reader_ops::Bytes::Owned(std::fs::read(p).unwrap())), None).unwrap(), 14, 2));
    let page = match page {
        Some(rgb) => rgb.page(150.0),
        None => run()[0].clone(),
    };
    let mut scan = process(&page, &Options { detect_blank: false, ..Options::default() }).unwrap().scan_page();
    scan.rotate = 90;
    let mut d = EditDoc::open(Arc::new(reader_ops::edit::Source::open(Arc::new(reader_ops::Bytes::Owned(bytes(&scans_to_pdf(&[scan]).unwrap()))), None, 0).unwrap()));
    let plain = Document::from_bytes(d.to_bytes(&SaveOptions::default()).unwrap(), None).unwrap();
    let words = [("Invoice", [100.0, 80.0, 190.0, 100.0]), ("2026-11", [200.0, 80.0, 270.0, 100.0]), ("Ελλάδα", [100.0, 300.0, 200.0, 318.0]), ("東京都", [100.0, 340.0, 160.0, 360.0])];
    let layer: Vec<LayerWord> = words.iter().map(|(t, [x0, y0, x1, y1])| LayerWord { text: t.to_string(), quad: [[*x0, *y0], [*x1, *y0], [*x1, *y1], [*x0, *y1]] }).collect();
    d.apply(Op::AddTextLayer { page: 0, words: layer }).unwrap();
    let doc = Document::from_bytes(d.to_bytes(&SaveOptions::default()).unwrap(), None).unwrap();
    let tp = doc.text_page(0).unwrap();
    let text = tp.text();
    for (t, _) in &words {
        assert!(text.contains(t), "{t:?} not in {text:?}");
    }
    assert!(text.contains("Invoice 2026-11"), "{text:?}");
    // Each word where it was put (page space, the page turned).
    let word = tp.words.iter().find(|w| tp.chars[w.chars.clone()].iter().map(|c| c.c).collect::<String>() == "Invoice").expect("the word");
    assert!((word.bbox.x0 - 100.0).abs() < 2.0 && (word.bbox.x1 - 190.0).abs() < 2.0 && (word.bbox.y0 - 80.0).abs() < 3.0 && (word.bbox.y1 - 100.0).abs() < 3.0, "{:?}", word.bbox);
    let mut hits = 0;
    doc.search("invoice", reader_core::SearchOptions::default(), 0..1, &CancelToken::new(), |_, h| {
        hits += h.len();
        true
    })
    .unwrap();
    assert_eq!(hits, 1);
    // And nothing more is drawn.
    let draw = |d: &Document| d.render(&RenderRequest::page(0, 0.5), &CancelToken::new()).unwrap().data;
    assert!(draw(&doc) == draw(&plain), "the text layer drew something");
}
