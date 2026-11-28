//! OCR benchmark against the generated corpus in bench/data (gitignored). From crates/ocr:
//! `scripts/fetch-models.sh --all`, `bench/fetch-sources.sh`, then `bench/gen.py` (Pillow, numpy;
//! every word drawn with its exact box, then degraded), then
//! `cargo run --release -p reader-ocr --features ocrs --example bench -- --engines vision,paddle:v6s:v6s,ocrs`.
//! `--only PREFIX`, `--fast`, `--no-refine`, `--json OUT`; `BENCH_DUMP=dir` writes every text layer.
//!
//! cargo run --release -p reader-ocr --features ocrs --example bench -- \
//!     [--data DIR] [--engines vision,paddle,ocrs,tesseract] [--only PREFIX] [--fast] [--no-refine] [--json OUT]
//!
//! Engines: vision, paddle (default models), paddle:<det>:<rec> with det/rec
//! in v6t, v6s, v6m, v5m, v5s (e.g. paddle:v6s:v5m), ocrs (needs --features
//! ocrs), tesseract (CLI reference, not shipped).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use reader_ocr::*;
use serde_json::{json, Value};
use unicode_normalization::UnicodeNormalization;

struct GtWord {
    text: String,
    rect: Rect,
    order: usize,
    /// Writing direction is vertical in the image (rotated page).
    vertical: bool,
}

struct Case {
    id: String,
    category: String,
    lang: String,
    image: image::RgbaImage,
    words: Vec<GtWord>,
    copy: String,
}

fn load_cases(dir: &Path, only: &[String]) -> Vec<Case> {
    let manifest: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(dir.join("manifest.json")).expect("manifest.json; run bench/gen.py")).unwrap();
    let mut out = Vec::new();
    for m in manifest {
        let id = m["id"].as_str().unwrap().to_string();
        if !only.is_empty() && !only.iter().any(|p| id.starts_with(p.as_str())) {
            continue;
        }
        let gt: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(format!("{id}.json"))).unwrap()).unwrap();
        let image = image::open(dir.join(gt["image"].as_str().unwrap())).unwrap().to_rgba8();
        let words = gt["words"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| {
                let q: Vec<Point> = w["quad"].as_array().unwrap().iter().map(|p| Point::new(p[0].as_f64().unwrap() as f32, p[1].as_f64().unwrap() as f32)).collect();
                let vertical = (q[1].y - q[0].y).abs() > (q[1].x - q[0].x).abs();
                GtWord { text: w["text"].as_str().unwrap().to_string(), rect: Quad([q[0], q[1], q[2], q[3]]).bounds(), order: w["order"].as_u64().unwrap() as usize, vertical }
            })
            .collect();
        out.push(Case {
            id,
            category: gt["category"].as_str().unwrap().to_string(),
            lang: gt["lang"].as_str().unwrap().to_string(),
            image,
            words,
            copy: gt["copy_text"].as_str().unwrap().to_string(),
        });
    }
    out
}

// ---------- engines ----------

struct Tesseract;

