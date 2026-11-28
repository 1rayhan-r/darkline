//! Each page of a scanned PDF through the processing, as if a scanner had sent its images:
//! the class, blank, skew, crop, turn, encoding, size and time per page, and the totals.
//!
//! `cargo run --release -p reader-scan --features pdf --example measure -- FILE.pdf [FIRST-LAST] [--pdf OUT.pdf]`

use reader_ops::inspect::{ExtractMode, Inspector, PixelData};
use reader_scan::process::{Options, process};
use reader_scan::{Format, Image, Page, Pixels, Side};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let out_pdf = args.iter().position(|a| a == "--pdf").map(|i| {
        args.remove(i);
        args.remove(i)
    });
    let mut scans = Vec::new();
    let path = args.first().expect("a PDF");
    let bytes = std::fs::read(path).unwrap();
    let insp = Inspector::open(Arc::new(reader_ops::Bytes::Owned(bytes)), None).unwrap();
    let n = insp.page_count();
    let (a, b) = args.get(1).and_then(|r| r.split_once('-')).map_or((1, n), |(a, b)| (a.parse().unwrap(), b.parse().unwrap()));
    let (mut total_in, mut total_out, mut total_ms) = (0usize, 0usize, 0f64);
    println!("page  class          blank  skew  crop  turn  encoding  in KB  out KB  ms");
    for p in a - 1..b.min(n) {
        let already = Mutex::new(HashSet::new());
        let r = insp.page_images(p, Some(ExtractMode::Original), &already).unwrap();
        // The largest image on the page, as the scanner would have sent it.
        let Some((id, px)) = r.pixels.into_iter().max_by_key(|(_, px)| match px {
            PixelData::Encoded { bytes, .. } => bytes.len(),
            PixelData::Raw { data, .. } => data.len(),
        }) else {
            continue;
        };
        let dpi = r.placements.iter().find(|pl| pl.image == id).map_or(300.0, |pl| pl.dpi[0].round());
        let image = match px {
            PixelData::Encoded { bytes, ext: "jpg" } => Image::jpeg(bytes).unwrap(),
            PixelData::Raw { width, height, channels: 3, data } => Image { format: Format::Raw(Pixels::Rgb8), width, height, data },
            PixelData::Raw { width, height, channels: 1, data } => Image { format: Format::Raw(Pixels::Grey8), width, height, data },
            _ => continue,
        };
        let size_in = image.data.len();
        let page = Page { page: p as u32, side: Side::Front, image, dpi: [dpi; 2], blank: None };
        let t = std::time::Instant::now();
        let out = process(&page, &Options::default()).unwrap();
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        scans.push(out.scan_page());
        total_in += size_in;
        total_out += out.image.data.len();
        total_ms += ms;
        println!(
            "{:>4}  {:<13}  {:<5}  {:>4.2}  {:<4}  {:>4}  {:<8}  {:>5}  {:>6}  {:>3.0}",
            p + 1,
            format!("{:?}", out.class),
            out.blank,
            out.skew,
            out.cropped,
            out.rotate,
            format!("{:?}", out.image.encoding),
            size_in / 1024,
            out.image.data.len() / 1024,
            ms
        );
    }
    if let Some(path) = out_pdf {
        let doc = reader_ops::edit::scans_to_pdf(&scans).unwrap();
        std::fs::write(&path, doc.to_bytes(&reader_ops::edit::SaveOptions { new_file: true, ..Default::default() }).unwrap()).unwrap();
    }
    println!("total {} KB in, {} KB out, {:.0} ms ({:.0} ms a page)", total_in / 1024, total_out / 1024, total_ms, total_ms / (b.min(n) + 1 - a) as f64);
}
