//! The fidelity sweep's engines (scripts/fidelity.py): one file, one engine, one process, so a crash
//! or a hang is that engine's on that file. Prints JSON lines on stdout as it goes.
//!
//! - `fidelity theirs FILE DIR [PAGES]`: PDFium (`READER_PDFIUM_LIB`) renders the first PAGES
//!   pages at 1x and 2x into DIR (`p{page}@{scale}.png`), its page size in points rounded up as
//!   reader-core does.
//! - `fidelity ours FILE DIR [PAGES] [--against THEIRS_DIR]`: reader-core (the vendored hayro)
//!   renders the same pages; each page's pixels hashed; against PDFium's renders, the share of
//!   pixels that differ (a channel outside the other render's 3×3 range widened by 32, 64 and
//!   128, either way round: anti-aliasing and sub-pixel shifts don't count), and the largest
//!   region of them; mismatching pages written to DIR with PDFium's and a diff beside them.
//!
//! Timings in ms; `rss_mb` is the process's peak.

use reader_core::{CancelToken, Document, RenderRequest};
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::time::Instant;

const SCALES: [f32; 2] = [1.0, 2.0];
/// Pages bigger than this (whole) aren't rendered by `ours`.
const MAX_PIXELS: f64 = 80e6;

fn emit(s: String) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{s}");
    let _ = o.flush();
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars().take(300) {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push(' '),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn peak_mb() -> u64 {
    std::fs::read_to_string("/proc/self/status").ok().and_then(|s| s.lines().find(|l| l.starts_with("VmHWM:")).and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())).unwrap_or(0) / 1024
}

fn save_png(path: &Path, w: u32, h: u32, rgba: &[u8]) {
    let f = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let mut e = png::Encoder::new(f, w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::Fast);
    e.write_header().unwrap().write_image_data(rgba).unwrap();
}

fn load_png(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    let d = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).ok()?));
    let mut r = d.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    (info.color_type == png::ColorType::Rgba).then_some((info.width, info.height, buf))
}

fn panic_text(e: Box<dyn std::any::Any + Send>) -> String {
    e.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| e.downcast_ref::<String>().cloned()).unwrap_or_else(|| "panic".into())
}

fn theirs(file: &str, dir: &Path, pages: usize) {
    use pdfium_render::prelude::*;
    let lib = std::env::var_os("READER_PDFIUM_LIB").expect("READER_PDFIUM_LIB");
    let pdfium = Pdfium::new(Pdfium::bind_to_library(lib).expect("load PDFium"));
    let t = Instant::now();
    let doc = match pdfium.load_pdf_from_file(file, None) {
        Ok(d) => d,
        Err(e) => return emit(format!("{{\"ev\":\"open\",\"ok\":false,\"error\":{},\"ms\":{:.1}}}", esc(&format!("{e:?}")), t.elapsed().as_secs_f64() * 1000.0)),
    };
    let n = doc.pages().len() as usize;
    emit(format!("{{\"ev\":\"open\",\"ok\":true,\"pages\":{n},\"ms\":{:.1}}}", t.elapsed().as_secs_f64() * 1000.0));
    for p in 0..n.min(pages) {
        let Ok(page) = doc.pages().get(p as i32) else {
            emit(format!("{{\"ev\":\"page\",\"page\":{p},\"ok\":false,\"error\":\"get\"}}"));
            continue;
        };
        let (wp, hp) = (page.width().value, page.height().value);
        for s in SCALES {
            let (w, h) = (((wp * s).ceil().max(1.0)) as i32, ((hp * s).ceil().max(1.0)) as i32);
            let t = Instant::now();
            let cfg = PdfRenderConfig::new().set_target_size(w, h).render_form_data(true).render_annotations(true);
            match page.render_with_config(&cfg) {
                Ok(bm) => {
                    let ms = t.elapsed().as_secs_f64() * 1000.0;
                    save_png(&dir.join(format!("p{p}@{s}.png")), bm.width() as u32, bm.height() as u32, &bm.as_rgba_bytes());
                    emit(format!("{{\"ev\":\"page\",\"page\":{p},\"scale\":{s},\"ok\":true,\"w\":{},\"h\":{},\"pt\":[{wp:.2},{hp:.2}],\"ms\":{ms:.1}}}", bm.width(), bm.height()));
                }
                Err(e) => emit(format!("{{\"ev\":\"page\",\"page\":{p},\"scale\":{s},\"ok\":false,\"error\":{}}}", esc(&format!("{e:?}")))),
            }
        }
    }
    emit(format!("{{\"ev\":\"done\",\"rss_mb\":{}}}", peak_mb()));
}

