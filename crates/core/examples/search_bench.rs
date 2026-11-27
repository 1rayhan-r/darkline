//! Search timings on one document: cold (no index), index build, warm queries, typing,
//! cancellation and memory.
//!
//! cargo run --release -p reader-core --example search_bench -- FILE [START_PAGE] [QUERY...]

use reader_core::{CancelToken, Document, FindEvent, FindRequest, Query, SearchOptions, SearchOrder};
use std::time::{Duration, Instant};

/// Heap bytes in use (glibc), after returning freed memory to the system.
#[allow(unsafe_code)]
fn heap_mb() -> f64 {
    #[cfg(target_os = "linux")]
    // SAFETY: glibc calls without pointers.
    unsafe {
        libc::malloc_trim(0);
        return libc::mallinfo2().uordblks as f64 / 1048576.0;
    }
    #[allow(unreachable_code)]
    0.0
}

fn rss_mb() -> f64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    s.lines().find(|l| l.starts_with("VmRSS:")).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) / 1024.0
}

struct Run {
    first: Option<Duration>,
    total: Duration,
    hits: usize,
    pages: usize,
    extracted: usize,
    skipped: usize,
}

fn run(doc: &Document, q: &str, opts: SearchOptions, start: usize, build: bool) -> Run {
    let query = Query::new(q, opts).unwrap();
    let threads = std::env::var("SEARCH_THREADS").ok().and_then(|t| t.parse().ok()).unwrap_or(0);
    let req = FindRequest { start, order: SearchOrder::Forward, build_index: build, threads, ..FindRequest::new(query) };
    let t0 = Instant::now();
    let mut first = None;
    let s = doc
        .find(&req, &CancelToken::new(), |e| {
            if let FindEvent::Page(_) = e
                && first.is_none()
            {
                first = Some(t0.elapsed());
            }
            true
        })
        .unwrap();
    Run { first, total: t0.elapsed(), hits: s.progress.hits, pages: s.progress.pages_with_hits, extracted: s.pages_extracted, skipped: s.pages_skipped }
}

