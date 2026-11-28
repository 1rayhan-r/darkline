#![no_main]
use libfuzzer_sys::fuzz_target;
use reader_core::Document;
use reader_ops::inspect::Inspector;
use reader_ops::Bytes;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

fuzz_target!(|data: &[u8]| {
    if data.len() > 2 * 1024 * 1024 {
        return;
    }
    if let Ok(doc) = Document::from_bytes(data.to_vec(), None) {
        let n = doc.page_count();
        let _ = doc.info();
        let _ = doc.outline();
        let _ = doc.structure_headings();
        let _ = doc.page_sizes_quick(&[0, 1]);
        for i in 0..n.min(8) {
            let _ = doc.page_size(i);
            let _ = doc.links(i);
        }
    }
    if let Ok(insp) = Inspector::open(Arc::new(Bytes::Owned(data.to_vec())), None) {
        let n = insp.page_count();
        let _ = insp.summary();
        let _ = insp.security();
        let _ = insp.outline();
        let _ = insp.layers();
        let _ = insp.form();
        let atts = insp.attachments();
        for i in 0..atts.len().min(4) {
            let _ = insp.attachment_bytes(i);
        }
        let pages: Vec<usize> = (0..n.min(4)).collect();
        if !pages.is_empty() {
            let _ = insp.fonts(&pages);
            let _ = insp.image_objects(&pages);
        }
        let seen = Mutex::new(HashSet::new());
        for i in 0..n.min(4) {
            let _ = insp.page_facts(i);
            let _ = insp.annotations(i);
            let _ = insp.links(i);
            let _ = insp.page_images(i, None, &seen);
        }
    }
});