/// Pixels that differ: a channel outside the other's 3×3 range widened by `t`, either way round.
fn differs(a: &[u8], b: &[u8], w: usize, h: usize, t: u8) -> Vec<bool> {
    let at = |d: &[u8], x: isize, y: isize, c: usize| if x < 0 || y < 0 || x >= w as isize || y >= h as isize { 255 } else { d[(y as usize * w + x as usize) * 4 + c] };
    let inside = |d: &[u8], x: usize, y: usize, c: usize, v: u8| {
        let (mut lo, mut hi) = (255u8, 0u8);
        for dy in -1..=1 {
            for dx in -1..=1 {
                let p = at(d, x as isize + dx, y as isize + dy, c);
                (lo, hi) = (lo.min(p), hi.max(p));
            }
        }
        lo.saturating_sub(t) <= v && v <= hi.saturating_add(t)
    };
    let mut out = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            if (0..3).all(|c| a[i + c].abs_diff(b[i + c]) <= t) {
                continue;
            }
            out[y * w + x] = (0..3).any(|c| !inside(b, x, y, c, a[i + c]) || !inside(a, x, y, c, b[i + c]));
        }
    }
    out
}

/// Both renders on one canvas (white past either's edge).
fn padded(w: usize, h: usize, (sw, sh, d): (u32, u32, &[u8])) -> Vec<u8> {
    let mut o = vec![255u8; w * h * 4];
    for y in 0..(sh as usize).min(h) {
        let n = (sw as usize).min(w) * 4;
        o[y * w * 4..y * w * 4 + n].copy_from_slice(&d[y * sw as usize * 4..y * sw as usize * 4 + n]);
    }
    o
}

