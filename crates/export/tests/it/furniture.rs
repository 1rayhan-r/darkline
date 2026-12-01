//! Content left out as furniture: every line the flow leaves out of a corpus file (running heads
//! and feet, page numbers) must be repeated: the same text at its height on another page, its
//! numbers moving with the pages, or its shape at its place on a quarter of them, or the same text
//! on most. An article's heading taken for a running foot (the Grundgesetz's "Art 28"), a chart's
//! source note, a calendar's dates fail it. Over corpus/ (scripts/fetch-corpus.sh) when it's there,
//! in release builds (the gate's): the first pages of each file, a few seconds.

use reader_core::{CancelToken, Document};
use reader_export::{Pass, flow};
use std::path::{Path, PathBuf};

/// Pages checked from each file's start, and the pages a copy is looked for in.
const CHECKED: usize = 40;
const LOOKED: usize = 60;
/// Pages a reading window flows at once, as the readers do.
const WINDOW: usize = 6;

/// Lines left out with no copy that are furniture all the same: file, page (1-based), text, why.
const KNOWN: &[(&str, usize, &str, &str)] = &[
    // A scanned book's running head, its title read differently on each page.
    ("scan_harryallen.pdf", 24, "HAKRY ALLEX, THE UNION SPY.", "a running head, misread"),
    ("scan_harryallen.pdf", 31, r"IIARHY .\LLEy, THE UNION SPY,", "a running head, misread"),
    ("scan_harryallen.pdf", 35, "HARRY ALLEN, THE UNJON SPY.", "a running head, misread"),
];

/// Digits and roman numerals as one "#", in lower case.
fn fold(s: &str) -> String {
    let t: String = s.to_lowercase().chars().map(|c| if c.is_numeric() { '#' } else { c }).collect();
    let t = t.split_whitespace().map(|w| if w.chars().all(|c| "ivxlcdm".contains(c)) { "#" } else { w }).collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for c in t.chars() {
        if !(c == '#' && out.ends_with('#')) {
            out.push(c);
        }
    }
    out
}

fn numbers(s: &str) -> Vec<i64> {
    s.split(|c: char| !c.is_ascii_digit()).filter_map(|t| t.parse::<i64>().ok()).collect()
}

fn corpus() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let mut files: Vec<PathBuf> = ["", "fidelity"].iter().filter_map(|d| std::fs::read_dir(root.join(d)).ok()).flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "pdf")).collect();
    files.sort();
    files
}

