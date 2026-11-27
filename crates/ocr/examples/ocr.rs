//! Run OCR on an image and print the text layer as JSON.
//!
//! cargo run --release -p reader-ocr --example ocr -- page.png [options]
//!
//! Options:
//!   --engine ID        vision | paddle (default: platform default)
//!   --lang en,de       languages (default: auto)
//!   --fast             fast quality
//!   --region x,y,w,h   only this pixel rectangle
//!   --page W,H         map to a top-left page space of W x H points
//!   --pdf-box x0,y0,x1,y1  map to PDF user space for this page box
//!   --min-conf F       confidence threshold (default 0.5)
//!   --no-refine        keep engine boxes as they are
//!   --models DIR       PP-OCR models directory
//!   --text             print copy text instead of JSON
//!   --pretty           pretty-print JSON

use std::path::PathBuf;
use std::time::Instant;

use reader_ocr::{Affine, ImageRef, Ocr, OcrOptions, OcrRequest, Quality, Rect};

fn nums(s: &str) -> Vec<f32> {
    s.split(',').map(|v| v.trim().parse().expect("number")).collect()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut path = None;
    let mut opts = OcrOptions::default();
    let mut page: Option<Vec<f32>> = None;
    let mut pdf_box: Option<Vec<f32>> = None;
    let mut models: Option<PathBuf> = None;
    let (mut text, mut pretty) = (false, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--engine" => opts.engine = args.next(),
            "--lang" => opts.languages = args.next().unwrap().split(',').map(String::from).collect(),
            "--fast" => opts.quality = Quality::Fast,
            "--region" => {
                let v = nums(&args.next().unwrap());
                opts.region = Some(Rect::new(v[0], v[1], v[2], v[3]));
            }
            "--page" => page = Some(nums(&args.next().unwrap())),
            "--pdf-box" => pdf_box = Some(nums(&args.next().unwrap())),
            "--min-conf" => opts.min_confidence = args.next().unwrap().parse()?,
            "--no-refine" => opts.refine_boxes = false,
            "--no-orientation" => opts.detect_orientation = false,
            "--models" => models = args.next().map(PathBuf::from),
            "--text" => text = true,
            "--pretty" => pretty = true,
            _ => path = Some(a),
        }
    }
    let path = path.ok_or("usage: ocr <image> [options]")?;
    let img = image::open(&path)?.to_rgba8();
    let (w, h) = img.dimensions();
    let ocr = Ocr::platform_default(models.as_deref())?;
    let image = ImageRef::new(img.as_raw(), w, h, w as usize * 4)?;
    let mut req = OcrRequest::new(image).with_options(opts);
    if let Some(p) = page {
        req = req.with_transform(Affine::image_to_page_top_left(w, h, p[0], p[1]));
    }
    if let Some(b) = pdf_box {
        req = req.with_transform(Affine::image_to_pdf(w, h, [b[0], b[1], b[2], b[3]]));
    }
    let t = Instant::now();
    let layer = ocr.recognize(&req)?;
    eprintln!("{}: {} blocks, {} words in {:?}", layer.engine, layer.blocks.len(), layer.words().count(), t.elapsed());
    if text {
        println!("{}", layer.text());
    } else if pretty {
        println!("{}", layer.to_json_pretty());
    } else {
        println!("{}", layer.to_json());
    }
    Ok(())
}
