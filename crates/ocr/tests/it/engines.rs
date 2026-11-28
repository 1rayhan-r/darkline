//! Real engines on a small fixture. Skipped when the engine or its models are
//! not available (PP-OCR models: scripts/fetch-models.sh).

use reader_ocr::*;

fn fixture() -> (Vec<u8>, u32, u32) {
    let img = image::open(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/two-lines.png")).unwrap().to_rgba8();
    let (w, h) = img.dimensions();
    (img.into_raw(), w, h)
}

#[allow(dead_code)]
fn check(engine: impl Engine + 'static) {
    let (px, w, h) = fixture();
    let ocr = Ocr::new().with_engine(engine);
    let layer = ocr.recognize(&OcrRequest::new(ImageRef::new(&px, w, h, w as usize * 4).unwrap())).unwrap();
    // Three lines, one paragraph: joined with spaces, the hyphenated break joined.
    assert_eq!(layer.text(), "Selectable text inside images, like any other text. Copy works across hyphenated lines.");
    // Every word box sits inside the image and has some width.
    for (_, wd) in layer.words() {
        let b = wd.quad.bounds();
        assert!(b.width > 2.0 && b.x >= 0.0 && b.right() <= w as f32 + 1.0, "{wd:?}");
    }
}

#[cfg(feature = "paddle")]
#[test]
fn paddle_reads_fixture() {
    match paddle::PaddleEngine::from_models_dir(&default_models_dir()) {
        Ok(e) => check(e),
        Err(e) => eprintln!("skipped: {e}"),
    }
}

#[cfg(all(feature = "vision", target_vendor = "apple"))]
#[test]
fn vision_reads_fixture() {
    check(vision::VisionEngine::new());
}

#[cfg(all(feature = "windows", windows))]
#[test]
fn windows_reads_fixture() {
    if windows::WindowsEngine::available() {
        check(windows::WindowsEngine::new());
    } else {
        eprintln!("skipped: no Windows OCR language installed");
    }
}

/// An image too large for Windows' recognizer (over 10000 px a side) is scaled down for it, and
/// the boxes come back in the image's own pixels.
#[cfg(all(feature = "windows", windows))]
#[test]
fn windows_reads_an_image_over_its_limit() {
    if !windows::WindowsEngine::available() {
        return;
    }
    let (px, w0, h0) = fixture();
    // The fixture twice its size (halved again for Windows), at the left of a canvas 12000 px wide.
    let (w, h, big_w) = (w0 * 2, h0 * 2, 12000u32);
    let mut big = vec![255u8; big_w as usize * h as usize * 4];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let s = ((y / 2) * w0 as usize + x / 2) * 4;
            big[(y * big_w as usize + x) * 4..][..4].copy_from_slice(&px[s..s + 4]);
        }
    }
    let ocr = Ocr::new().with_engine(windows::WindowsEngine::new());
    let layer = ocr.recognize(&OcrRequest::new(ImageRef::new(&big, big_w, h, big_w as usize * 4).unwrap())).unwrap();
    assert!(layer.text().contains("Selectable text"), "{}", layer.text());
    for (_, wd) in layer.words() {
        assert!(wd.quad.bounds().right() <= w as f32 + 4.0, "{wd:?}");
    }
}
