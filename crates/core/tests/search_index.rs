//! The text index gives the same hits as searching each page directly, in the requested order,
//! within its memory budget, and stops promptly when cancelled (skipped when the corpus isn't
//! fetched: scripts/fetch-corpus.sh).

use reader_core::{
    CancelToken, Document, FindEvent, FindRequest, PageMatches, Query, SearchOptions, SearchOrder, pages_from, pages_outward,
};
use std::time::{Duration, Instant};

fn open(name: &str) -> Option<Document> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus").join(name);
    p.exists().then(|| Document::open(p).unwrap())
}

fn find_all(doc: &Document, req: &FindRequest) -> Vec<PageMatches> {
    let mut out = Vec::new();
    doc.find(req, &CancelToken::new(), |e| {
        if let FindEvent::Page(p) = e {
            out.push(p);
        }
        true
    })
    .unwrap();
    out
}

fn req(q: &str, o: SearchOptions) -> FindRequest {
    FindRequest { build_index: false, ..FindRequest::new(Query::new(q, o).unwrap()) }
}

/// (page, start, end) of every hit, through the index.
fn indexed(doc: &Document, r: &FindRequest) -> Vec<(usize, usize, usize)> {
    let mut v = Vec::new();
    for pm in find_all(doc, r) {
        assert_eq!(pm.count, pm.matches.len());
        for h in doc.resolve_matches(pm.page, &pm.matches).unwrap() {
            v.push((pm.page, h.start, h.end));
        }
    }
    v
}

/// The same, one page at a time with `TextPage::find`.
fn direct(doc: &Document, pages: impl Iterator<Item = usize>, q: &str, o: SearchOptions) -> Vec<(usize, usize, usize)> {
    let mut v = Vec::new();
    for p in pages {
        for h in doc.text_page(p).unwrap().find(q, o) {
            v.push((p, h.start, h.end));
        }
    }
    v
}

fn options() -> Vec<SearchOptions> {
    vec![
        SearchOptions::default(),
        SearchOptions { case_sensitive: true, ..Default::default() },
        SearchOptions { whole_word: true, ..Default::default() },
        SearchOptions { ignore_diacritics: true, ..Default::default() },
        SearchOptions { case_sensitive: true, whole_word: true, ignore_diacritics: true, regex: false },
    ]
}

#[test]
fn index_matches_direct_search() {
    for (name, queries, range) in [
        ("attention.pdf", &["attention", "the", "Transformer", "e", "multi-head"][..], None),
        ("udhr_chn.pdf", &["人人", "的", "权利"][..], None),
        ("udhr_ar.pdf", &["الأمم", "حق", "ال"][..], None),
        ("progit.pdf", &["git", "the", "Git commit", "branch", "--"][..], None),
        ("pdf_reference_1-7.pdf", &["the", "cross-reference", "Stream", "font dictionary"][..], Some(400..560)),
    ] {
        let Some(doc) = open(name) else { continue };
        let n = doc.page_count();
        let start = n / 3;
        for q in queries {
            for o in options() {
                let mut r = req(q, o);
                let order: Vec<usize> = match &range {
                    Some(rg) => rg.clone().collect(),
                    None => pages_from(start, n).collect(),
                };
                if range.is_some() {
                    r.pages = Some(order.clone());
                } else {
                    r.start = start;
                }
                let want = direct(&doc, order.iter().copied(), q, o);
                assert_eq!(indexed(&doc, &r), want, "{name}: {q:?} {o:?}");
                // Again, now from the index, outward.
                if range.is_none() {
                    r.order = SearchOrder::Outward;
                    let want = direct(&doc, pages_outward(start, n), q, o);
                    assert_eq!(indexed(&doc, &r), want, "{name}: {q:?} {o:?} outward");
                }
            }
        }
        // Regular expressions.
        for (q, cs) in [(r"\b[A-Z][a-z]+ing\b", true), (r"t\w+e", false)] {
            let o = SearchOptions { regex: true, case_sensitive: cs, ..Default::default() };
            let order: Vec<usize> = range.clone().unwrap_or(0..n).collect();
            let r = FindRequest { pages: Some(order.clone()), ..req(q, o) };
            assert_eq!(indexed(&doc, &r), direct(&doc, order.into_iter(), q, o), "{name}: {q:?}");
        }
    }
}

