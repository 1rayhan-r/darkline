use crate::image::ImageRef;
use crate::OcrOptions;

/// BLAKE3 hash of an image's pixels (rows only, stride padding ignored) and size.
pub fn image_hash(image: &ImageRef<'_>) -> String {
    let mut h = blake3::Hasher::new();
    h.update(b"reader-ocr/image/v1");
    h.update(&image.width().to_le_bytes());
    h.update(&image.height().to_le_bytes());
    for y in 0..image.height() {
        h.update(image.row(y));
    }
    h.finalize().to_hex().to_string()
}

/// Cache key for a result: the image hash plus everything that changes the
/// output (options and engine/model). Use it to cache [`crate::TextLayer`]s
/// per page or per embedded image. The transform is not part of the key:
/// apply it with [`crate::TextLayer::with_transform`] after a cache hit.
pub fn cache_key(image_hash: &str, options: &OcrOptions, engine: &str) -> String {
    let mut h = blake3::Hasher::new();
    h.update(b"reader-ocr/key/v1");
    h.update(image_hash.as_bytes());
    h.update(engine.as_bytes());
    let mut o = options.clone();
    o.languages.sort();
    h.update(serde_json::to_string(&o).unwrap_or_default().as_bytes());
    h.finalize().to_hex().to_string()
}
