//! PDFium's search on a document, the way Chrome's viewer does it: one page at a time on one
//! thread from the start page, loading each page's text (for comparisons in docs/perf.md).
//!
//! READER_PDFIUM_LIB=/path/libpdfium.so cargo run --release -p reader-core --example pdfium_search -- FILE START QUERY

use pdfium_render::prelude::*;
use std::time::Instant;

fn rss_mb() -> f64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    s.lines().find(|l| l.starts_with("VmRSS:")).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) / 1024.0
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (path, start, query) = (&a[1], a[2].parse::<usize>().unwrap(), &a[3]);
    let lib = std::env::var("READER_PDFIUM_LIB").expect("READER_PDFIUM_LIB");
    let pdfium = Pdfium::new(Pdfium::bind_to_library(lib).unwrap());
    let t0 = Instant::now();
    let doc = pdfium.load_pdf_from_file(path, None).unwrap();
    let n = doc.pages().len() as usize;
    println!("open {:.1} ms, {n} pages, RSS {:.0} MB", t0.elapsed().as_secs_f64() * 1000.0, rss_mb());
    let opts = PdfSearchOptions::new();
    let t0 = Instant::now();
    let (mut hits, mut first) = (0usize, None);
    for k in 0..n {
        let p = (start + k) % n;
        let page = doc.pages().get(p as i32).unwrap();
        let text = page.text().unwrap();
        let s = text.search(query, &opts).unwrap();
        let c = s.iter(PdfSearchDirection::SearchForward).count();
        if c > 0 && first.is_none() {
            first = Some(t0.elapsed());
        }
        hits += c;
    }
    println!(
        "PDFium {query:?}: first hit {:.2} ms, all {:.0} ms, {hits} hits, RSS {:.0} MB",
        first.map_or(f64::NAN, |d| d.as_secs_f64() * 1000.0),
        t0.elapsed().as_secs_f64() * 1000.0,
        rss_mb()
    );
}
