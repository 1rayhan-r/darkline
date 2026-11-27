//! API tests with a scripted engine (no models needed).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use reader_ocr::*;

/// Returns fixed lines (in the pixel space of the image it is given).
struct Scripted {
    lines: Vec<(&'static str, Rect)>,
    calls: Arc<AtomicUsize>,
}

impl Engine for Scripted {
    fn id(&self) -> &str {
        "scripted"
    }
    fn recognize(&self, _image: ImageRef<'_>, _o: &OcrOptions, cancel: &CancelToken) -> Result<Vec<RawLine>, OcrError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if cancel.is_cancelled() {
            return Err(OcrError::Cancelled);
        }
        Ok(self
            .lines
            .iter()
            .map(|(text, r)| {
                // Split the line box evenly between words by character count.
                let n: usize = text.chars().count();
                let mut words = Vec::new();
                let mut start = 0usize;
                for w in text.split(' ') {
                    let len = w.chars().count();
                    let s0 = start as f32 / n as f32;
                    let s1 = (start + len) as f32 / n as f32;
                    words.push(RawWord { text: w.into(), quad: Quad::from_rect(*r).sub(s0, s1, 0.0, 1.0), confidence: 0.95 });
                    start += len + 1;
                }
                RawLine { quad: Quad::from_rect(*r), confidence: 0.95, words }
            })
            .collect())
    }
}