impl Engine for Tesseract {
    fn id(&self) -> &str {
        "tesseract"
    }
    fn name(&self) -> String {
        "tesseract-cli".into()
    }
    fn recognize(&self, image: ImageRef<'_>, options: &OcrOptions, _cancel: &CancelToken) -> Result<Vec<RawLine>, OcrError> {
        let owned = image.to_owned();
        let path = std::env::temp_dir().join(format!("reader-ocr-bench-{}.png", std::process::id()));
        image::save_buffer(&path, &owned.data, owned.width, owned.height, image::ColorType::Rgba8).map_err(|e| OcrError::Platform(e.to_string()))?;
        let lang = match options.languages.first().map(|s| s.as_str()) {
            Some("zh-Hans") | Some("zh") => "chi_sim",
            Some("ja") => "jpn",
            Some("ar") => "ara",
            _ => "eng",
        };
        let tessdata = default_models_dir().parent().unwrap().join("tessdata");
        let out = Command::new("tesseract")
            .arg(&path)
            .arg("stdout")
            .args(["-l", lang, "--psm", "3", "tsv"])
            .env("TESSDATA_PREFIX", &tessdata)
            .output()
            .map_err(|e| OcrError::Platform(e.to_string()))?;
        let _ = std::fs::remove_file(&path);
        let tsv = String::from_utf8_lossy(&out.stdout);
        let mut lines: Vec<((u32, u32, u32), RawLine)> = Vec::new();
        for row in tsv.lines().skip(1) {
            let c: Vec<&str> = row.split('\t').collect();
            if c.len() < 12 || c[0] != "5" || c[11].trim().is_empty() {
                continue;
            }
            let n = |i: usize| c[i].parse::<f32>().unwrap_or(0.0);
            let key = (n(2) as u32, n(3) as u32, n(4) as u32);
            let q = Quad::from_rect(Rect::new(n(6), n(7), n(8), n(9)));
            let w = RawWord { text: c[11].to_string(), quad: q, confidence: n(10) / 100.0 };
            match lines.last_mut() {
                Some((k, l)) if *k == key => {
                    l.quad = Quad::from_rect(l.quad.bounds().union(&q.bounds()));
                    l.words.push(w);
                }
                _ => lines.push((key, RawLine { quad: q, confidence: w.confidence, words: vec![w] })),
            }
        }
        Ok(lines.into_iter().map(|(_, l)| l).collect())
    }
}

fn alias(s: &str, det: bool) -> String {
    let base = match s {
        "v6t" => "PP-OCRv6_tiny",
        "v6s" => "PP-OCRv6_small",
        "v6m" => "PP-OCRv6_medium",
        "v5m" => "PP-OCRv5_mobile",
        "v5s" => "PP-OCRv5_server",
        other => return other.to_string(),
    };
    format!("{base}_{}", if det { "det" } else { "rec" })
}

fn make_engine(name: &str) -> Result<Box<dyn Engine>, OcrError> {
    let models = default_models_dir();
    if name == "vision" {
        #[cfg(target_vendor = "apple")]
        return Ok(Box::new(reader_ocr::vision::VisionEngine::new()));
    }
    if name == "windows" {
        #[cfg(all(feature = "windows", windows))]
        return Ok(Box::new(reader_ocr::windows::WindowsEngine::new()));
    }
    if name == "tesseract" {
        return Ok(Box::new(Tesseract));
    }
    #[cfg(feature = "ocrs")]
    if name == "ocrs" {
        return Ok(Box::new(reader_ocr::ocrs_engine::OcrsEngine::load(&models.join("ocrs"))?));
    }
    if name == "paddle" {
        return Ok(Box::new(paddle::PaddleEngine::from_models_dir(&models)?));
    }
    if let Some(rest) = name.strip_prefix("paddle:") {
        let mut parts = rest.split(':');
        let det = alias(parts.next().unwrap_or("v6s"), true);
        let rec = alias(parts.next().unwrap_or("v6s"), false);
        let mut e = paddle::PaddleEngine::load(&models, &det, &rec)?;
        e = e.with_recognizer(paddle::Recognizer::load(&models.join(paddle::ARABIC_REC), &["ar"])?);
        e = e.with_orientation(paddle::Orientation::load(&models.join(paddle::ORIENTATION))?);
        if let Ok(n) = std::env::var("BENCH_THREADS") {
            e.config.threads = Some(n.parse().unwrap());
        }
        if let Ok(side) = std::env::var("BENCH_DET_SIDE") {
            e.config.det_max_side_accurate = side.parse().unwrap();
        }
        return Ok(Box::new(e));
    }
    Err(OcrError::NoEngine(name.into()))
}

// ---------- metrics ----------

fn norm(s: &str) -> String {
    s.nfkc()
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' | '\u{2032}' | '\u{60}' => '\'',
            '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{2033}' => '"',
            '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2015}' | '\u{2212}' => '-',
            c => c,
        })
        .collect()
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x3000..=0x303F | 0xFF00..=0xFFEF)
}

