use crate::Common;
use crate::out::{Fail, print_json, r2, schema};
use clap::Args;
use reader_core::{CancelToken, PixelRect, RenderRequest};
use serde::Serialize;
use std::io::Write;

#[derive(Args)]
pub struct RenderArgs {
    #[command(flatten)]
    pub common: Common,
    /// Pixels per point (1 = 72 dpi). Default 2.
    #[arg(long, conflicts_with_all = ["dpi", "width"])]
    pub scale: Option<f32>,
    /// Dots per inch.
    #[arg(long, conflicts_with = "width")]
    pub dpi: Option<f32>,
    /// Output width in pixels (height follows the page's aspect ratio).
    #[arg(long)]
    pub width: Option<u32>,
    /// Only this region, in page points from the top-left: `x,y,w,h`.
    #[arg(long)]
    pub region: Option<String>,
    /// Output path; `{page}` is replaced by the 1-based page number; `-` writes one PNG to stdout.
    #[arg(short, long, default_value = "page-{page}.png")]
    pub output: String,
    /// Leave out annotation appearances (form fields, stamps).
    #[arg(long)]
    pub no_annotations: bool,
    /// Rasteriser threads per page (0: up to 8, from the core count).
    #[arg(long, default_value_t = 0)]
    pub raster_threads: u16,
}

#[derive(Serialize)]
struct Output {
    page: usize,
    path: String,
    width: u32,
    height: u32,
    scale: f32,
    ms: f32,
    /// Drawing stopped at the safety budget (a hostile or absurdly heavy page).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    truncated: bool,
}

#[derive(Serialize)]
struct Rendered {
    schema: String,
    outputs: Vec<Output>,
}

fn parse_region(s: &str) -> Result<[f32; 4], Fail> {
    let v: Vec<f32> = s.split(',').map(|p| p.trim().parse::<f32>()).collect::<Result<_, _>>().map_err(|_| Fail::usage(format!("--region `{s}` is not x,y,w,h")))?;
    match v[..] {
        [x, y, w, h] if w > 0.0 && h > 0.0 && x >= 0.0 && y >= 0.0 => Ok([x, y, w, h]),
        _ => Err(Fail::usage(format!("--region `{s}` is not x,y,w,h with a positive size"))),
    }
}

pub fn encode_png(w: u32, h: u32, rgba: &[u8], out: impl Write) -> Result<(), Fail> {
    let mut e = png::Encoder::new(out, w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::Fast);
    let mut wr = e.write_header().map_err(|e| Fail::io(e.to_string()))?;
    wr.write_image_data(rgba).map_err(|e| Fail::io(e.to_string()))
}

pub fn run(a: &RenderArgs) -> Result<(), Fail> {
    let doc = a.common.open()?;
    let pages = a.common.pages(&doc)?;
    if a.output == "-" && pages.len() != 1 {
        return Err(Fail::usage("`-o -` writes a single PNG; select one page with --pages"));
    }
    if pages.len() > 1 && !a.output.contains("{page}") {
        return Err(Fail::usage("several pages need `{page}` in --output"));
    }
    let region = a.region.as_deref().map(parse_region).transpose()?;
    let mut outputs = Vec::new();
    for p in pages {
        let size = doc.page_size(p)?;
        let scale = match (a.scale, a.dpi, a.width) {
            (Some(s), _, _) => s,
            (_, Some(d), _) => d / 72.0,
            (_, _, Some(w)) => w as f32 / region.map_or(size.w, |r| r[2]),
            _ => 2.0,
        };
        let threads = if a.raster_threads > 0 {
            a.raster_threads
        } else {
            std::thread::available_parallelism().map(|n| n.get().min(8) as u16).unwrap_or(4)
        };
        let mut req = RenderRequest::page(p, scale).threads(threads);
        req.annotations = !a.no_annotations;
        if let Some([x, y, w, h]) = region {
            req = req.region(PixelRect::new((x * scale) as u32, (y * scale) as u32, (w * scale).ceil() as u32, (h * scale).ceil() as u32));
        }
        let t0 = std::time::Instant::now();
        let bm = doc.render(&req, &CancelToken::new())?;
        let ms = t0.elapsed().as_secs_f32() * 1000.0;
        let path = a.output.replace("{page}", &(p + 1).to_string());
        if path == "-" {
            encode_png(bm.width, bm.height, &bm.data, std::io::stdout().lock())?;
        } else {
            let f = std::fs::File::create(&path).map_err(|e| Fail::io(format!("{path}: {e}")))?;
            encode_png(bm.width, bm.height, &bm.data, std::io::BufWriter::new(f))?;
        }
        outputs.push(Output { page: p + 1, path, width: bm.width, height: bm.height, scale: r2(scale), ms: r2(ms), truncated: bm.truncated });
    }
    if a.common.json && a.output != "-" {
        return print_json(&Rendered { schema: schema("render"), outputs });
    }
    if a.output != "-" {
        for o in &outputs {
            println!("{} ({}x{}, page {})", o.path, o.width, o.height, o.page);
        }
    }
    Ok(())
}