fn ocr_with(lines: Vec<(&'static str, Rect)>) -> (Ocr, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    (Ocr::new().with_engine(Scripted { lines, calls: calls.clone() }), calls)
}

fn white(w: u32, h: u32) -> Vec<u8> {
    vec![255u8; (w * h * 4) as usize]
}

/// The scripted engines read blank test images, so the blank check is off.
fn no_refine() -> OcrOptions {
    OcrOptions { refine_boxes: false, skip_blank: false, ..Default::default() }
}

#[test]
fn blank_images_skip_the_engine() {
    let (ocr, calls) = ocr_with(vec![("ghost words", Rect::new(0.0, 0.0, 100.0, 20.0))]);
    let px = white(400, 300);
    let img = ImageRef::new(&px, 400, 300, 1600).unwrap();
    let layer = ocr.recognize(&OcrRequest::new(img)).unwrap();
    assert!(layer.is_empty());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    // Off: the engine runs.
    ocr.recognize(&OcrRequest::new(img).with_options(no_refine())).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn two_columns_read_column_by_column() {
    let mut lines = vec![("A Title Across Both Columns", Rect::new(100.0, 50.0, 800.0, 40.0))];
    let left = ["left one", "left two", "left three", "left four"];
    let right = ["right one", "right two", "right three", "right four"];
    for (i, t) in left.iter().enumerate() {
        lines.push((t, Rect::new(100.0, 150.0 + i as f32 * 30.0, 380.0, 20.0)));
    }
    for (i, t) in right.iter().enumerate() {
        lines.push((t, Rect::new(520.0, 150.0 + i as f32 * 30.0, 380.0, 20.0)));
    }
    // Feed them in a scrambled, row-major order.
    lines.swap(1, 5);
    let (ocr, _) = ocr_with(lines);
    let px = white(1000, 400);
    let layer = ocr.recognize(&OcrRequest::new(ImageRef::new(&px, 1000, 400, 4000).unwrap()).with_options(no_refine())).unwrap();
    let text = layer.text();
    assert_eq!(
        text,
        "A Title Across Both Columns\nleft one left two left three left four\nright one right two right three right four"
    );
}

#[test]
fn hyphenated_line_breaks_join_when_copying() {
    let (ocr, _) = ocr_with(vec![
        ("an exam-", Rect::new(10.0, 10.0, 200.0, 20.0)),
        ("ple of well-known text", Rect::new(10.0, 40.0, 200.0, 20.0)),
    ]);
    let px = white(300, 100);
    let layer = ocr.recognize(&OcrRequest::new(ImageRef::new(&px, 300, 100, 1200).unwrap()).with_options(no_refine())).unwrap();
    assert!(layer.blocks[0].lines[0].hyphenated);
    assert_eq!(layer.text(), "an example of well-known text");
    // Selecting only up to the hyphenated word keeps the hyphen.
    let a = WordRef { block: 0, line: 0, word: 0 };
    let b = WordRef { block: 0, line: 0, word: 1 };
    assert_eq!(layer.text_range(a, b), "an exam-");
    let c = WordRef { block: 0, line: 1, word: 1 };
    assert_eq!(layer.text_range(b, c), "example of");
}

#[test]
fn cjk_lines_join_without_spaces() {
    let (ocr, _) = ocr_with(vec![("你好", Rect::new(10.0, 10.0, 60.0, 30.0)), ("世界", Rect::new(10.0, 45.0, 60.0, 30.0))]);
    let px = white(100, 100);
    let layer = ocr.recognize(&OcrRequest::new(ImageRef::new(&px, 100, 100, 400).unwrap()).with_options(no_refine())).unwrap();
    assert_eq!(layer.text(), "你好世界");
}

#[test]
fn region_and_transform_are_applied() {
    let (ocr, _) = ocr_with(vec![("hello world", Rect::new(0.0, 0.0, 100.0, 20.0))]);
    let px = white(400, 400);
    let img = ImageRef::new(&px, 400, 400, 1600).unwrap();
    let opts = OcrOptions { region: Some(Rect::new(100.0, 50.0, 200.0, 200.0)), ..no_refine() };
    let layer = ocr.recognize(&OcrRequest::new(img).with_options(opts.clone())).unwrap();
    let q = layer.blocks[0].lines[0].quad;
    assert_eq!(q.0[0], Point::new(100.0, 50.0));
    // Page space: 400 px = 200 pt, PDF y-up.
    let t = Affine::image_to_pdf(400, 400, [0.0, 0.0, 200.0, 200.0]);
    let layer = ocr.recognize(&OcrRequest::new(img).with_options(opts).with_transform(t)).unwrap();
    assert_eq!(layer.space, Space::Page);
    let p = layer.blocks[0].lines[0].quad.0[0];
    assert!((p.x - 50.0).abs() < 1e-3 && (p.y - 175.0).abs() < 1e-3, "{p:?}");
}

#[test]
fn json_is_stable_and_round_trips() {
    let (ocr, _) = ocr_with(vec![("Grüße 123", Rect::new(1.0 / 3.0, 2.0, 50.0, 10.0))]);
    let px = white(100, 50);
    let layer = ocr.recognize(&OcrRequest::new(ImageRef::new(&px, 100, 50, 400).unwrap()).with_options(no_refine())).unwrap();
    let json = layer.to_json();
    assert!(json.contains("\"schema\":1"));
    assert!(json.contains("[0.33,2.0]"), "{json}");
    assert!(json.contains("\"direction\":\"ltr\""));
    assert!(json.contains("\"range\":[6,9]"));
    let back = TextLayer::from_json(&json).unwrap();
    assert_eq!(back.to_json(), json);
}

#[test]
fn hash_ignores_stride_padding() {
    let (w, h) = (3u32, 2u32);
    let tight: Vec<u8> = (0..w * h * 4).map(|i| i as u8).collect();
    let mut padded = Vec::new();
    for y in 0..h as usize {
        padded.extend_from_slice(&tight[y * 12..y * 12 + 12]);
        padded.extend_from_slice(&[9, 9, 9, 9]);
    }
    let a = image_hash(&ImageRef::new(&tight, w, h, 12).unwrap());
    let b = image_hash(&ImageRef::new(&padded, w, h, 16).unwrap());
    assert_eq!(a, b);
    let o1 = OcrOptions::default();
    let o2 = OcrOptions { quality: Quality::Fast, ..Default::default() };
    assert_ne!(cache_key(&a, &o1, "x"), cache_key(&a, &o2, "x"));
}

#[test]
fn bgra_conversion() {
    // One opaque blue pixel and one half-transparent premultiplied red pixel.
    let bgra = [255u8, 0, 0, 255, 0, 0, 128, 128];
    let img = OwnedImage::from_bgra(&bgra, 2, 1, 8, true).unwrap();
    assert_eq!(&img.data[..4], &[0, 0, 255, 255]);
    assert_eq!(&img.data[4..], &[255, 0, 0, 128]);
}

#[test]
fn cancelled_requests_fail_fast() {
    let (ocr, _) = ocr_with(vec![("x y", Rect::new(0.0, 0.0, 10.0, 10.0))]);
    let px = white(10, 10);
    let c = CancelToken::new();
    c.cancel();
    let r = ocr.recognize_cancellable(&OcrRequest::new(ImageRef::new(&px, 10, 10, 40).unwrap()), &c);
    assert_eq!(r.unwrap_err(), OcrError::Cancelled);
}

#[test]
fn spawn_runs_in_background() {
    let (ocr, calls) = ocr_with(vec![("background job", Rect::new(0.0, 0.0, 100.0, 20.0))]);
    let img = OwnedImage::new(white(200, 50), 200, 50).unwrap();
    let task = ocr.spawn(img, None, no_refine());
    let layer = task.wait().unwrap();
    assert_eq!(layer.text(), "background job");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn low_confidence_and_junk_are_dropped() {
    struct Junk;
    impl Engine for Junk {
        fn id(&self) -> &str {
            "junk"
        }
        fn recognize(&self, _: ImageRef<'_>, _: &OcrOptions, _: &CancelToken) -> Result<Vec<RawLine>, OcrError> {
            let q = Quad::from_rect(Rect::new(0.0, 0.0, 50.0, 10.0));
            let line = |t: &str, c: f32| RawLine { quad: q, confidence: c, words: vec![RawWord { text: t.into(), quad: q, confidence: c }] };
            Ok(vec![line("~~", 0.99), line("ghost", 0.2), line("ab", 0.6), line("real", 0.9)])
        }
    }
    let ocr = Ocr::new().with_engine(Junk);
    let px = white(60, 20);
    let layer = ocr.recognize(&OcrRequest::new(ImageRef::new(&px, 60, 20, 240).unwrap()).with_options(no_refine())).unwrap();
    assert_eq!(layer.text(), "real");
}

#[test]
fn rotated_page_reads_in_text_order() {
    // A page turned 90 degrees clockwise: lines run downwards, stacked right to left.
    let q = |x: f32| Quad([Point::new(x + 20.0, 10.0), Point::new(x + 20.0, 200.0), Point::new(x, 200.0), Point::new(x, 10.0)]);
    struct Rot(Vec<(String, Quad)>);
    impl Engine for Rot {
        fn id(&self) -> &str {
            "rot"
        }
        fn recognize(&self, _: ImageRef<'_>, _: &OcrOptions, _: &CancelToken) -> Result<Vec<RawLine>, OcrError> {
            Ok(self.0.iter().map(|(t, q)| RawLine { quad: *q, confidence: 0.9, words: vec![RawWord { text: t.clone(), quad: *q, confidence: 0.9 }] }).collect())
        }
    }
    let ocr = Ocr::new().with_engine(Rot(vec![("second".into(), q(50.0)), ("first".into(), q(80.0)), ("third".into(), q(20.0))]));
    let px = white(120, 220);
    let layer = ocr.recognize(&OcrRequest::new(ImageRef::new(&px, 120, 220, 480).unwrap()).with_options(no_refine())).unwrap();
    assert_eq!(layer.text(), "first second third");
}
