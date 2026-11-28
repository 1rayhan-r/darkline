//! Tiles must line up with a whole-page render pixel for pixel (no seams).

use reader_core::{CancelToken, Document, PixelRect, RenderRequest};

fn corpus(name: &str) -> Option<std::path::PathBuf> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus").join(name);
    p.exists().then_some(p)
}

fn diff(doc: &Document, scale: f32, col: u32, row: u32, full: &reader_core::Bitmap) -> usize {
    let r = PixelRect::new(col * 512, row * 512, 512, 512);
    let t = doc.render(&RenderRequest::page(0, scale).region(r), &CancelToken::new()).unwrap();
    let mut diff = 0;
    for y in 0..t.height {
        for x in 0..t.width {
            let a = ((y * t.width + x) * 4) as usize;
            let b = (((r.y + y) * full.width + r.x + x) * 4) as usize;
            if (t.data[a] as i32 - full.data[b] as i32).abs() > 24 {
                diff += 1;
            }
        }
    }
    diff
}

/// Worker threads keep their own render caches; a thread that rendered something else first
/// must still produce the same pixels.
#[test]
fn tiles_match_across_threads() {
    let Some(path) = corpus("attention.pdf") else { return };
    let doc = Document::open(path).unwrap();
    let scale = 967.0 / 256.0;
    let full = std::thread::scope(|s| s.spawn(|| doc.render(&RenderRequest::page(0, scale), &CancelToken::new()).unwrap()).join().unwrap());
    let worst = std::thread::scope(|s| {
        let a = s.spawn(|| {
            doc.render(&RenderRequest::page(0, 207.0 / 256.0), &CancelToken::new()).unwrap();
            diff(&doc, scale, 1, 3, &full)
        });
        let b = s.spawn(|| diff(&doc, scale, 0, 3, &full));
        let c = s.spawn(|| {
            doc.render(&RenderRequest::page(1, 2.0), &CancelToken::new()).unwrap();
            diff(&doc, scale, 2, 4, &full)
        });
        [a.join().unwrap(), b.join().unwrap(), c.join().unwrap()]
    });
    eprintln!("across threads: {worst:?}");
    assert!(worst.iter().all(|d| *d < 50), "tiles differ across threads: {worst:?}");
}

#[test]
fn tiles_match_full_render() {
    let Some(path) = corpus("attention.pdf") else { return };
    let doc = Document::open(path).unwrap();
    let scale = 967.0 / 256.0;
    let c = CancelToken::new();
    let full = doc.render(&RenderRequest::page(0, scale), &c).unwrap();
    let mut worst = 0usize;
    for (col, row) in [(0u32, 3u32), (1, 3), (1, 0), (2, 4)] {
        let r = PixelRect::new(col * 512, row * 512, 512, 512);
        let t = doc.render(&RenderRequest::page(0, scale).region(r), &c).unwrap();
        let mut diff = 0;
        for y in 0..t.height {
            for x in 0..t.width {
                let a = ((y * t.width + x) * 4) as usize;
                let b = (((r.y + y) * full.width + r.x + x) * 4) as usize;
                if (t.data[a] as i32 - full.data[b] as i32).abs() > 24 {
                    diff += 1;
                }
            }
        }
        eprintln!("tile {col},{row}: {diff} differing pixels");
        worst = worst.max(diff);
    }
    assert!(worst < 50, "tiles differ from the full render: {worst} pixels");
}