/// The left-out lines of `path` with no copy: page (1-based) and text.
fn dropped(path: &Path) -> Vec<(usize, String)> {
    let Ok(doc) = Document::open(path) else { return Vec::new() };
    let n = doc.page_count();
    if n < 2 {
        return Vec::new();
    }
    let cancel = CancelToken::new();
    let Ok(pass) = Pass::sample(&doc, &cancel) else { return Vec::new() };
    let looked = n.min(LOOKED);
    // Each looked page's lines: folded, top, text.
    let lines: Vec<Vec<(String, f32, String)>> = (0..looked)
        .map(|p| {
            doc.text_page(p)
                .map(|tp| {
                    tp.lines
                        .iter()
                        .map(|l| {
                            let t: String = tp.chars[l.chars.clone()].iter().map(|c| c.c).collect();
                            (fold(&t), l.bbox.y0, t)
                        })
                        .collect()
                })
                .unwrap_or_default()
        })
        .collect();
    // The body's size: the commonest among the looked pages' letters.
    let mut sizes: std::collections::HashMap<i32, usize> = Default::default();
    for p in 0..looked {
        if let Ok(tp) = doc.text_page(p) {
            for c in tp.chars.iter().filter(|c| c.c.is_alphabetic()) {
                *sizes.entry((c.size * 2.0).round() as i32).or_default() += 1;
            }
        }
    }
    let body = sizes.into_iter().max_by_key(|(_, n)| *n).map_or(10.0, |(s, _)| s as f32 / 2.0);
    // Every line left out: page, its row (top, bottom), text, whether it's repeated, and whether
    // it's set near the body's size.
    let mut left: Vec<(usize, f32, f32, String, bool, bool)> = Vec::new();
    // Each page's glyphs painted over by a fill drawn after them.
    let mut painted_over: std::collections::HashMap<usize, std::collections::HashSet<(i64, i64, i64)>> = Default::default();
    for start in (0..n.min(CHECKED)).step_by(WINDOW) {
        let pages: Vec<usize> = (start..(start + WINDOW).min(n.min(CHECKED))).collect();
        let Ok(f) = flow(&doc, &pages, &pass, &cancel) else { continue };
        for s in &f.left_out {
            let Ok(tp) = doc.text_page(s.page) else { continue };
            let chars = &tp.chars[s.chars.start.min(tp.chars.len())..s.chars.end.min(tp.chars.len())];
            // Its line's row on the page as the text layer has it (a turned page's too).
            let Some(row) = tp.lines.iter().find(|l| l.chars.contains(&s.chars.start)).map(|l| l.bbox) else { continue };
            let text: String = chars.iter().map(|c| c.c).collect();
            let key = fold(&text);
            let p = s.page;
            // Set up or down the page (a margin's stamp), painted over (a badge over its placeholder
            // text), a page number, nothing to read: left out on purpose.
            let vertical = chars.iter().any(|c| (c.quad.points[1].y - c.quad.points[0].y).abs() > (c.quad.points[1].x - c.quad.points[0].x).abs());
            // A character is its glyph's (the same box), not whatever's under it.
            let glyph = |r: reader_core::Rect| ((r.x0 * 10.0).round() as i64, (r.y0 * 10.0).round() as i64, (r.x1 * 10.0).round() as i64);
            let covered = painted_over.entry(p).or_insert_with(|| doc.styled_page(p).map(|(_, c)| c.glyphs.iter().filter(|g| g.covered).map(|g| glyph(g.quad.bbox())).collect()).unwrap_or_default());
            let letters: Vec<_> = chars.iter().filter(|c| !c.synthetic && !c.c.is_whitespace()).collect();
            let shown = letters.iter().filter(|c| !covered.contains(&glyph(c.quad.bbox()))).count();
            let painted = letters.len() > shown && shown <= 2 && shown * 5 <= letters.len();
            let copy = |q: usize, other: &str| {
                let (a, b) = (numbers(&text), numbers(other));
                text.trim() == other.trim() || (a.len() == b.len() && !a.is_empty() && a.iter().zip(&b).all(|(x, y)| x == y || y - x == q as i64 - p as i64))
            };
            let at = |ls: &Vec<(String, f32, String)>| ls.iter().any(|(k, y, _)| *k == key && (y - row.y0).abs() <= 4.0);
            let copied = lines.iter().enumerate().any(|(q, ls)| q != p && ls.iter().any(|(k, y, t)| *k == key && (y - row.y0).abs() <= 4.0 && copy(q, t)));
            let common = lines.iter().filter(|ls| at(ls)).count() * 4 >= looked;
            let most = lines.iter().enumerate().filter(|(q, ls)| *q != p && ls.iter().any(|(_, _, t)| t.trim() == text.trim())).count() + 1 >= (looked / 2).max(3);
            let repeated = vertical || painted || key.trim().is_empty() || key.trim() == "#" || copied || common || most;
            let small = chars.iter().filter(|c| !c.c.is_whitespace()).all(|c| c.size <= 1.25 * body);
            left.push((p, row.y0, row.y1, text.trim().to_string(), repeated, small));
        }
    }
    // A running head's other part, on its row and set small: a section's name beside "SECTION
    // 1.1", a scan's title beside its page number. Not a banner's title beside its category.
    let beside = |p: usize, y0: f32, y1: f32| left.iter().any(|(q, a, b, _, r, _)| *q == p && *r && b.min(y1) - a.max(y0) > 0.5 * (y1 - y0).min(b - a));
    left.iter().filter(|(p, y0, y1, _, r, small)| !r && !(*small && beside(*p, *y0, *y1))).map(|(p, _, _, t, _, _)| (p + 1, t.clone())).collect()
}

#[test]
fn nothing_is_left_out_as_furniture_that_isnt() {
    if cfg!(debug_assertions) {
        eprintln!("furniture: release builds only (cargo test --release)");
        return;
    }
    let mut bad = Vec::new();
    for path in corpus() {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        for (page, text) in dropped(&path) {
            if !KNOWN.iter().any(|(f, p, t, _)| *f == name && *p == page && *t == text) {
                bad.push(format!("{name} p{page}: {text:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "left out as running heads or feet, with no copy:\n{}", bad.join("\n"));
}
