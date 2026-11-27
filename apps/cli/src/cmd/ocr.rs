use crate::Common;
use crate::out::{Fail, par_map, print_json, r2, rect, schema};
use clap::{Args, ValueEnum};
use reader_core::{CancelToken, Document, OcrEngine, OcrPage, OcrParams};
use serde::Serialize;
use std::io::Write;

/// When `text` and `search` recognise text in images.
#[derive(Clone, Copy, Debug, ValueEnum, PartialEq, Eq)]
pub enum OcrMode {
    /// Only the PDF's own text.
    Off,
    /// Also recognise scanned pages and large images that have no text.
    Auto,
    /// Recognise every selected page as an image (drops nothing the PDF already has).
    Force,
}

/// Recognition options shared by `ocr`, `text` and `search`.
#[derive(Args, Clone)]
pub struct OcrOpts {
    /// Language hints, BCP-47 (`en`, `de`, `ja`, `ar`); repeat or comma-separate. Default: automatic.
    #[arg(long, value_delimiter = ',')]
    pub lang: Vec<String>,
    /// Faster, less accurate recognition.
    #[arg(long)]
    pub fast: bool,
    /// Render resolution for recognition.
    #[arg(long, default_value_t = 300.0)]
    pub dpi: f32,
    /// PP-OCR model directory (default: $READER_OCR_MODELS or ~/.cache/reader-ocr/models).
    #[arg(long)]
    pub models: Option<std::path::PathBuf>,
    /// Force an engine: `vision` (Apple platforms) or `paddle` (PP-OCR, needs models).
    #[arg(long)]
    pub engine: Option<String>,
}

impl OcrOpts {
    pub fn engine(&self) -> Result<OcrEngine, Fail> {
        Ok(OcrEngine::platform_default(self.models.as_deref(), self.lang.clone(), self.fast).map_err(Fail::from)?.with_engine(self.engine.clone()))
    }
}

/// Recognise `pages` of `doc` (in parallel, up to four at a time) so its text includes OCR words.
pub fn prepare(doc: &Document, pages: &[usize], mode: OcrMode, opts: &OcrOpts) -> Result<Vec<Option<std::sync::Arc<OcrPage>>>, Fail> {
    if mode == OcrMode::Off {
        return Ok(vec![None; pages.len()]);
    }
    let engine = opts.engine()?;
    let params = OcrParams { force: mode == OcrMode::Force, dpi: opts.dpi };
    par_map(pages, 4, |&p| doc.recognize(p, &engine, params, &CancelToken::new()).map(Some).map_err(Fail::from))
        .into_iter()
        .collect()
}

#[derive(Args)]
pub struct OcrArgs {
    #[command(flatten)]
    pub common: Common,
    #[command(flatten)]
    pub opts: OcrOpts,
    /// Recognise every selected page, even pages with their own text and no large images.
    #[arg(long)]
    pub force: bool,
}

#[derive(Serialize)]
struct Word {
    text: String,
    quad: [[f32; 2]; 4],
    confidence: f32,
}

#[derive(Serialize)]
struct Line {
    text: String,
    bbox: [f32; 4],
    block: u32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    rtl: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    hyphenated: bool,
    words: Vec<Word>,
}

#[derive(Serialize)]
struct Region {
    rect: [f32; 4],
    whole_page: bool,
}

#[derive(Serialize)]
struct PageOcr {
    schema: String,
    page: usize,
    width: f32,
    height: f32,
    engine: String,
    ms: f32,
    regions: Vec<Region>,
    word_count: usize,
    text: String,
    lines: Vec<Line>,
}

fn plain(o: &OcrPage) -> String {
    let mut s = String::new();
    let mut prev: Option<(u32, bool)> = None;
    for l in &o.lines {
        match prev {
            Some((_, true)) => {
                if s.ends_with('-') {
                    s.pop();
                }
            }
            Some(_) => s.push('\n'),
            None => {}
        }
        s.push_str(&l.text());
        prev = Some((l.block, l.hyphenated));
    }
    s
}

pub fn run(a: &OcrArgs) -> Result<(), Fail> {
    let doc = a.common.open()?;
    let pages = a.common.pages(&doc)?;
    let results = prepare(&doc, &pages, if a.force { OcrMode::Force } else { OcrMode::Auto }, &a.opts)?;
    let mut out = std::io::stdout().lock();
    for (i, (&p, o)) in pages.iter().zip(results).enumerate() {
        let o = o.expect("auto or force");
        let size = doc.page_size(p)?;
        if a.common.json {
            let q = |q: &reader_core::Quad| q.points.map(|p| [r2(p.x), r2(p.y)]);
            print_json(&PageOcr {
                schema: schema("ocr"),
                page: p + 1,
                width: r2(size.w),
                height: r2(size.h),
                engine: o.engine.clone(),
                ms: r2(o.ms),
                regions: o.regions.iter().map(|g| Region { rect: rect(&g.rect), whole_page: g.whole_page }).collect(),
                word_count: o.word_count(),
                text: plain(&o),
                lines: o
                    .lines
                    .iter()
                    .map(|l| Line {
                        text: l.text(),
                        bbox: rect(&l.bbox()),
                        block: l.block,
                        rtl: l.rtl,
                        hyphenated: l.hyphenated,
                        words: l.words.iter().map(|w| Word { text: w.text.clone(), quad: q(&w.quad), confidence: (w.confidence * 1000.0).round() / 1000.0 }).collect(),
                    })
                    .collect(),
            })?;
        } else {
            if i > 0 {
                out.write_all(b"\x0c").map_err(Fail::write)?;
            }
            writeln!(out, "{}", plain(&o)).map_err(Fail::write)?;
        }
    }
    Ok(())
}
