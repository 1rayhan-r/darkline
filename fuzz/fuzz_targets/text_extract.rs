#![no_main]
use libfuzzer_sys::fuzz_target;
use reader_core::Document;

fuzz_target!(|data: &[u8]| {
    if data.len() > 2 * 1024 * 1024 {
        return;
    }
    let Ok(doc) = Document::from_bytes(data.to_vec(), None) else {
        return;
    };
    let n = doc.page_count();
    for i in 0..n.min(4) {
        if let Ok(tp) = doc.text_page(i) {
            let _ = tp.text();
        }
        let _ = doc.styled_page(i);
        let _ = doc.analyze(i);
    }
});
