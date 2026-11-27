//! Broken and hostile files (corpus/bench/broken, from the engine benchmark): opening, rendering
//! and extracting text must fail cleanly or finish quickly, never panic or run away.

use reader_core::{CancelToken, Document, RenderRequest};
use std::time::{Duration, Instant};

#[test]
fn broken_files_fail_cleanly_and_quickly() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/bench/broken");
    let Ok(entries) = std::fs::read_dir(&dir) else { return };
    for e in entries.flatten() {
        let path = e.path();
        let t0 = Instant::now();
        let Ok(doc) = Document::open(&path) else { continue };
        let n = doc.page_count().min(3);
        for p in 0..n {
            let _ = doc.render(&RenderRequest::page(p, 1.0), &CancelToken::new());
            let _ = doc.text_page(p);
        }
        let took = t0.elapsed();
        assert!(took < Duration::from_secs(5), "{} took {took:?}", path.display());
    }
}

#[test]
fn hostile_content_stops_at_the_budget() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/bench/broken/flate_bomb_200mb_ops.pdf");
    let Ok(doc) = Document::open(&path) else { return };
    let bm = doc.render(&RenderRequest::page(0, 1.0), &CancelToken::new()).unwrap();
    assert!(bm.truncated, "200 MB of drawing operations should stop at the drawing budget");
}

#[test]
fn cancel_stops_a_render_mid_page() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/map_sf_north.pdf");
    let Ok(doc) = Document::open(&path) else { return };
    // The whole render first, for scale: on a loaded machine both take longer together.
    let t0 = Instant::now();
    doc.render(&RenderRequest::page(0, 2.0), &CancelToken::new()).unwrap();
    let full = t0.elapsed();
    let cancel = CancelToken::new();
    let c2 = cancel.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(5));
        c2.cancel();
        Instant::now()
    });
    let r = doc.render(&RenderRequest::page(0, 2.0), &cancel);
    let end = Instant::now();
    // From the cancel, not the start: the cancelling thread can wake late.
    let took = end.saturating_duration_since(t.join().unwrap());
    assert!(r.is_err(), "the render should report cancellation");
    assert!(took < full / 2 || took < Duration::from_millis(20), "stopped {took:?} after the cancel; a whole render took {full:?}");
}

#[test]
fn a_page_tree_listing_itself_renders_the_pages_it_has() {
    // The root's /Kids holds the root itself and one page; /Count 2 agrees with the two kids.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/bench/broken/cyclic_page_tree.pdf");
    let Ok(doc) = Document::open(&path) else { return };
    assert_eq!(doc.page_count(), 1);
    assert_eq!(doc.page_sizes().len(), 1);
    for i in 0..doc.page_count() {
        doc.render(&RenderRequest::page(i, 1.0), &CancelToken::new()).unwrap();
        doc.text_page(i).unwrap();
    }
    assert!(doc.render(&RenderRequest::page(1, 1.0), &CancelToken::new()).is_err());
}