fn tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    for t in norm(s).split_whitespace() {
        let mut cur = String::new();
        for c in t.chars() {
            if is_cjk(c) {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                out.push(c.to_string());
            } else {
                cur.push(c);
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }
    out
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let sub = prev[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            cur[j] = sub.min(prev[j] + 1).min(cur[j - 1] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

fn cer(gt: &str, pred: &str, cjk: bool) -> f64 {
    let prep = |s: &str| -> Vec<char> {
        let n = norm(s);
        if cjk { n.chars().filter(|c| !c.is_whitespace()).collect() } else { n.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect() }
    };
    let (g, p) = (prep(gt), prep(pred));
    if g.is_empty() {
        return if p.is_empty() { 0.0 } else { 1.0 };
    }
    (levenshtein(&g, &p) as f64 / g.len() as f64).min(1.0)
}

fn word_f1(gt: &[String], pred: &[String]) -> f64 {
    let mut counts: HashMap<&str, i64> = HashMap::new();
    for t in gt {
        *counts.entry(t.as_str()).or_default() += 1;
    }
    let mut hit = 0;
    for t in pred {
        if let Some(c) = counts.get_mut(t.as_str())
            && *c > 0
        {
            *c -= 1;
            hit += 1;
        }
    }
    if gt.is_empty() && pred.is_empty() {
        return 1.0;
    }
    let p = hit as f64 / pred.len().max(1) as f64;
    let r = hit as f64 / gt.len().max(1) as f64;
    if p + r == 0.0 { 0.0 } else { 2.0 * p * r / (p + r) }
}

fn lis(v: &[usize]) -> usize {
    let mut tails: Vec<usize> = Vec::new();
    for &x in v {
        match tails.binary_search(&x) {
            Ok(_) => {}
            Err(i) if i == tails.len() => tails.push(x),
            Err(i) => tails[i] = x,
        }
    }
    tails.len()
}

#[derive(Default, Clone)]
struct Scores {
    f1: f64,
    cer: f64,
    order: Option<f64>,
    iou: Option<f64>,
    /// IoU along the writing direction only (what a selection highlight needs).
    xiou: Option<f64>,
    ms: f64,
    pred_words: usize,
}

fn score(case: &Case, layer: &TextLayer, ms: f64) -> Scores {
    let cjk = case.lang.starts_with("zh") || case.lang.starts_with("ja");
    let pred: Vec<(String, Rect)> = layer.words().map(|(_, w)| (norm(&w.text), w.quad.bounds())).collect();
    let gt_tokens: Vec<String> = case.words.iter().flat_map(|w| tokens(&w.text)).collect();
    let pred_tokens: Vec<String> = pred.iter().flat_map(|(t, _)| tokens(t)).collect();
    let mut s = Scores { ms, pred_words: pred.len(), ..Default::default() };
    s.f1 = word_f1(&gt_tokens, &pred_tokens);
    s.cer = cer(&case.copy, &layer.text(), cjk);
    if case.words.is_empty() {
        return s;
    }
    // One-to-one matches: same text, best IoU first.
    let mut by_text: HashMap<&str, Vec<usize>> = HashMap::new();
    for (pi, (t, _)) in pred.iter().enumerate() {
        by_text.entry(t.as_str()).or_default().push(pi);
    }
    let mut cands: Vec<(f32, usize, usize)> = Vec::new();
    for (gi, g) in case.words.iter().enumerate() {
        if let Some(ps) = by_text.get(norm(&g.text).as_str()) {
            for &pi in ps {
                let iou = g.rect.iou(&pred[pi].1);
                if iou > 0.1 {
                    cands.push((iou, gi, pi));
                }
            }
        }
    }
    cands.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    let (mut gu, mut pu) = (vec![false; case.words.len()], vec![false; pred.len()]);
    let mut matches = Vec::new();
    for (iou, gi, pi) in cands {
        if !gu[gi] && !pu[pi] {
            gu[gi] = true;
            pu[pi] = true;
            matches.push((pi, gi, iou));
        }
    }
    if !matches.is_empty() {
        s.iou = Some(matches.iter().map(|m| m.2 as f64).sum::<f64>() / matches.len() as f64);
        let iou1 = |a0: f32, a1: f32, b0: f32, b1: f32| {
            let i = (a1.min(b1) - a0.max(b0)).max(0.0);
            let u = a1.max(b1) - a0.min(b0);
            if u > 0.0 { (i / u) as f64 } else { 0.0 }
        };
        s.xiou = Some(
            matches
                .iter()
                .map(|&(pi, gi, _)| {
                    let (g, p) = (&case.words[gi], pred[pi].1);
                    if g.vertical { iou1(g.rect.y, g.rect.bottom(), p.y, p.bottom()) } else { iou1(g.rect.x, g.rect.right(), p.x, p.right()) }
                })
                .sum::<f64>()
                / matches.len() as f64,
        );
        matches.sort_by_key(|m| m.0);
        let seq: Vec<usize> = matches.iter().map(|m| case.words[m.1].order).collect();
        s.order = Some(lis(&seq) as f64 / seq.len() as f64);
    }
    s
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("bench/data");
    let mut engines = vec!["vision".to_string(), "paddle".to_string()];
    let mut only = Vec::new();
    let mut json_out = None;
    let mut opts = OcrOptions::default();
    // Resample every image (and its ground truth) by this factor: 250/300 shows
    // what rendering at 250 dpi instead of 300 does.
    let mut scale = 1.0f32;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--data" => data = PathBuf::from(args.next().unwrap()),
            "--engines" => engines = args.next().unwrap().split(',').map(String::from).collect(),
            "--only" => only = args.next().unwrap().split(',').map(String::from).collect(),
            "--json" => json_out = args.next(),
            "--fast" => opts.quality = Quality::Fast,
            "--no-refine" => opts.refine_boxes = false,
            "--min-conf" => opts.min_confidence = args.next().unwrap().parse().unwrap(),
            "--scale" => scale = args.next().unwrap().parse().unwrap(),
            other => panic!("unknown argument {other}"),
        }
    }
    let mut cases = load_cases(&data, &only);
    if scale != 1.0 {
        for c in &mut cases {
            let (w, h) = c.image.dimensions();
            let (nw, nh) = ((w as f32 * scale).round() as u32, (h as f32 * scale).round() as u32);
            c.image = image::imageops::resize(&c.image, nw, nh, image::imageops::FilterType::Triangle);
            for wd in &mut c.words {
                wd.rect = Rect::new(wd.rect.x * scale, wd.rect.y * scale, wd.rect.width * scale, wd.rect.height * scale);
            }
        }
    }
    eprintln!("{} cases", cases.len());
    // (engine, [(case, language, scores)])
    type Rows = Vec<(String, String, Scores)>;
    let mut all: Vec<(String, Rows)> = Vec::new();
    for name in &engines {
        let engine = match make_engine(name) {
            Ok(e) => e,
            Err(e) => {
                eprintln!("skipping {name}: {e}");
                continue;
            }
        };
        let mut ocr = Ocr::new();
        ocr.push_engine(std::sync::Arc::from(engine));
        let mut rows = Vec::new();
        for (i, case) in cases.iter().enumerate() {
            let (w, h) = case.image.dimensions();
            let img = ImageRef::new(case.image.as_raw(), w, h, w as usize * 4).unwrap();
            let mut o = opts.clone();
            if case.lang != "en" {
                o.languages = vec![case.lang.clone()];
            }
            let req = OcrRequest::new(img).with_options(o);
            if i == 0 {
                let _ = ocr.recognize(&req); // warm-up
            }
            let t = Instant::now();
            let layer = match ocr.recognize(&req) {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("{name} {}: {e}", case.id);
                    continue;
                }
            };
            let ms = t.elapsed().as_secs_f64() * 1e3;
            let s = score(case, &layer, ms);
            eprintln!(
                "{name:16} {:22} f1 {:5.1}  cer {:5.1}  order {:>5}  iou {:>5}  xiou {:>5}  {:6.0} ms  {} words",
                case.id,
                s.f1 * 100.0,
                s.cer * 100.0,
                s.order.map(|v| format!("{:.1}", v * 100.0)).unwrap_or("-".into()),
                s.iou.map(|v| format!("{:.2}", v)).unwrap_or("-".into()),
                s.xiou.map(|v| format!("{:.2}", v)).unwrap_or("-".into()),
                s.ms,
                s.pred_words
            );
            if let Ok(dir) = std::env::var("BENCH_DUMP") {
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::fs::write(format!("{dir}/{}-{}.json", name.replace(':', "_"), case.id), layer.to_json());
            }
            rows.push((case.id.clone(), case.category.clone(), s));
        }
        all.push((name.clone(), rows));
    }

    // Summary tables by category.
    let mut cats: Vec<String> = Vec::new();
    for c in &cases {
        if !cats.contains(&c.category) {
            cats.push(c.category.clone());
        }
    }
    let text_cats: Vec<&String> = cats.iter().filter(|c| *c != "nontext").collect();
    let mean = |v: Vec<f64>| if v.is_empty() { None } else { Some(v.iter().sum::<f64>() / v.len() as f64) };
    let table = |title: &str, f: &dyn Fn(&Scores) -> Option<f64>, fmt: &dyn Fn(f64) -> String, skip: &[&str]| {
        println!("\n### {title}\n");
        print!("| engine |");
        for c in &text_cats {
            print!(" {c} |");
        }
        println!();
        print!("|---|");
        for _ in &text_cats {
            print!("---|");
        }
        println!();
        for (name, rows) in &all {
            print!("| {name} |");
            for c in &text_cats {
                if skip.contains(&c.as_str()) {
                    print!(" - |");
                    continue;
                }
                let v = mean(rows.iter().filter(|r| &r.1 == *c).filter_map(|r| f(&r.2)).collect());
                print!(" {} |", v.map(fmt).unwrap_or("-".into()));
            }
            println!();
        }
    };
    let pct = |v: f64| format!("{:.1}", v * 100.0);
    table("Word F1 (%)", &|s| Some(s.f1), &pct, &[]);
    table("Copy-text CER (%, lower is better)", &|s| Some(s.cer), &pct, &["figure"]);
    table("Reading order (% of matched words in order)", &|s| s.order, &pct, &["figure", "screenshot"]);
    table("Word box IoU vs glyph boxes", &|s| s.iou, &|v| format!("{v:.2}"), &[]);
    table("Word box IoU along the line (horizontal fit)", &|s| s.xiou, &|v| format!("{v:.2}"), &[]);
    table("Time per image (ms)", &|s| Some(s.ms), &|v| format!("{v:.0}"), &[]);
    println!("\n### Phantom words on non-text images (lower is better)\n");
    println!("| engine | words on {} images | images with any |\n|---|---|---|", cases.iter().filter(|c| c.category == "nontext").count());
    for (name, rows) in &all {
        let nt: Vec<&Scores> = rows.iter().filter(|r| r.1 == "nontext").map(|r| &r.2).collect();
        println!("| {name} | {} | {} |", nt.iter().map(|s| s.pred_words).sum::<usize>(), nt.iter().filter(|s| s.pred_words > 0).count());
    }
    if let Some(p) = json_out {
        let v: Vec<Value> = all
            .iter()
            .map(|(name, rows)| {
                json!({"engine": name, "cases": rows.iter().map(|(id, cat, s)| json!({
                    "id": id, "category": cat, "word_f1": s.f1, "cer": s.cer, "order": s.order, "iou": s.iou, "xiou": s.xiou, "ms": s.ms, "words": s.pred_words
                })).collect::<Vec<_>>()})
            })
            .collect();
        std::fs::write(p, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    }
}
