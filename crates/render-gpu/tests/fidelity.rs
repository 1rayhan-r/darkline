//! The GPU renderer against the CPU renderer on corpus pages. Skips without the corpus
//! (`scripts/fetch-corpus.sh`) or a GPU.

use reader_core::display::ListOptions;
use reader_core::{CancelToken, Document, RenderRequest};
use reader_render_gpu::{Gpu, PageScene, Renderer, compare};
use std::path::Path;

/// Whether DX12 compiles with DXC here: on Windows a release ships `dxcompiler.dll` beside the
/// app; the tests copy the Windows SDK's (or `READER_DXC`'s) beside themselves the same way.
/// Elsewhere there's no DX12, so it doesn't matter.
fn dxc() -> bool {
    if !cfg!(windows) {
        return true;
    }
    static DXC: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *DXC.get_or_init(|| {
        let to = std::env::current_exe().unwrap().with_file_name("dxcompiler.dll");
        let sdk = r"C:\Program Files (x86)\Windows Kits\10\Redist\D3D\x64\dxcompiler.dll";
        let from = std::env::var_os("READER_DXC").unwrap_or(sdk.into());
        to.is_file() || std::fs::copy(from, &to).is_ok()
    })
}

fn corpus(name: &str) -> Option<Document> {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus").join(name);
    p.exists().then(|| Document::open(&p).expect("open"))
}

#[test]
fn gpu_pages_match_cpu() {
    let dxc = dxc();
    let Ok(gpu) = Gpu::headless() else {
        eprintln!("no GPU: skipped");
        return;
    };
    let mut r = Renderer::new(&gpu.device).expect("renderer");
    // (file, page, SSIM floor with outline glyphs). With the CPU's glyph bitmaps pages reach
    // 0.9999-1.0, except nearest-neighbour images that round half-texel positions differently
    // (the progit cover, 0.994); outlines differ in small-text anti-aliasing.
    let cases = [
        ("attention.pdf", 0, 0.975),
        ("f1040.pdf", 0, 0.99),
        ("udhr_chn.pdf", 0, 0.99),
        ("udhr_ar.pdf", 0, 0.99),
        ("scan_harryallen.pdf", 0, 0.99),
        ("progit.pdf", 0, 0.99),
        ("map_sf_north.pdf", 0, 0.99),
    ];
    let mut ran = 0;
    for (file, page, floor) in cases {
        // FXC's vello never finishes the map's frame on Intel UHD Graphics, and its device can't be
        // dropped after (the app draws that page with CPU tiles).
        if file == "map_sf_north.pdf" && !dxc {
            eprintln!("{file}: skipped, no DXC (READER_DXC or the Windows SDK)");
            continue;
        }
        let Some(doc) = corpus(file) else { continue };
        let cpu = doc.render(&RenderRequest::page(page, 2.0), &CancelToken::new()).unwrap();
        for (opts, floor) in [(ListOptions::default(), floor), (ListOptions { vector_glyphs: false, ..Default::default() }, 0.99)] {
            let scene = PageScene::build_with(&doc, page, 2.0, opts).unwrap();
            let out = r.render_page(&gpu, &scene, 2.0, None).unwrap();
            assert_eq!((out.width, out.height), (cpu.width, cpu.height));
            let (s, off) = compare::ssim(cpu.width, cpu.height, &cpu.data, &out.data);
            eprintln!("{file} p{} vector_glyphs={}: SSIM {s:.4}, {:.2}% pixels off", page + 1, opts.vector_glyphs, off * 100.0);
            assert!(s >= floor, "{file} page {}: SSIM {s:.4} < {floor}", page + 1);
        }
        ran += 1;
    }
    if ran == 0 {
        eprintln!("no corpus: skipped");
    }
}

#[test]
fn regions_match_whole_pages() {
    dxc();
    let (Ok(gpu), Some(doc)) = (Gpu::headless(), corpus("attention.pdf")) else { return };
    let mut r = Renderer::new(&gpu.device).unwrap();
    let scene = PageScene::build(&doc, 0, 2.0).unwrap();
    let whole = r.render_page(&gpu, &scene, 2.0, None).unwrap();
    let region = reader_core::PixelRect::new(300, 500, 512, 512);
    let tile = r.render_page(&gpu, &scene, 2.0, Some(region)).unwrap();
    let mut worst = (0, 0, 0);
    let mut off = 0;
    for y in 0..512 {
        let a = &whole.data[(((500 + y) * whole.width + 300) * 4) as usize..][..512 * 4];
        let b = &tile.data[(y * 512 * 4) as usize..][..512 * 4];
        for (x, (p, q)) in a.chunks(4).zip(b.chunks(4)).enumerate() {
            let d = p.iter().zip(q).map(|(p, q)| (*p as i32 - *q as i32).abs()).max().unwrap();
            off += (d > 2) as usize;
            if d > worst.0 {
                worst = (d, x, y);
            }
        }
    }
    // Anti-aliasing shifts slightly with the alignment to vello's 16-pixel tiles, so a region
    // isn't bit-identical to the whole page. Measured: Apple M5 at most 7/255 on 0.2% of pixels;
    // NVIDIA RTX 5090 (Vulkan) at most 15/255 on 0.18% (its pages match the CPU's, SSIM
    // 0.98-1.00, as Apple's do).
    eprintln!("region vs whole page: worst {} at {},{}; {off} pixels off by more than 2", worst.0, worst.1, worst.2);
    assert!(worst.0 <= 16 && off < 512 * 512 / 100, "{off} pixels differ, worst by {}", worst.0);
}
