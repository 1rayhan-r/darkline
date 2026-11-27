//! Blank-check miss test: runs GrayImage::is_blank on bench/data/blank (made by
//! bench/blank_set.py) and, with --vision, what Vision reads on each image.
//! A "content" image called blank is a miss; the requirement is zero.

use std::path::PathBuf;

use reader_ocr::*;

fn main() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("bench/data/blank");
    let vision = std::env::args().any(|a| a == "--vision");
    let manifest: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(dir.join("manifest.json")).expect("run bench/blank_set.py")).unwrap();
    let ocr = Ocr::platform_default(None).ok();
    let (mut misses, mut content, mut skipped, mut blanks) = (0, 0, 0, 0);
    for m in &manifest {
        let img = image::open(dir.join(m["file"].as_str().unwrap())).unwrap().to_rgba8();
        let (w, h) = img.dimensions();
        let r = ImageRef::new(img.as_raw(), w, h, w as usize * 4).unwrap();
        let dpi = m["dpi"].as_f64().unwrap() as f32;
        let t = std::time::Instant::now();
        let gray = r.to_gray();
        let blank = gray.is_blank(dpi / 25.4);
        if std::env::var_os("READER_BLANK_DEBUG").is_some()
            && let Some(m) = gray.marks(dpi / 25.4)
        {
            let mut v: Vec<String> = m.marks.iter().map(|k| format!("{:.1}mm/{:.0}{}", k.size(), k.contrast, if k.in_margin { "e" } else { "" })).collect();
            v.sort();
            eprintln!("{} sigma {:.1} marks {}: {}", m.marks.len(), m.sigma, m.marks.len(), v.iter().rev().take(10).cloned().collect::<Vec<_>>().join(" "));
        }
        let ms = t.elapsed().as_secs_f32() * 1e3;
        let expect_blank = m["expect"] == "blank";
        let mut seen = String::new();
        if vision && let Some(ocr) = &ocr {
            let o = OcrOptions { skip_blank: false, ..Default::default() };
            seen = ocr.recognize(&OcrRequest::new(r).with_options(o)).map(|l| l.text().replace('\n', " / ")).unwrap_or_default();
        }
        if expect_blank {
            blanks += 1;
            skipped += blank as usize;
        } else {
            content += 1;
            misses += blank as usize;
        }
        let verdict = match (expect_blank, blank) {
            (false, true) => "MISS",
            (true, true) => "skip",
            (true, false) => "run (blank page not skipped)",
            (false, false) => "run",
        };
        println!("{:52} {:>5.1} ms  {verdict:30} {}", m["file"].as_str().unwrap(), ms, if vision { format!("vision: {seen:?}") } else { String::new() });
    }
    println!("\ncontent images: {content}, called blank (misses): {misses}");
    println!("blank images: {blanks}, skipped: {skipped}");
    if misses > 0 {
        std::process::exit(1);
    }
}