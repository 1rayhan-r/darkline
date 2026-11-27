//! Real engines on a small fixture. Skipped when the engine or its models are
//! not available (PP-OCR models: scripts/fetch-models.sh).

use reader_ocr::*;

fn fixture() -> (Vec<u8>, u32, u32) {
    let img = image::open(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/two-lines.png")).unwrap().to_rgba8();
    let (w, h) = img.dimensions();
    (img.into_raw(), w, h)
}

fn check(engine: impl Engine + 'static) {
    let (px, w, h) = fixture();
    let ocr = Ocr::new().with_engine(engine);
    let layer = ocr.recognize(&OcrRequest::new(ImageRef::new(&px, w, h, w as usize * 4).unwrap())).unwrap();
    // Three lines, one paragraph: joined with spaces, the hyphenated break joined.
    assert_eq!(layer.text(), "Selectable text inside images, like any other text. Copy works across hyphenated lines.");
text. Copy works across hyphen- ated lines.".replace("hyphen- ated", "hyphenated").replace("\ntext.", " text."));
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
