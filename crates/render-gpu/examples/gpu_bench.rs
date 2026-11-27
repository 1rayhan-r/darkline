//! GPU renderer against the CPU renderer: fidelity and speed.
//!
//!   cargo run --release -p reader-render-gpu --example gpu_bench -- fidelity [--scale 2] [--pages 1-3] [--out DIR] FILE...
//!   cargo run --release -p reader-render-gpu --example gpu_bench -- zoom [--page 1] [--view 3024x1964] FILE
//!
//! fidelity: whole pages at `scale` on both, SSIM (luma, 8x8 windows) and the share of pixels
//! off by more than 48/255. zoom: a continuous zoom from fit-width to 8x on the page's middle;
//! GPU frame times from one scene, against the CPU's time to a sharp view at each step.

use reader_core::{CancelToken, Document, PixelRect, RenderRequest, TILE};
use reader_render_gpu::{Gpu, PageScene, Placement, Renderer};
use std::time::Instant;
use vello::kurbo::Affine;
use vello::peniko::color::palette::css::{GRAY, WHITE};

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

fn flag(a: &[String], k: &str) -> Option<String> {
    a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned()
}

fn files(a: &[String]) -> Vec<String> {
    let mut out = vec![];
    let mut i = 2;
    while i < a.len() {
        if a[i] == "--bitmap-glyphs" || a[i] == "--native" || a[i] == "--gpu-only" { i += 1; } else if a[i].starts_with("--") { i += 2; } else { out.push(a[i].clone()); i += 1; }
    }
    out
}

fn save(path: &str, w: u32, h: u32, d: &[u8]) {
    let f = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let mut e = png::Encoder::new(f, w, h);
    e.set_color(png::ColorType::Rgba);
    e.write_header().unwrap().write_image_data(d).unwrap();
}

/// `--native`: Rune's native Metal backend (what the app draws with on macOS); else wgpu's.
fn device(a: &[String]) -> reader_core::Result<Gpu> {
    #[cfg(target_os = "macos")]
    if a.iter().any(|x| x == "--native") {
        return Gpu::from_instance(rune_gpu::metal::instance());
    }
    let _ = a;
    Gpu::headless()
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let t = Instant::now();
    let gpu = device(&a).expect("gpu");
    let mut r = Renderer::new(&gpu.device).expect("renderer");
    eprintln!("adapter {}, device + renderer {:.0} ms", gpu.adapter, ms(t));
    match a.get(1).map(String::as_str) {
        Some("fidelity") => fidelity(&a, &gpu, &mut r),
        Some("zoom") => zoom(&a, &gpu, &mut r),
        Some("profile") => profile(&a),
        _ => eprintln!("usage: gpu_bench fidelity|zoom ..."),
    }
}

fn fidelity(a: &[String], gpu: &Gpu, r: &mut Renderer) {
    let scale: f32 = flag(a, "--scale").and_then(|s| s.parse().ok()).unwrap_or(2.0);
    let out = flag(a, "--out");
    for file in files(a) {
        let doc = Document::open(&file).expect("open");
        let pages = match flag(a, "--pages") {
            Some(p) => reader_core::parse_page_range(&p, doc.page_count()).expect("pages"),
            None => vec![0],
        };
        let stem = std::path::Path::new(&file).file_stem().unwrap().to_string_lossy().to_string();
        for page in pages {
            let c = CancelToken::new();
            let t = Instant::now();
            let cpu = doc.render(&RenderRequest::page(page, scale), &c).expect("cpu");
            let cpu_ms = ms(t);
            let t = Instant::now();
            let opts = reader_core::display::ListOptions { vector_glyphs: !a.iter().any(|x| x == "--bitmap-glyphs"), ..Default::default() };
            let scene = PageScene::build_with(&doc, page, scale, opts).expect("scene");
            let build_ms = ms(t);
            let t = Instant::now();
            let gpu_bmp = r.render_page(gpu, &scene, scale, None).expect("gpu");
            let first_ms = ms(t);
            let t = Instant::now();
            let tex = reader_render_gpu::target_texture(&gpu.device, cpu.width, cpu.height);
            let view = tex.create_view(&Default::default());
            let pl = [Placement { scene: &scene, transform: Affine::scale(scale as f64) }];
            r.render(gpu, &view, cpu.width, cpu.height, WHITE, &pl).unwrap();
            reader_render_gpu::wait(gpu);
            let gpu_ms = ms(t);
            let (ssim, off) = reader_render_gpu::compare::ssim(cpu.width, cpu.height, &cpu.data, &gpu_bmp.data);
            println!(
                "{{\"file\":\"{stem}\",\"page\":{},\"scale\":{scale},\"w\":{},\"h\":{},\"ssim\":{ssim:.4},\"off48\":{off:.5},\"cpu_ms\":{cpu_ms:.1},\"list_and_encode_ms\":{build_ms:.1},\"gpu_first_ms\":{first_ms:.1},\"gpu_ms\":{gpu_ms:.1},\"fallback\":{},\"dropped\":{},\"scene_mb\":{:.1}}}",
                page + 1, cpu.width, cpu.height, scene.fallback().is_some(), scene.dropped(), scene.bytes() as f64 / 1048576.0
            );
            if let Some(dir) = &out {
                std::fs::create_dir_all(dir).unwrap();
                save(&format!("{dir}/{stem}_p{}_cpu.png", page + 1), cpu.width, cpu.height, &cpu.data);
                save(&format!("{dir}/{stem}_p{}_gpu.png", page + 1), cpu.width, cpu.height, &gpu_bmp.data);
            }
        }
    }
}