#[test]
fn typing_narrows_and_finds_the_same() {
    let Some(doc) = open("progit.pdf") else { return };
    let word = "repository";
    let mut narrowed = 0;
    for k in 1..=word.len() {
        let q = &word[..k];
        let typed = find_all(&doc, &req(q, SearchOptions::default()));
        let fresh = find_all(&open("progit.pdf").unwrap(), &req(q, SearchOptions::default()));
        assert_eq!(typed, fresh, "{q}");
        // Deleting a letter and typing it again gives the same too.
        if k > 2 {
            let back = find_all(&doc, &req(&word[..k - 1], SearchOptions::default()));
            assert_eq!(back, find_all(&open("progit.pdf").unwrap(), &req(&word[..k - 1], SearchOptions::default())));
        }
        let mut skipped = 0;
        doc.find(&req(q, SearchOptions::default()), &CancelToken::new(), |_| true).map(|s| skipped = s.pages_skipped).unwrap();
        narrowed += skipped;
    }
    assert!(narrowed > 0, "narrowing skipped pages");
}

#[test]
fn over_budget_documents_stream_with_the_same_hits() {
    let Some(doc) = open("progit.pdf") else { return };
    let budget = 200 << 10;
    doc.set_text_index_budget(budget);
    let small = find_all(&doc, &req("commit", SearchOptions::default()));
    let st = doc.text_index_stats();
    assert!(st.full && st.bytes <= budget && st.pages_indexed < st.pages, "{st:?}");
    let full = find_all(&open("progit.pdf").unwrap(), &req("commit", SearchOptions::default()));
    assert_eq!(small, full);
    // Again (now mixed indexed and streamed pages).
    assert_eq!(find_all(&doc, &req("commit", SearchOptions::default())), full);
    assert!(doc.text_index_stats().bytes <= budget);
    // Shrinking the budget drops pages.
    doc.set_text_index_budget(50 << 10);
    assert!(doc.text_index_stats().bytes <= 50 << 10);
}

#[test]
fn cancel_stops_within_milliseconds() {
    let Some(doc) = open("pdf_reference_1-7.pdf") else { return };
    let cancel = CancelToken::new();
    let c = cancel.clone();
    let h = std::thread::spawn(move || {
        let r = doc.find(&req("zzzzqqqq", SearchOptions::default()), &c, |_| true);
        (Instant::now(), r)
    });
    std::thread::sleep(Duration::from_millis(15));
    let t = Instant::now();
    cancel.cancel();
    let (end, r) = h.join().unwrap();
    assert!(r.is_err(), "cancelled");
    let took = end.saturating_duration_since(t);
    assert!(took < Duration::from_millis(100), "{took:?}");
}

#[test]
fn match_offsets_stop_at_the_cap_but_counts_go_on() {
    let Some(doc) = open("attention.pdf") else { return };
    let all = find_all(&doc, &req("e", SearchOptions::default()));
    let capped = find_all(&doc, &FindRequest { max_matches: 100, ..req("e", SearchOptions::default()) });
    assert_eq!(all.iter().map(|p| p.count).sum::<usize>(), capped.iter().map(|p| p.count).sum::<usize>());
    assert_eq!(capped.iter().map(|p| p.matches.len()).sum::<usize>(), 100);
    // The rest come per page.
    let last = capped.last().unwrap();
    let (n, m) = doc.find_on_page(last.page, &Query::new("e", SearchOptions::default()).unwrap(), usize::MAX).unwrap();
    assert_eq!((n, m.len()), (last.count, last.count));
}

#[test]
fn caller_can_stop_after_the_first_page() {
    let Some(doc) = open("progit.pdf") else { return };
    let mut pages = 0;
    doc.find(&FindRequest { start: 100, ..req("git", SearchOptions::default()) }, &CancelToken::new(), |e| {
        if let FindEvent::Page(p) = e {
            assert!(p.page >= 100);
            pages += 1;
            return false;
        }
        true
    })
    .unwrap();
    assert_eq!(pages, 1);
}

#[test]
fn saved_index_loads_for_the_same_file_only() {
    let (Some(doc), Some(other)) = (open("progit.pdf"), open("attention.pdf")) else { return };
    let want = find_all(&doc, &req("branch", SearchOptions::default()));
    let file = std::env::temp_dir().join(format!("search-index-test-{}.idx", std::process::id()));
    assert_eq!(doc.save_text_index(&file).unwrap(), doc.page_count());
    let again = open("progit.pdf").unwrap();
    assert_eq!(again.load_text_index(&file).unwrap(), doc.page_count());
    let mut extracted = usize::MAX;
    let got = {
        let mut v = Vec::new();
        let s = again
            .find(&req("branch", SearchOptions::default()), &CancelToken::new(), |e| {
                if let FindEvent::Page(p) = e {
                    v.push(p);
                }
                true
            })
            .unwrap();
        extracted = extracted.min(s.pages_extracted);
        v
    };
    assert_eq!(got, want);
    assert_eq!(extracted, 0, "all pages came from the saved index");
    assert_eq!(other.load_text_index(&file).unwrap(), 0, "another file's index is ignored");
    let _ = std::fs::remove_file(&file);
}

