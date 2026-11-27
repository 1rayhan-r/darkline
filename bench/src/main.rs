//! In-process timings of reader-core, one JSON object on stdout per run. `bench/run.py` starts
//! a fresh process for every repetition and does the statistics; see docs/benchmarks.md.
//!
//!   reader-bench open FILE                       open, page sizes, first page preview and 2x
//!   reader-bench render FILE PAGE SCALE          whole page (scale <= 2) or a centre tile (> 2)
//!   reader-bench text FILE PAGES                 text layer per page (`1-5,9`)
//!   reader-bench search FILE QUERY [FROM]        whole-document search, twice (cold, then warm),
//!                                                with the first hit and the first from page FROM
//!   reader-bench type FILE QUERY                 search each prefix of QUERY, as typing does
//!   reader-bench find FILE QUERY [FROM]          the text index (Document::find, all cores, from page
//!                                                FROM as the app does): cold, then warm
//!   reader-bench findtype FILE QUERY [FROM]      each prefix through the index, on a cold document
//!                                                and again once it is indexed
//!   reader-bench pages FILE N                    first N pages at 2x one after another (memory)

use reader_core::{CancelToken, Document, FindEvent, FindRequest, PixelRect, Query, RenderRequest, SearchOptions, TILE};
use std::time::Instant;

fn ms(t: Instant) -> f64 {
    (t.elapsed().as_secs_f64() * 1e6).round() / 1e3
}

fn die(msg: impl std::fmt::Display) -> ! {
    println!("{{\"error\":{:?}}}", msg.to_string());
    std::process::exit(1)
}

/// Physical footprint now and its peak so far, in MB (macOS `phys_footprint`, what Activity
/// Monitor and jetsam count).
#[cfg(target_os = "macos")]
fn footprint() -> (f64, f64) {
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is a writable rusage_info_v4, the flavour asked for.
    let ok = unsafe { libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V4, (&raw mut info).cast()) };
    if ok != 0 {
        return (0.0, 0.0);
    }
    (info.ri_phys_footprint as f64 / 1048576.0, info.ri_lifetime_max_phys_footprint as f64 / 1048576.0)
}

#[cfg(not(target_os = "macos"))]
fn footprint() -> (f64, f64) {
    (0.0, 0.0)
}

/// One whole-document search: total ms, first hit ms, first hit at or after page `from` ms, hits.
fn search_once(doc: &Document, q: &str, from: usize, c: &CancelToken) -> (f64, Option<f64>, Option<f64>, usize) {
    let t = Instant::now();
    let (mut hits, mut first, mut near) = (0usize, None, None);
    doc.search(q, SearchOptions::default(), 0..doc.page_count(), c, |p, h| {
        if !h.is_empty() {
            first.get_or_insert_with(|| ms(t));
            if p >= from {
                near.get_or_insert_with(|| ms(t));
            }
        }
        hits += h.len();
        true
    })
    .unwrap_or_else(|e| die(e));
    (ms(t), first, near, hits)
}

/// One search through the text index: total ms, first hit ms, hits, pages interpreted.
fn find_once(doc: &Document, q: &str, from: usize, c: &CancelToken) -> (f64, Option<f64>, usize, usize) {
    let query = Query::new(q, SearchOptions::default()).unwrap_or_else(|e| die(e));
    let req = FindRequest { start: from, ..FindRequest::new(query) };
    let t = Instant::now();
    let mut first = None;
    let s = doc
        .find(&req, c, |e| {
            if let FindEvent::Page(_) = e {
                first.get_or_insert_with(|| ms(t));
            }
            true
        })
        .unwrap_or_else(|e| die(e));
    (ms(t), first, s.progress.hits, s.pages_extracted)
}

fn o(v: Option<f64>) -> String {
    v.map_or("null".into(), |v| v.to_string())
}