/// Where a page's GPU scene build goes, in a fresh document each time (no caches): recording the
/// display list with outline glyphs (interpretation), encoding it for vello, against what the
/// CPU path does for the same view (its own list with glyph bitmaps; the preview).
fn profile(a: &[String]) {
    use reader_core::display::ListOptions;
    let file = &files(a)[0];
    let page: usize = flag(a, "--page").and_then(|s| s.parse().ok()).unwrap_or(1) - 1;
    let scale: f32 = flag(a, "--scale").and_then(|s| s.parse().ok()).unwrap_or(1.34);
    let runs: usize = flag(a, "--runs").and_then(|s| s.parse().ok()).unwrap_or(3);
    let med = |mut v: Vec<f64>| { v.sort_by(f64::total_cmp); v[v.len() / 2] };
    let (mut rec, mut enc, mut rec_cpu, mut prev, mut whole) = (vec![], vec![], vec![], vec![], vec![]);
    let (mut ops, mut mb, mut scene_mb) = (0, 0.0, 0.0);
    for _ in 0..runs {
        let doc = Document::open(file).expect("open");
        let size = doc.page_size(page).unwrap();
        let t = Instant::now();
        let list = doc.display_list(page, scale, ListOptions::default()).expect("list");
        rec.push(ms(t));
        let t = Instant::now();
        let scene = PageScene::from_list(&list, page, (size.w, size.h));
        enc.push(ms(t));
        ops = list.ops();
        mb = list.bytes() as f64 / 1048576.0;
        scene_mb = scene.bytes() as f64 / 1048576.0;
        if runs == 1 {
            eprintln!("scene segments: {}", scene.segments());
        }
        if a.iter().any(|x| x == "--gpu-only") {
            rec_cpu.push(0.0);
            prev.push(0.0);
            whole.push(0.0);
            continue;
        }
        let doc = Document::open(file).expect("open");
        let t = Instant::now();
        let _ = doc.display_list(page, scale, ListOptions { vector_glyphs: false, ..Default::default() });
        rec_cpu.push(ms(t));
        let doc = Document::open(file).expect("open");
        let t = Instant::now();
        let _ = doc.render(&RenderRequest::page(page, 640.0 / size.w.max(size.h)), &CancelToken::new());
        prev.push(ms(t));
        let t = Instant::now();
        let _ = doc.render(&RenderRequest::page(page, scale).threads(8), &CancelToken::new());
        whole.push(ms(t));
    }
    println!(
        "{{\"file\":\"{file}\",\"page\":{},\"scale\":{scale},\"ops\":{ops},\"list_mb\":{mb:.1},\"scene_mb\":{scene_mb:.1},\"gpu_record_ms\":{:.1},\"gpu_encode_ms\":{:.1},\"cpu_record_ms\":{:.1},\"preview_ms\":{:.1},\"cpu_whole_page_8t_ms\":{:.1}}}",
        page + 1, med(rec), med(enc), med(rec_cpu), med(prev), med(whole)
    );
}

/// CPU: record the list at `scale` and draw the view's tiles on `threads` threads.
fn cpu_sharp(doc: &Document, page: usize, scale: f32, view: (u32, u32, u32, u32), threads: usize) -> f64 {
    let (vx, vy, vw, vh) = view;
    let size = doc.page_size(page).unwrap();
    let (fw, fh) = RenderRequest::full_pixels(size, scale);
    let mut tiles = vec![];
    for row in vy / TILE..=((vy + vh).min(fh) - 1) / TILE {
        for col in vx / TILE..=((vx + vw).min(fw) - 1) / TILE {
            tiles.push((col, row));
        }
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let t = Instant::now();
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(&(col, row)) = tiles.get(i) else { break };
                let req = RenderRequest::page(page, scale).region(PixelRect::new(col * TILE, row * TILE, TILE, TILE));
                let _ = doc.render(&req, &CancelToken::new());
            });
        }
    });
    ms(t)
}