fn ours(file: &str, dir: &Path, pages: usize, against: Option<&Path>) {
    use std::hash::{Hash, Hasher};
    let t = Instant::now();
    let doc = match catch_unwind(|| Document::open(file)) {
        Ok(Ok(d)) => d,
        Ok(Err(e)) => return emit(format!("{{\"ev\":\"open\",\"ok\":false,\"error\":{},\"ms\":{:.1}}}", esc(&e.to_string()), t.elapsed().as_secs_f64() * 1000.0)),
        Err(e) => return emit(format!("{{\"ev\":\"open\",\"ok\":false,\"panic\":{}}}", esc(&panic_text(e)))),
    };
    let n = match catch_unwind(AssertUnwindSafe(|| doc.page_count())) {
        Ok(n) => n,
        Err(e) => return emit(format!("{{\"ev\":\"open\",\"ok\":false,\"panic\":{}}}", esc(&panic_text(e)))),
    };
    emit(format!("{{\"ev\":\"open\",\"ok\":true,\"pages\":{n},\"ms\":{:.1}}}", t.elapsed().as_secs_f64() * 1000.0));
    for p in 0..n.min(pages) {
        for s in SCALES {
            // A whole page this big is drawn in tiles by the app; whole, it only tests memory.
            if let Ok(size) = doc.page_size(p)
                && (size.w * s).ceil() as f64 * (size.h * s).ceil() as f64 > MAX_PIXELS
            {
                emit(format!("{{\"ev\":\"page\",\"page\":{p},\"scale\":{s},\"ok\":true,\"skipped\":\"over {MAX_PIXELS} pixels\"}}"));
                continue;
            }
            let t = Instant::now();
            let r = catch_unwind(AssertUnwindSafe(|| doc.render(&RenderRequest::page(p, s), &CancelToken::new())));
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            let bm = match r {
                Ok(Ok(bm)) => bm,
                Ok(Err(e)) => {
                    emit(format!("{{\"ev\":\"page\",\"page\":{p},\"scale\":{s},\"ok\":false,\"error\":{},\"ms\":{ms:.1}}}", esc(&e.to_string())));
                    continue;
                }
                Err(e) => {
                    emit(format!("{{\"ev\":\"page\",\"page\":{p},\"scale\":{s},\"ok\":false,\"panic\":{},\"ms\":{ms:.1}}}", esc(&panic_text(e))));
                    continue;
                }
            };
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            bm.data.hash(&mut hs);
            let mut line = format!("{{\"ev\":\"page\",\"page\":{p},\"scale\":{s},\"ok\":true,\"w\":{},\"h\":{},\"hash\":\"{:016x}\",\"truncated\":{},\"ms\":{ms:.1}", bm.width, bm.height, hs.finish(), bm.truncated);
            if let Some(png) = against.map(|d| d.join(format!("p{p}@{s}.png"))).and_then(|p| load_png(&p)) {
                let (w, h) = (bm.width.max(png.0) as usize, bm.height.max(png.1) as usize);
                let (a, b) = (padded(w, h, (bm.width, bm.height, &bm.data)), padded(w, h, (png.0, png.1, &png.2)));
                let mut fr = Vec::new();
                let mut worst = Vec::new();
                for t in [32u8, 64, 128] {
                    let d = differs(&a, &b, w, h, t);
                    fr.push(d.iter().filter(|&&x| x).count() as f64 / (w * h) as f64);
                    if t == 64 {
                        worst = d;
                    }
                }
                let (_, regions) = reader_core::compare::visual::regions(w as u32, h as u32, 1, |x, y| worst[y as usize * w + x as usize]);
                let big = regions.iter().map(|r| (r.x1 - r.x0) as f64 * (r.y1 - r.y0) as f64).fold(0.0, f64::max) / (w * h) as f64;
                line.push_str(&format!(",\"theirs\":[{},{}],\"diff32\":{:.5},\"diff64\":{:.5},\"diff128\":{:.5},\"region\":{big:.5}", png.0, png.1, fr[0], fr[1], fr[2]));
                if fr[1] > 0.001 && s == 1.0 {
                    save_png(&dir.join(format!("p{p}@{s}.ours.png")), bm.width, bm.height, &bm.data);
                    let mut img = vec![0u8; w * h * 4];
                    for i in 0..w * h {
                        let g = (255 - (255 - a[i * 4 + 1].min(b[i * 4 + 1]) as u32) * 30 / 100) as u8;
                        img[i * 4..i * 4 + 4].copy_from_slice(&if worst[i] { [230, 40, 40, 255] } else { [g, g, g, 255] });
                    }
                    save_png(&dir.join(format!("p{p}@{s}.diff.png")), w as u32, h as u32, &img);
                }
            }
            line.push('}');
            emit(line);
        }
    }
    emit(format!("{{\"ev\":\"done\",\"rss_mb\":{}}}", peak_mb()));
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = Path::new(&a[2]);
    std::fs::create_dir_all(dir).unwrap();
    let pages = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(2);
    let against = a.iter().position(|x| x == "--against").map(|i| Path::new(&a[i + 1]));
    // Panics are reported per page; keep their default message off stderr's noise.
    std::panic::set_hook(Box::new(|_| {}));
    match a[0].as_str() {
        "theirs" => theirs(&a[1], dir, pages),
        "ours" => ours(&a[1], dir, pages, against),
        _ => eprintln!("fidelity theirs|ours FILE DIR [PAGES] [--against DIR]"),
    }
}
