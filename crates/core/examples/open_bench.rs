//! Time opening documents: `Document::open`, the first page's size, the first page's render at
//! 1x, every page's size (the page-tree walk a lazy open defers), and every page looked up one
//! by one on a fresh document (as a search going page by page does). Median of N runs.
//!   cargo run --release -p reader-core --example open_bench -- [-n 5] FILE...

use reader_core::{CancelToken, Document, RenderRequest};
use std::time::Instant;

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut runs = 5;
    if args.first().map(String::as_str) == Some("-n") {
        runs = args[1].parse().expect("-n N");
        args.drain(..2);
    }
    println!("{:>9} {:>9} {:>9} {:>9} {:>9} {:>7}  file", "open ms", "size0 ms", "page0 ms", "sizes ms", "each ms", "pages");
    for f in &args {
        let mut t = [Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new()];
        let mut pages = 0;
        for _ in 0..runs {
            let t0 = Instant::now();
            let doc = match Document::open(f) {
                Ok(d) => d,
                Err(e) => {
                    println!("{f}: {e}");
                    break;
                }
            };
            t[0].push(t0.elapsed().as_secs_f64() * 1000.0);
            let t1 = Instant::now();
            let _ = doc.page_size(0);
            t[1].push(t1.elapsed().as_secs_f64() * 1000.0);
            let t2 = Instant::now();
            let _ = doc.render(&RenderRequest::page(0, 1.0), &CancelToken::new());
            t[2].push(t2.elapsed().as_secs_f64() * 1000.0);
            let t3 = Instant::now();
            pages = doc.page_sizes().len();
            t[3].push(t3.elapsed().as_secs_f64() * 1000.0);
            let fresh = Document::open(f).expect("reopen");
            let t4 = Instant::now();
            for i in 0..fresh.page_count() {
                let _ = fresh.page_size(i);
            }
            t[4].push(t4.elapsed().as_secs_f64() * 1000.0);
        }
        let med = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            v.get(v.len() / 2).copied().unwrap_or(f64::NAN)
        };
        let [a, b, c, d, e] = &mut t;
        println!("{:9.2} {:9.3} {:9.2} {:9.2} {:9.2} {:7}  {f}", med(a), med(b), med(c), med(d), med(e), pages);
    }
}
