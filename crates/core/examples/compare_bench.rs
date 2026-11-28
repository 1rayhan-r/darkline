//! Measuring the compare engine (docs/perf.md, "Compare"):
//!
//! - `pair IN N OUT_A OUT_B`: OUT_A is IN's first N pages (all: 0); OUT_B is OUT_A edited with
//!   our own ops: a word changed in place, a line stamped, a page deleted and one moved.
//! - `budget A B [RUNS] [VIEW]`: medians of RUNS comparisons (time to the first region, to the
//!   text, to everything), and memory: the process's resident size before the first comparison
//!   and its peak during it.
//! - `rewritten FILE...`: the share of words changed when the word diff runs on two unrelated
//!   paragraphs, and on a paragraph against itself with a share of its words edited: where
//!   [`compare::REWRITTEN`] has to sit.
//!
//! `cargo run --release -p reader-core --example compare_bench -- budget a.pdf b.pdf 5`

use reader_core::compare::{self, Data, Options};
use reader_core::{CancelToken, Document};
use std::sync::Arc;

fn status(key: &str) -> u64 {
    std::fs::read_to_string("/proc/self/status").ok().and_then(|s| s.lines().find(|l| l.starts_with(key)).and_then(|l| l.split_whitespace().nth(1)?.parse().ok())).unwrap_or(0)
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

fn pair(input: &str, n: usize, out_a: &str, out_b: &str) {
    use reader_ops::edit::{self, Anchor, Op, SaveOptions, StampFont, StampSpec, text};
    let open = |b: Vec<u8>| edit::open(Arc::new(reader_ops::Bytes::Owned(b)), None, None).unwrap();
    let mut d = open(std::fs::read(input).unwrap());
    if n > 0 {
        let picks = d.picks()[..n].to_vec();
        d.apply(Op::SetPages { picks, options: Default::default() }).unwrap();
    }
    let a = d.to_bytes(&SaveOptions::default()).unwrap();
    std::fs::write(out_a, &a).unwrap();
    let mut d = open(a);
    let n = d.picks().len();
    // A word reversed in the first run on or after a tenth of the way that takes the edit.
    let mut edited = None;
    'pages: for p in n / 10..n {
        for r in text::runs(&d, p).unwrap_or_default().into_iter().filter(|r| r.blocked.is_none()) {
            let Some(w) = r.text.split(' ').find(|w| w.len() > 3 && w.chars().all(char::is_alphabetic)) else { continue };
            let rev: String = w.chars().rev().collect();
            if d.apply(Op::EditText { page: p, index: r.index, text: r.text.replacen(w, &rev, 1) }).is_ok() {
                edited = Some((p, w.to_string(), rev));
                break 'pages;
            }
        }
    }
    let spec = StampSpec { font: StampFont::Helvetica, size: 12.0, color: [1.0, 0.0, 0.0], opacity: 1.0, rotate: 0.0, anchor: Anchor::Bottom, margin: 18.0, offset: (0.0, 0.0), under: false };
    d.apply(Op::Stamp { items: vec![(n * 6 / 10, "Reviewed by the compare benchmark".into())], spec }).unwrap();
    let mut picks = d.picks();
    let moved = picks.remove(n / 2);
    picks.insert(n / 2 + 10, moved);
    picks.remove(n / 5);
    d.apply(Op::SetPages { picks, options: Default::default() }).unwrap();
    std::fs::write(out_b, d.to_bytes(&SaveOptions::default()).unwrap()).unwrap();
    println!("{n} pages; word {edited:?}; stamp on page {}; page {} deleted; page {} moved after page {}", n * 6 / 10 + 1, n / 5 + 1, n / 2 + 1, n / 2 + 11);
}