fn zoom(a: &[String], gpu: &Gpu, r: &mut Renderer) {
    let file = &files(a)[0];
    let page: usize = flag(a, "--page").and_then(|s| s.parse().ok()).unwrap_or(1) - 1;
    let (vw, vh) = flag(a, "--view").and_then(|s| s.split_once('x').map(|(w, h)| (w.parse().unwrap(), h.parse().unwrap()))).unwrap_or((3024u32, 1964u32));
    let steps: usize = flag(a, "--steps").and_then(|s| s.parse().ok()).unwrap_or(120);
    let base: f32 = flag(a, "--base").and_then(|s| s.parse().ok()).unwrap_or(2.0);
    let doc = Document::open(file).expect("open");
    let size = doc.page_size(page).unwrap();
    let fit = vw as f32 / size.w;

    let t = Instant::now();
    let scene = PageScene::build(&doc, page, base).expect("scene");
    let build_ms = ms(t);
    eprintln!("scene at {base}x: {build_ms:.0} ms (list + encode), {:.1} MB, fallback {:?}", scene.bytes() as f64 / 1048576.0, scene.fallback());

    let tex = reader_render_gpu::target_texture(&gpu.device, vw, vh);
    let view = tex.create_view(&Default::default());
    // Fit width to 8x, zooming on the page's middle.
    let at = |z: f32| {
        let cx = size.w as f64 / 2.0;
        let cy = size.h as f64 / 2.0;
        Affine::translate((vw as f64 / 2.0, vh as f64 / 2.0)) * Affine::scale(z as f64) * Affine::translate((-cx, -cy))
    };
    let zs: Vec<f32> = (0..steps).map(|i| fit * (8.0 / fit).powf(i as f32 / (steps - 1) as f32)).collect();
    // Warm up (pipelines, image uploads, work buffers sized).
    let t = Instant::now();
    r.render_complete(gpu, &view, vw, vh, GRAY, &[Placement { scene: &scene, transform: at(zs[0]) }]).unwrap();
    eprintln!("first frame {:.1} ms, work buffers {:.0} MB", ms(t), r.work_bytes() as f64 / 1048576.0);
    let mut frames = vec![];
    let mut retries = 0;
    for &z in &zs {
        let t = Instant::now();
        loop {
            r.render(gpu, &view, vw, vh, GRAY, &[Placement { scene: &scene, transform: at(z) }]).unwrap();
            if r.last_frame_ok(gpu, true) != Some(false) || retries >= 1000 {
                break;
            }
            retries += 1;
        }
        frames.push(ms(t));
    }
    eprintln!("retries {retries}, work buffers {:.0} MB", r.work_bytes() as f64 / 1048576.0);
    let mut s = frames.clone();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let pct = |p: f64| s[((s.len() - 1) as f64 * p) as usize];
    println!("{{\"file\":\"{file}\",\"page\":{},\"view\":\"{vw}x{vh}\",\"scene_build_ms\":{build_ms:.1},\"gpu_frame_p50\":{:.2},\"gpu_frame_p95\":{:.2},\"gpu_frame_max\":{:.2},\"frames\":{}}}", page + 1, pct(0.5), pct(0.95), s[s.len() - 1], frames.len());
    if let Some(dir) = flag(a, "--out") {
        std::fs::create_dir_all(&dir).unwrap();
        for z in [zs[0], zs[steps / 2], zs[steps - 1]] {
            let b = r.render_bitmap(gpu, vw, vh, GRAY, &[Placement { scene: &scene, transform: at(z) }]).unwrap();
            save(&format!("{dir}/zoom_{:.2}.png", z), vw, vh, &b.data);
        }
    }

    // CPU: time to sharp view at a few zoom levels (fresh list per scale, 8 threads), and the
    // GPU's: an exact-scale scene (images and hinting at the new scale) plus one frame.
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(8).saturating_sub(2).clamp(2, 8);
    for &z in &[zs[steps / 4], zs[steps / 2], zs[3 * steps / 4], zs[steps - 1]] {
        let z = (z * 256.0).round() / 256.0;
        let (fw, fh) = RenderRequest::full_pixels(size, z);
        let vx = (fw / 2).saturating_sub(vw / 2);
        let vy = (fh / 2).saturating_sub(vh / 2);
        let cpu = cpu_sharp(&doc, page, z, (vx, vy, vw.min(fw), vh.min(fh)), threads);
        let t = Instant::now();
        let exact = PageScene::build(&doc, page, z.min(16.0));
        let enc = ms(t);
        let t = Instant::now();
        if let Ok(exact) = &exact {
            r.render_complete(gpu, &view, vw, vh, GRAY, &[Placement { scene: exact, transform: at(z) }]).unwrap();
        }
        let frame = ms(t);
        println!("{{\"zoom\":{z:.2},\"cpu_sharp_ms\":{cpu:.1},\"cpu_threads\":{threads},\"gpu_frame_from_base_scene_ms\":\"see p50\",\"gpu_exact_scene_ms\":{enc:.1},\"gpu_exact_frame_ms\":{frame:.1}}}");
    }
}
