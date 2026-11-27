//! Tile timings with and without display lists, and their pixel agreement.
//!   cargo run --release -p reader-core --example tile_bench -- FILE [PAGE] [SCALE]

use reader_core::{CancelToken, Document, PixelRect, RenderRequest, TILE};
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let doc = Document::open(&a[1]).expect("open");
    let page: usize = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
    let scale: f32 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(8.0);
    let c = CancelToken::new();
    let size = doc.page_size(page).unwrap();
    let t = Instant::now();
    let pre = doc.render(&RenderRequest::page(page, 640.0 / size.w.max(size.h)), &c).unwrap();
    println!("preview {}x{}: {:.1} ms", pre.width, pre.height, t.elapsed().as_secs_f64() * 1e3);
    for threads in [0u16, 8] {
        let t = Instant::now();
        let full = doc.render(&RenderRequest::page(page, 2.0).threads(threads), &c).unwrap();
        println!("whole page at 2x, {threads} raster threads: {}x{} {:.1} ms{}", full.width, full.height, t.elapsed().as_secs_f64() * 1e3, if full.truncated { " (TRUNCATED at the drawing budget)" } else { "" });
    }
    let (fw, fh) = RenderRequest::full_pixels(size, scale);
    let cols = fw.div_ceil(TILE);
    let rows = fh.div_ceil(TILE);
    // Tiles near the middle of the page.
    let tiles: Vec<(u32, u32)> = (0..6).map(|i| ((cols / 2 + i % 3).min(cols - 1), (rows / 2 + i / 3).min(rows - 1))).collect();
    for (label, list) in [("direct", false), ("display list", true)] {
        let mut times = Vec::new();
        for &(col, row) in &tiles {
            let mut req = RenderRequest::page(page, scale).region(PixelRect::new(col * TILE, row * TILE, TILE, TILE));
            req.display_list = list;
            let t = Instant::now();
            doc.render(&req, &c).unwrap();
            times.push(t.elapsed().as_secs_f64() * 1e3);
        }
        println!("{label}: tiles at {scale}x: first {:.1} ms, then {:?}", times[0], times[1..].iter().map(|t| (t * 10.0).round() / 10.0).collect::<Vec<_>>());
    }
    let mut worst = 0usize;
    for &(col, row) in &tiles {
        let r = PixelRect::new(col * TILE, row * TILE, TILE, TILE);
        let mut d = RenderRequest::page(page, scale).region(r);
        d.display_list = false;
        let a = doc.render(&d, &c).unwrap();
        let b = doc.render(&RenderRequest::page(page, scale).region(r), &c).unwrap();
        let diff = a.data.chunks(4).zip(b.data.chunks(4)).filter(|(x, y)| x.iter().zip(y.iter()).any(|(p, q)| (*p as i32 - *q as i32).abs() > 24)).count();
        worst = worst.max(diff);
    }
    let (bytes, n) = reader_core::display_list_usage();
    println!("pixels differing between direct and display-list tiles (worst tile): {worst}; lists: {n}, {:.1} MB", bytes as f64 / 1048576.0);
}