fn budget(a: &str, b: &str, runs: usize, view: usize) {
    let rss0 = status("VmRSS:");
    let (mut first, mut text, mut all, mut extracted, mut aligned) = (vec![], vec![], vec![], vec![], vec![]);
    for run in 0..runs {
        // Fresh documents each run: nothing cached from the run before.
        let (da, db) = (Document::open(a).unwrap(), Document::open(b).unwrap());
        let before = status("VmRSS:");
        let threads = std::env::var("THREADS").ok().and_then(|t| t.parse().ok()).unwrap_or(0);
        let o = Options { view, threads, ..Default::default() };
        let d = compare::compare(&da, &db, &Data::default(), &Data::default(), &o, &CancelToken::new(), |_| {}).unwrap();
        if run == 0 {
            let peak = status("VmHWM:");
            println!("{} vs {} pages: {} changes ({:?}), {} page pairs by pixels; lines {} / {}, matched {}", da.page_count(), db.page_count(), d.changes.len(), d.summary, d.timings.graphic_pages, d.alignment.lines_a, d.alignment.lines_b, d.alignment.lines_matched);
            for c in d.changes.iter().take(12) {
                let t = |s: &Option<compare::Side>| s.as_ref().map(|s| s.text.chars().take(40).collect::<String>()).unwrap_or_default();
                println!("  {:?} {:?} p{} {:?} -> {:?}", c.kind, c.on, c.page + 1, t(&c.a), t(&c.b));
            }
            println!("memory: {} MB resident with both documents open, peak {} MB during the first run", before / 1024, peak / 1024);
        }
        first.push(d.timings.first_region.unwrap_or(f64::NAN));
        extracted.push(d.timings.extracted);
        aligned.push(d.timings.aligned);
        text.push(d.timings.text);
        all.push(d.timings.done);
    }
    let _ = rss0;
    // The engine's own memory, beyond both documents: compare once so both have read every page
    // (their caches grown), reset the peak, compare again.
    let (da, db) = (Document::open(a).unwrap(), Document::open(b).unwrap());
    let threads = std::env::var("THREADS").ok().and_then(|t| t.parse().ok()).unwrap_or(0);
    let o = Options { view, threads, ..Default::default() };
    compare::compare(&da, &db, &Data::default(), &Data::default(), &o, &CancelToken::new(), |_| {}).unwrap();
    let warm = status("VmRSS:");
    let _ = std::fs::write("/proc/self/clear_refs", "5");
    compare::compare(&da, &db, &Data::default(), &Data::default(), &o, &CancelToken::new(), |_| {}).unwrap();
    println!("beyond both documents: {} MB resident once both had read every page, peak {} MB comparing again (+{} MB)", warm / 1024, status("VmHWM:") / 1024, status("VmHWM:").saturating_sub(warm) / 1024);
    println!(
        "median of {runs}: extracted {:.1} ms, aligned {:.1} ms, first region {:.1} ms, text {:.1} ms, all {:.1} ms (min {:.1}, max {:.1}); load {}",
        median(extracted),
        median(aligned),
        median(first),
        median(text),
        median(all.clone()),
        all.iter().cloned().fold(f64::INFINITY, f64::min),
        all.iter().cloned().fold(0.0, f64::max),
        std::fs::read_to_string("/proc/loadavg").unwrap_or_default().split(' ').take(3).collect::<Vec<_>>().join(" ")
    );
}

/// Paragraphs: runs of 6 lines of pages with plenty of text, as words.
fn paragraphs(path: &str) -> Vec<Vec<String>> {
    let d = Document::open(path).unwrap();
    let mut out = Vec::new();
    for p in 0..d.page_count().min(400) {
        let Ok(tp) = d.text_page(p) else { continue };
        if tp.words.len() < 150 {
            continue;
        }
        for ls in tp.lines.chunks(6).filter(|c| c.len() == 6) {
            let w: Vec<String> = ls.iter().flat_map(|l| tp.text_range(l.chars.clone()).split_whitespace().map(str::to_string).collect::<Vec<_>>()).collect();
            if w.len() >= 30 {
                out.push(w);
            }
        }
    }
    out
}