fn open(path: &str) -> (Document, f64) {
    let t = Instant::now();
    let doc = Document::open(path).unwrap_or_else(|e| die(e));
    (doc, ms(t))
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let arg = |i: usize| a.get(i).cloned().unwrap_or_else(|| die("missing argument"));
    let c = CancelToken::new();
    match arg(1).as_str() {
        "open" => {
            let (doc, open_ms) = open(&arg(2));
            let t = Instant::now();
            let sizes = doc.page_sizes();
            let sizes_ms = ms(t);
            let s = sizes[0];
            // What the app shows first: the ~640 px preview, then 1024 px tiles at 2x.
            let t = Instant::now();
            let pre = doc.render(&RenderRequest::page(0, (640.0 / s.w.max(s.h)).clamp(0.2, 1.5)), &c).unwrap_or_else(|e| die(e));
            let preview_ms = ms(t);
            let t = Instant::now();
            let tile = doc.render(&RenderRequest::page(0, 2.0).region(PixelRect::new(0, 0, TILE, TILE)), &c).unwrap_or_else(|e| die(e));
            let tile_ms = ms(t);
            let t = Instant::now();
            let full = doc.render(&RenderRequest::page(0, 2.0).threads(8), &c).unwrap_or_else(|e| die(e));
            let full_ms = ms(t);
            println!(
                "{{\"open_ms\":{open_ms},\"pages\":{},\"sizes_ms\":{sizes_ms},\"preview_ms\":{preview_ms},\"first_tile_2x_ms\":{tile_ms},\"page_2x_mt8_ms\":{full_ms},\"page_px\":[{},{}],\"preview_px\":[{},{}],\"truncated\":{},\"tile_px\":[{},{}]}}",
                sizes.len(), full.width, full.height, pre.width, pre.height, full.truncated || tile.truncated, tile.width, tile.height
            );
        }
        "render" => {
            let (doc, _) = open(&arg(2));
            let page: usize = arg(3).parse().unwrap_or_else(|_| die("page"));
            let scale: f32 = arg(4).parse().unwrap_or_else(|_| die("scale"));
            let size = doc.page_size(page).unwrap_or_else(|e| die(e));
            if scale <= 2.0 {
                // Whole page, as the CLI and the preview path render it: first (parses the page) then again.
                let t = Instant::now();
                let b = doc.render(&RenderRequest::page(page, scale), &c).unwrap_or_else(|e| die(e));
                let first = ms(t);
                let t = Instant::now();
                doc.render(&RenderRequest::page(page, scale), &c).unwrap_or_else(|e| die(e));
                let again = ms(t);
                println!("{{\"kind\":\"page\",\"first_ms\":{first},\"again_ms\":{again},\"px\":[{},{}],\"truncated\":{}}}", b.width, b.height, b.truncated);
            } else {
                // Zoomed in: 1024 px tiles at the page's centre, as the app asks for them. The first
                // records the page's display list at this scale; the rest draw from it.
                let (fw, fh) = RenderRequest::full_pixels(size, scale);
                let (cols, rows) = (fw.div_ceil(TILE), fh.div_ceil(TILE));
                let tiles: Vec<(u32, u32)> = (0..6).map(|i| ((cols / 2 + i % 3).min(cols - 1), (rows / 2 + i / 3).min(rows - 1))).collect();
                let mut list = Vec::new();
                let mut trunc = false;
                for &(col, row) in &tiles {
                    let t = Instant::now();
                    let b = doc.render(&RenderRequest::page(page, scale).region(PixelRect::new(col * TILE, row * TILE, TILE, TILE)), &c).unwrap_or_else(|e| die(e));
                    trunc |= b.truncated;
                    list.push(ms(t));
                }
                let mut direct = RenderRequest::page(page, scale).region(PixelRect::new(tiles[0].0 * TILE, tiles[0].1 * TILE, TILE, TILE));
                direct.display_list = false;
                let t = Instant::now();
                doc.render(&direct, &c).unwrap_or_else(|e| die(e));
                let direct_ms = ms(t);
                let rest = &list[1..];
                let mut sorted = rest.to_vec();
                sorted.sort_by(f64::total_cmp);
                println!(
                    "{{\"kind\":\"tile\",\"first_ms\":{},\"list_tile_ms\":{},\"direct_tile_ms\":{direct_ms},\"tiles\":[{},{}],\"list_mb\":{:.1},\"truncated\":{trunc}}}",
                    list[0], sorted[sorted.len() / 2], cols, rows, reader_core::display_list_usage().0 as f64 / 1048576.0
                );
            }
        }
        "text" => {
            let (doc, _) = open(&arg(2));
            let pages = reader_core::parse_page_range(&arg(3), doc.page_count()).unwrap_or_else(|e| die(e));
            let mut out = Vec::new();
            for p in pages {
                let t = Instant::now();
                let tp = doc.text_page(p).unwrap_or_else(|e| die(e));
                out.push(format!("{{\"page\":{},\"ms\":{},\"chars\":{}}}", p + 1, ms(t), tp.chars.len()));
            }
            println!("{{\"pages\":[{}]}}", out.join(","));
        }
        "search" => {
            let (doc, open_ms) = open(&arg(2));
            let q = arg(3);
            let from: usize = a.get(4).and_then(|s| s.parse::<usize>().ok()).map_or(0, |p| p.saturating_sub(1));
            let (f0, _) = footprint();
            let (cold, first, near, hits) = search_once(&doc, &q, from, &c);
            let (f1, peak) = footprint();
            let (warm, wfirst, wnear, _) = search_once(&doc, &q, from, &c);
            println!(
                "{{\"open_ms\":{open_ms},\"ms\":{cold},\"first_hit_ms\":{},\"first_hit_from_ms\":{},\"warm_ms\":{warm},\"warm_first_hit_ms\":{},\"warm_first_hit_from_ms\":{},\"hits\":{hits},\"pages\":{},\"from\":{},\"footprint_before_mb\":{f0:.1},\"footprint_after_mb\":{f1:.1},\"footprint_peak_mb\":{peak:.1}}}",
                o(first), o(near), o(wfirst), o(wnear), doc.page_count(), from + 1
            );
        }
        "type" => {
            // Each keystroke starts a new whole-document search for the longer query, as the app does.
            let (doc, _) = open(&arg(2));
            let q = arg(3);
            let chars: Vec<char> = q.chars().collect();
            let mut out = Vec::new();
            for n in 1..=chars.len() {
                let prefix: String = chars[..n].iter().collect();
                let (total, first, _, hits) = search_once(&doc, &prefix, 0, &c);
                out.push(format!("{{\"query\":{prefix:?},\"ms\":{total},\"first_hit_ms\":{},\"hits\":{hits}}}", o(first)));
            }
            let (_, peak) = footprint();
            println!("{{\"keystrokes\":[{}],\"footprint_peak_mb\":{peak:.1}}}", out.join(","));
        }
        "find" => {
            let (doc, open_ms) = open(&arg(2));
            let q = arg(3);
            let from: usize = a.get(4).and_then(|s| s.parse::<usize>().ok()).map_or(0, |p| p.saturating_sub(1));
            let (f0, _) = footprint();
            let (cold, first, hits, extracted) = find_once(&doc, &q, from, &c);
            let (f1, peak) = footprint();
            let (mut warm, mut wfirst) = (Vec::new(), Vec::new());
            for _ in 0..5 {
                let (w, wf, _, _) = find_once(&doc, &q, from, &c);
                warm.push(w);
                wfirst.extend(wf);
            }
            warm.sort_by(f64::total_cmp);
            wfirst.sort_by(f64::total_cmp);
            let wfirst = wfirst.get(wfirst.len() / 2).copied();
            let (f2, peak2) = footprint();
            println!(
                "{{\"open_ms\":{open_ms},\"ms\":{cold},\"first_hit_ms\":{},\"warm_ms\":{},\"warm_first_hit_ms\":{},\"hits\":{hits},\"pages_extracted\":{extracted},\"pages\":{},\"from\":{},\"footprint_before_mb\":{f0:.1},\"footprint_after_mb\":{f1:.1},\"footprint_warm_mb\":{f2:.1},\"footprint_peak_mb\":{:.1}}}",
                o(first), warm[warm.len() / 2], o(wfirst), doc.page_count(), from + 1, peak.max(peak2)
            );
        }
        "findtype" => {
            let path = arg(2);
            let q = arg(3);
            let from: usize = a.get(4).and_then(|s| s.parse::<usize>().ok()).map_or(0, |p| p.saturating_sub(1));
            let chars: Vec<char> = q.chars().collect();
            let mut out = Vec::new();
            for pass in ["cold", "warm"] {
                // Cold: a fresh document, as when the user types into a just-opened file.
                let doc = open(&path).0;
                if pass == "warm" {
                    find_once(&doc, &q, from, &c);
                }
                let mut keys = Vec::new();
                for n in 1..=chars.len() {
                    let prefix: String = chars[..n].iter().collect();
                    let (total, first, hits, extracted) = find_once(&doc, &prefix, from, &c);
                    keys.push(format!("{{\"query\":{prefix:?},\"ms\":{total},\"first_hit_ms\":{},\"hits\":{hits},\"pages_extracted\":{extracted}}}", o(first)));
                }
                out.push(format!("\"{pass}\":[{}]", keys.join(",")));
            }
            let (_, peak) = footprint();
            println!("{{{},\"footprint_peak_mb\":{peak:.1}}}", out.join(","));
        }
        "pages" => {
            let (doc, _) = open(&arg(2));
            let n: usize = arg(3).parse().unwrap_or(100);
            let t = Instant::now();
            let n = n.min(doc.page_count());
            for p in 0..n {
                doc.render(&RenderRequest::page(p, 2.0), &c).unwrap_or_else(|e| die(e));
            }
            println!("{{\"pages\":{n},\"ms\":{}}}", ms(t));
        }
        other => die(format!("unknown command {other}")),
    }
}
