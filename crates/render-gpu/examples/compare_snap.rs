//! SSIM of a snapshot (a page drawn from its top-left corner at `zoom` points per point, at 2x
//! device scale) against the CPU renderer, and of the GPU renderer at the same view.
//!   cargo run --release -p reader-render-gpu --example compare_snap -- SNAP.png FILE PAGE ZOOM

use reader_core::{CancelToken, Document, PixelRect, RenderRequest};
use reader_render_gpu::{Gpu, PageScene, Renderer, compare};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&a[1]).unwrap()));
    let mut rd = dec.read_info().unwrap();
    let mut buf = vec![0; rd.output_buffer_size().unwrap()];
    let info = rd.next_frame(&mut buf).unwrap();
    let (w, h) = (info.width, info.height);
    let snap: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => buf[..(w * h * 4) as usize].to_vec(),
        png::ColorType::Rgb => buf[..(w * h * 3) as usize].chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        c => panic!("{c:?}"),
    };
    let doc = Document::open(&a[2]).unwrap();
    let page: usize = a[3].parse::<usize>().unwrap() - 1;
    // `fit`: the page's width across 1180 points, as rune_canvas lays it out.
    let zoom: f32 = a.get(4).and_then(|z| z.parse().ok()).unwrap_or_else(|| 1180.0 / doc.page_size(page).unwrap().w);
    let scale = zoom * 2.0;
    let region = PixelRect::new(0, 0, w, h);
    let cpu = doc.render(&RenderRequest::page(page, scale).region(region), &CancelToken::new()).unwrap();
    let (cw, ch) = (cpu.width.min(w), cpu.height.min(h));
    let crop = |d: &[u8], dw: u32| -> Vec<u8> { (0..ch).flat_map(|y| d[((y * dw) * 4) as usize..((y * dw + cw) * 4) as usize].to_vec()).collect() };
    let (s, off) = compare::ssim(cw, ch, &crop(&cpu.data, cpu.width), &crop(&snap, w));
    println!("snapshot vs CPU: SSIM {s:.4}, {:.2}% pixels off", off * 100.0);
    let gpu = Gpu::headless().unwrap();
    let mut r = Renderer::new(&gpu.device).unwrap();
    let scene = PageScene::build(&doc, page, scale).unwrap();
    let g = r.render_page(&gpu, &scene, scale, Some(region)).unwrap();
    let (s, off) = compare::ssim(cw, ch, &crop(&cpu.data, cpu.width), &crop(&g.data, g.width));
    println!("vello vs CPU (same view): SSIM {s:.4}, {:.2}% pixels off", off * 100.0);
}