fn changed(x: &[String], y: &[String]) -> f32 {
    let ops = similar::capture_diff_slices(similar::Algorithm::Patience, x, y);
    let eq: usize = ops.iter().map(|o| if let similar::DiffOp::Equal { len, .. } = o { *len } else { 0 }).sum();
    1.0 - (2 * eq) as f32 / (x.len() + y.len()) as f32
}

fn rewritten(files: &[String]) {
    let mut seed = 0x9e3779b97f4a7c15u64;
    let mut rnd = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let pct = |v: &mut Vec<f32>, q: f32| {
        v.sort_by(f32::total_cmp);
        v[((v.len() - 1) as f32 * q) as usize]
    };
    let (mut unrelated, mut edited): (Vec<f32>, Vec<Vec<f32>>) = (Vec::new(), vec![Vec::new(); 6]);
    let rates = [0.05, 0.1, 0.2, 0.3, 0.4, 0.5];
    for f in files {
        let ps = paragraphs(f);
        if ps.len() < 10 {
            continue;
        }
        for _ in 0..400 {
            let (i, j) = (rnd(ps.len()), rnd(ps.len()));
            if i.abs_diff(j) < 3 {
                continue;
            }
            unrelated.push(changed(&ps[i], &ps[j]));
            // Edits at each rate: words replaced by another paragraph's, deleted, or inserted.
            for (k, &r) in rates.iter().enumerate() {
                let mut e = ps[i].clone();
                for _ in 0..((ps[i].len() as f32 * r).round() as usize) {
                    let w = ps[j][rnd(ps[j].len())].clone();
                    match rnd(3) {
                        0 => {
                            let at = rnd(e.len());
                            e[at] = w;
                        }
                        1 if e.len() > 1 => {
                            let at = rnd(e.len());
                            e.remove(at);
                        }
                        _ => {
                            let at = rnd(e.len() + 1);
                            e.insert(at, w);
                        }
                    }
                }
                edited[k].push(changed(&ps[i], &e));
            }
        }
        println!("{f}: {} paragraphs", ps.len());
    }
    println!("unrelated paragraphs ({}): min {:.2}, 1st percentile {:.2}, 5th {:.2}, median {:.2}", unrelated.len(), pct(&mut unrelated, 0.0), pct(&mut unrelated, 0.01), pct(&mut unrelated, 0.05), pct(&mut unrelated, 0.5));
    for (k, v) in edited.iter_mut().enumerate() {
        println!("{:>3.0}% of the words edited ({}): median {:.2}, 95th percentile {:.2}, 99th {:.2}, max {:.2}", rates[k] * 100.0, v.len(), pct(v, 0.5), pct(v, 0.95), pct(v, 0.99), pct(v, 1.0));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("pair") => pair(&args[1], args[2].parse().unwrap(), &args[3], &args[4]),
        Some("budget") => budget(&args[1], &args[2], args.get(3).and_then(|s| s.parse().ok()).unwrap_or(5), args.get(4).and_then(|s| s.parse().ok()).unwrap_or(0)),
        Some("rewritten") => rewritten(&args[1..]),
        Some("patience") => {
            // The line alignment's own memory: a million hashes a side, a few edits.
            let n: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1_000_000);
            let a: Vec<u64> = (0..n as u64).map(|i| i.wrapping_mul(0x9e3779b97f4a7c15) % (n as u64 / 3)).collect();
            let mut b = a.clone();
            b.drain(n / 5..n / 5 + 60);
            let x = b.remove(n / 2);
            b.insert(n / 2 + 500, x);
            let before = status("VmRSS:");
            let _ = std::fs::write("/proc/self/clear_refs", "5");
            let t = std::time::Instant::now();
            let ops = similar::capture_diff_slices(similar::Algorithm::Patience, &a, &b);
            println!("{n} lines: {} ops in {:.1} ms, +{} MB", ops.len(), t.elapsed().as_secs_f64() * 1000.0, status("VmHWM:").saturating_sub(before) / 1024);
        }
        _ => eprintln!("compare_bench pair IN N OUT_A OUT_B | budget A B [RUNS] [VIEW] | rewritten FILE..."),
    }
}
