//! Generated outlines against the ones documents came with: strip the outline, generate one,
//! and count the matches (same page, titles alike).
//!
//!   cargo run --release -p reader-core --example outline_eval -- FILE...
//!
//! `OUTLINE_FROM=toc|headings` picks the source (default: auto, as the app's Generate).

use reader_core::outline::GenerateFrom;
use reader_core::{CancelToken, Document, OutlineItem};

fn words(t: &str) -> Vec<String> {
    let t: String = t.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { ' ' }).collect();
    let mut w: Vec<String> = t.split_whitespace().map(String::from).collect();
    // A leading number ("2.1", "Chapter 3") says where, not what.
    while w.first().is_some_and(|x| x.chars().all(|c| c.is_ascii_digit()) || x == "chapter" || x == "appendix" || x.len() == 1) && w.len() > 1 {
        w.remove(0);
    }
    w
}

fn alike(a: &str, b: &str) -> bool {
    let (wa, wb) = (words(a), words(b));
    if wa.is_empty() || wb.is_empty() {
        return false;
    }
    let (ja, jb) = (wa.join(" "), wb.join(" "));
    if ja.contains(&jb) || jb.contains(&ja) {
        return true;
    }
    let inter = wa.iter().filter(|w| wb.contains(w)).count();
    inter as f32 / (wa.len().max(wb.len())) as f32 >= 0.6
}

fn flat(items: &[OutlineItem]) -> Vec<(usize, String, Option<usize>)> {
    let mut v = Vec::new();
    OutlineItem::walk(items, &mut v, 0);
    v.into_iter().map(|(d, i)| (d, i.title.clone(), i.page)).collect()
}

fn main() {
    let verbose = std::env::var_os("VERBOSE").is_some();
    for path in std::env::args().skip(1) {
        let doc = Document::open(&path).expect("open");
        let orig = flat(&doc.outline());
        let t = std::time::Instant::now();
        let from = match std::env::var("OUTLINE_FROM").as_deref() {
            Ok("toc") => GenerateFrom::Toc,
            Ok("headings") => GenerateFrom::Headings,
            _ => GenerateFrom::Auto,
        };
        let g = doc.generate_outline(from, &CancelToken::new()).expect("generate");
        let ms = t.elapsed().as_millis();
        let made = flat(&g.items);
        let mut used = vec![false; orig.len()];
        let mut hits = 0;
        let mut depth_ok = 0;
        for (gd, gt, gp) in &made {
            let m = orig.iter().enumerate().find(|(i, (_, t, p))| !used[*i] && p.is_some() && gp.is_some_and(|g| p.unwrap().abs_diff(g) <= 1) && alike(t, gt));
            if let Some((i, (od, ..))) = m {
                used[i] = true;
                hits += 1;
                depth_ok += (od == gd) as usize;
                if verbose && od != gd {
                    eprintln!("  level: p{} {:?} original {} generated {}", gp.map_or(0, |p| p + 1), gt, od, gd);
                }
            } else if verbose {
                eprintln!("  extra: p{} {:?}", gp.map_or(0, |p| p + 1), gt);
            }
        }
        if verbose {
            for (i, (_, t, p)) in orig.iter().enumerate() {
                if !used[i] {
                    eprintln!("  missed: p{} {:?}", p.map_or(0, |p| p + 1), t);
                }
            }
        }
        // The original's depth: deeper generated entries can't match a shallower outline.
        let deepest = orig.iter().map(|o| o.0).max().unwrap_or(0);
        let shallow: Vec<_> = made.iter().filter(|m| m.0 <= deepest).collect();
        let hits_shallow = shallow.iter().filter(|(gd, gt, gp)| orig.iter().any(|(_, t, p)| p.is_some() && gp.is_some_and(|g| p.unwrap().abs_diff(g) <= 1) && alike(t, gt)) && *gd <= deepest).count();
        let p_shallow = if shallow.is_empty() { 0.0 } else { hits_shallow as f64 / shallow.len() as f64 };
        // The generated depth: a shallower outline (a contents page listing two levels) can only
        // find the original's entries down to it.
        let made_deepest = made.iter().map(|m| m.0).max().unwrap_or(0);
        let upto: Vec<usize> = (0..orig.len()).filter(|i| orig[*i].0 <= made_deepest).collect();
        let r_upto = if upto.is_empty() { 0.0 } else { upto.iter().filter(|i| used[**i]).count() as f64 / upto.len() as f64 };
        let p = if made.is_empty() { 0.0 } else { hits as f64 / made.len() as f64 };
        let r = if orig.is_empty() { 0.0 } else { hits as f64 / orig.len() as f64 };
        println!(
            "{}: {:?}, {} pages, original {} entries, generated {}, matched {}, precision {:.1}% ({:.1}% to the original's depth), recall {:.1}% ({:.1}% to its own depth), same level {:.0}% of matches, {} ms",
            std::path::Path::new(&path).file_name().unwrap().to_string_lossy(),
            g.source,
            doc.page_count(),
            orig.len(),
            made.len(),
            hits,
            100.0 * p,
            100.0 * p_shallow,
            100.0 * r,
            100.0 * r_upto,
            if hits > 0 { 100.0 * depth_ok as f64 / hits as f64 } else { 0.0 },
            ms
        );
    }
}