fn ms(d: Duration) -> String {
    format!("{:.2}", d.as_secs_f64() * 1000.0)
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = &args[1];
    let start: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut queries: Vec<String> = args.iter().skip(3).cloned().collect();
    if queries.is_empty() {
        queries = vec!["register".into(), "the".into(), "zyxwvut".into()];
    }
    let rss0 = rss_mb();
    let doc = Document::open(path).unwrap();
    if let Some(b) = std::env::var("INDEX_BUDGET").ok().and_then(|b| b.parse().ok()) {
        doc.set_text_index_budget(b);
    }
    let n = doc.page_count();
    println!("{path}: {n} pages, start page {start}, RSS at open {:.0} MB, heap {:.0} MB", rss_mb(), heap_mb());

    // Cold: a fresh document per query, no background build.
    for q in &queries {
        let d = Document::open(path).unwrap();
        let r = run(&d, q, SearchOptions::default(), start, false);
        println!(
            "cold  {q:>12}: first hit {} ms, all {} ms, {} hits on {} pages, {} pages interpreted",
            r.first.map_or("-".into(), ms),
            ms(r.total),
            r.hits,
            r.pages,
            r.extracted
        );
    }

    // Cancellation of a cold search after 20 ms.
    {
        let d = Document::open(path).unwrap();
        let cancel = CancelToken::new();
        let c2 = cancel.clone();
        let h = std::thread::spawn(move || {
            let req = FindRequest { build_index: false, ..FindRequest::new(Query::new("zyxwvut", SearchOptions::default()).unwrap()) };
            let r = d.find(&req, &c2, |_| true);
            (Instant::now(), r.is_err())
        });
        std::thread::sleep(Duration::from_millis(20));
        let t = Instant::now();
        cancel.cancel();
        let (end, err) = h.join().unwrap();
        println!("cancel: returned {} ms after cancel (cancelled: {err})", ms(end.duration_since(t)));
    }

    // Build the index (the first full search does it; time a full extraction).
    let t0 = Instant::now();
    let r = run(&doc, "zyxwvut", SearchOptions::default(), start, false);
    let st = doc.text_index_stats();
    println!(
        "build: {} ms for {} pages ({} interpreted), index {:.1} MB ({:.2} B/char, {} chars) for {} pages (full: {}), RSS {:.0} MB (+{:.0} since start)",
        ms(t0.elapsed()),
        n,
        r.extracted,
        st.bytes as f64 / 1048576.0,
        st.bytes as f64 / st.chars.max(1) as f64,
        st.chars,
        st.pages_indexed,
        st.full,
        rss_mb(),
        rss_mb() - rss0
    );
    let t = Instant::now();
    let heap = heap_mb();
    println!("after malloc_trim ({} ms): heap in use {:.0} MB, RSS {:.0} MB", ms(t.elapsed()), heap, rss_mb());
    let file = std::env::temp_dir().join("search_bench.idx");
    let t = Instant::now();
    let saved = doc.save_text_index(&file).unwrap();
    println!("save: {saved} pages in {} ms, {:.1} MB on disk", ms(t.elapsed()), std::fs::metadata(&file).unwrap().len() as f64 / 1048576.0);
    {
        let t = Instant::now();
        let d = Document::open(path).unwrap();
        let opened = t.elapsed();
        let loaded = d.load_text_index(&file).unwrap();
        let load = t.elapsed();
        let r = run(&d, &queries[0], SearchOptions::default(), start, false);
        println!(
            "reopen: open {} ms + load {loaded} pages {} ms, then {:?} first hit {} ms, all {} ms ({} pages interpreted)",
            ms(opened),
            ms(load - opened),
            queries[0],
            r.first.map_or("-".into(), ms),
            ms(r.total),
            r.extracted
        );
    }
    let _ = std::fs::remove_file(&file);

    // Warm.
    let mut all = queries.clone();
    all.extend(["e".into(), "of the".into(), "instruction set".into()]);
    for q in &all {
        let runs: Vec<Run> = (0..7).map(|_| {
            // Forget memos: a different query in between.
            let _ = run(&doc, "qqqqqqqqqqqq", SearchOptions { whole_word: true, ..Default::default() }, start, false);
            run(&doc, q, SearchOptions::default(), start, false)
        }).collect();
        let first = runs.iter().filter_map(|r| r.first).collect::<Vec<_>>();
        println!(
            "warm  {q:>16}: first hit {} ms, all {} ms (median of 7), {} hits on {} pages",
            if first.is_empty() { "-".into() } else { ms(median(first)) },
            ms(median(runs.iter().map(|r| r.total).collect())),
            runs[0].hits,
            runs[0].pages
        );
    }
    for (q, o, label) in [
        ("Register", SearchOptions { case_sensitive: true, ..Default::default() }, "case"),
        ("register", SearchOptions { whole_word: true, ..Default::default() }, "word"),
        ("register", SearchOptions { ignore_diacritics: true, ..Default::default() }, "diacritics"),
        (r"reg(ister)?s? [A-Z]{2,}\d", SearchOptions { regex: true, case_sensitive: true, ..Default::default() }, "regex"),
        (r"\b0x[0-9a-f]{4,}\b", SearchOptions { regex: true, ..Default::default() }, "regex hex"),
    ] {
        let runs: Vec<Run> = (0..5).map(|_| run(&doc, q, o, start, false)).collect();
        println!("warm  {label:>16}: all {} ms, {} hits", ms(median(runs.iter().map(|r| r.total).collect())), runs[0].hits);
    }

    // Resolving a shown page's hits (its text layer cached).
    {
        let q = Query::new(&queries[0], SearchOptions::default()).unwrap();
        if let Some(p) = (start..n).find(|&p| doc.find_on_page(p, &q, usize::MAX).unwrap().0 > 0) {
            let (count, m) = doc.find_on_page(p, &q, usize::MAX).unwrap();
            let t = Instant::now();
            let cold = doc.resolve_matches(p, &m).unwrap();
            let first = t.elapsed();
            let t = Instant::now();
            for _ in 0..100 {
                doc.resolve_matches(p, &m).unwrap();
            }
            println!("resolve page {p} ({count} hits, {} rects): {} ms with its text layer built, {} ms cached", cold.len(), ms(first), ms(t.elapsed() / 100));
        }
    }

    // Typing, warm: each keystroke narrows the previous query.
    let word = queries[0].clone();
    for rep in 0..2 {
        let _ = run(&doc, "qqqqqqqqqqqq", SearchOptions { whole_word: true, ..Default::default() }, start, false);
        let mut line = format!("typing{rep} {word}:");
        for k in 1..=word.chars().count() {
            let q: String = word.chars().take(k).collect();
            let r = run(&doc, &q, SearchOptions::default(), start, false);
            line += &format!(" {}={}ms/{}p(skip {})", q, ms(r.total), r.pages, r.skipped);
        }
        println!("{line}");
    }

    // Typing, cold: a fresh document, the index builds while typing.
    let d = Document::open(path).unwrap();
    let mut line = format!("typing cold {word}:");
    for k in 1..=word.chars().count() {
        let q: String = word.chars().take(k).collect();
        let r = run(&d, &q, SearchOptions::default(), start, true);
        line += &format!(" {}={}ms first {}", q, ms(r.total), r.first.map_or("-".into(), ms));
    }
    println!("{line}");
    drop(d);
    println!("RSS at end {:.0} MB, heap {:.0} MB, index {:.1} MB", rss_mb(), heap_mb(), doc.text_index_stats().bytes as f64 / 1048576.0);
}
