//! Text extraction against ground truth: the engine benchmark's generated UDHR documents
//! (corpus/bench/gen; English in two columns, Japanese, Chinese, Korean, Arabic, Hebrew).
//! Score: 1 - normalised Levenshtein distance, the benchmark's metric. PDFium's text API is
//! the bar (>= 0.995 except Arabic at 0.909, per docs/engine-benchmark.md on engine-bench).
//!   cargo test --release -p reader-core --test it text_accuracy -- --nocapture

use reader_core::Document;
use unicode_normalization::UnicodeNormalization;

fn norm(s: &str, keep_space: bool) -> Vec<char> {
    let s: String = s.nfkc().collect::<String>().replace('\u{ad}', "").replace('\u{fffd}', "?");
    if keep_space { s.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect() } else { s.split_whitespace().collect::<String>().chars().collect() }
}

fn similarity(a: &[char], b: &[char]) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + (ca != cb) as usize).min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    1.0 - prev[b.len()] as f64 / a.len().max(b.len()) as f64
}

/// (file, minimum score without spaces, minimum with spaces)
const BARS: &[(&str, f64, f64)] = &[
    ("text_udhr_eng.pdf", 0.99, 0.98),
    ("text_udhr_jpn.pdf", 0.99, 0.95),
    ("text_udhr_cmn_hans.pdf", 0.99, 0.95),
    ("text_udhr_kor.pdf", 0.99, 0.98),
    ("text_udhr_arb.pdf", 0.95, 0.90),
    ("text_udhr_heb.pdf", 0.95, 0.90),
];

#[test]
fn generated_documents_read_correctly() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/bench/gen");
    let Ok(truth) = std::fs::read_to_string(dir.join("ground_truth.json")) else { return };
    let mut failures = Vec::new();
    for &(file, bar_ns, bar_sp) in BARS {
        let key = format!("\"{file}\": \"");
        let Some(start) = truth.find(&key) else { continue };
        // The ground truth is a flat JSON object of strings; decode the one we need.
        let rest = &truth[start + key.len() - 1..];
        let expected: String = parse_json_string(rest);
        let doc = Document::open(dir.join(file)).unwrap();
        let got: Vec<String> = (0..doc.page_count()).map(|p| doc.text_page(p).unwrap().text()).collect();
        let got = got.join("\n");
        let ns = similarity(&norm(&got, false), &norm(&expected, false));
        let sp = similarity(&norm(&got, true), &norm(&expected, true));
        eprintln!("{file}: {ns:.3} without spaces, {sp:.3} with spaces");
        if ns < bar_ns || sp < bar_sp {
            failures.push(format!("{file}: {ns:.3}/{sp:.3} below {bar_ns}/{bar_sp}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

fn parse_json_string(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    assert_eq!(chars.next(), Some('"'));
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('u') => {
                    let hex: String = chars.by_ref().take(4).collect();
                    let mut code = u32::from_str_radix(&hex, 16).unwrap();
                    if (0xD800..0xDC00).contains(&code) {
                        let _ = chars.next();
                        let _ = chars.next();
                        let lo: String = chars.by_ref().take(4).collect();
                        code = 0x10000 + ((code - 0xD800) << 10) + (u32::from_str_radix(&lo, 16).unwrap() - 0xDC00);
                    }
                    out.push(char::from_u32(code).unwrap_or('?'));
                }
                Some(o) => out.push(o),
                None => break,
            },
            c => out.push(c),
        }
    }
    out
}
