#![no_main]
use libfuzzer_sys::fuzz_target;
use reader_core::Document;
use reader_ops::edit::{self, Op, SaveMode, SaveOptions};
use reader_ops::Bytes;
use std::sync::Arc;

fuzz_target!(|data: &[u8]| {
    if data.len() > 2 * 1024 * 1024 {
        return;
    }
    let Ok(mut doc) = edit::open(Arc::new(Bytes::Owned(data.to_vec())), None, None) else {
        return;
    };
    // 1. Full rewrite round-trip
    let rewrite_opts = SaveOptions {
        mode: SaveMode::Rewrite,
        ..Default::default()
    };
    if let Ok(out) = doc.to_bytes(&rewrite_opts) {
        if let Ok(reopened) = Document::from_bytes(out, None) {
            let n = reopened.page_count();
            if n > 0 {
                let _ = reopened.page_size(0);
            }
        }
    }
    // 2. Apply a trivial metadata edit and incremental save round-trip
    let op = Op::SetMetadata {
        changes: vec![("Title".to_string(), Some("fuzz".to_string()))],
        clear: false,
        strip_xmp: false,
    };
    if doc.apply(op).is_ok() {
        let inc_opts = SaveOptions {
            mode: SaveMode::Incremental,
            ..Default::default()
        };
        if let Ok(out) = doc.to_bytes(&inc_opts) {
            let _ = Document::from_bytes(out, None);
        }
    }
});
