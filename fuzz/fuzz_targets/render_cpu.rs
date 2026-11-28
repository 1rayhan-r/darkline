#![no_main]
use libfuzzer_sys::fuzz_target;
use reader_core::{CancelToken, Document, PixelRect, RenderRequest};

fuzz_target!(|data: &[u8]| {
    if data.len() > 2 * 1024 * 1024 {
        return;
    }
    let Ok(doc) = Document::from_bytes(data.to_vec(), None) else {
        return;
    };
    let n = doc.page_count();
    let cancel = CancelToken::new();
    for i in 0..n.min(2) {
        // Direct full-page render at 0.5x (tests dimension capping & direct CPU rasterizer)
        let req = RenderRequest::page(i, 0.5);
        let _ = doc.render(&req, &cancel);
        // Tiled / display-list path on a bounded region
        let tile = RenderRequest::page(i, 1.0).region(PixelRect::new(0, 0, 256, 256));
        let _ = doc.render(&tile, &cancel);
    }
});
