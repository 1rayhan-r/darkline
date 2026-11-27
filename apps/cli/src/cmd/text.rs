use crate::Common;
use crate::out::{Fail, par_map, print_json, r2, rect, schema};
use clap::{Args, ValueEnum};
use reader_core::{TextPage, TextSource};
use serde::Serialize;
use std::io::Write;

#[derive(Clone, Copy, ValueEnum, PartialEq)]
pub enum Detail {
    /// Just the text.
    Plain,
    /// Lines with bounding boxes.
    Lines,
    /// Lines and words with bounding boxes and quads.
    Words,
}

#[derive(Args)]
pub struct TextArgs {
    #[command(flatten)]
    pub common: Common,
    /// How much layout to include (JSON only adds boxes).
    #[arg(long, value_enum, default_value_t = Detail::Plain)]
    pub detail: Detail,
    /// Recognise text in scanned pages and images: `off`, `auto` (pages and images without
    /// text) or `force` (every page).
    #[arg(long, value_enum, default_value_t = crate::cmd::ocr::OcrMode::Off)]
    pub ocr: crate::cmd::ocr::OcrMode,
    #[command(flatten)]
    pub ocr_opts: crate::cmd::ocr::OcrOpts,
}

#[derive(Serialize)]
struct Word {
    text: String,
    bbox: [f32; 4],
    quad: [[f32; 2]; 4],
}

#[derive(Serialize)]
struct Line {
    text: String,
    bbox: [f32; 4],
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    rtl: bool,
    /// Recognised by OCR rather than drawn as text.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    ocr: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    words: Option<Vec<Word>>,
}

#[derive(Serialize)]
struct PageText {
    schema: String,
    page: usize,
    width: f32,
    height: f32,
    source: TextSource,
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    lines: Option<Vec<Line>>,
}

fn page_json(tp: &TextPage, detail: Detail) -> PageText {
    let lines = (detail != Detail::Plain).then(|| {
        tp.lines
            .iter()
            .map(|l| Line {
                text: tp.text_range(l.chars.clone()),
                bbox: rect(&l.bbox),
                rtl: l.rtl,
                ocr: l.ocr,
                words: (detail == Detail::Words).then(|| {
                    tp.words[l.words.clone()]
                        .iter()
                        .map(|w| {
                            let first = tp.chars[w.chars.start].quad.points;
                            let last = tp.chars[w.chars.end - 1].quad.points;
                            let q = if l.rtl { [last[0], first[1], first[2], last[3]] } else { [first[0], last[1], last[2], first[3]] };
                            Word { text: tp.text_range(w.chars.clone()), bbox: rect(&w.bbox), quad: q.map(|p| [r2(p.x), r2(p.y)]) }
                        })
                        .collect()
                }),
            })
            .collect()
    });
    PageText { schema: schema("text"), page: tp.page + 1, width: r2(tp.size.w), height: r2(tp.size.h), source: tp.source, text: tp.text(), lines }
}

pub fn run(a: &TextArgs) -> Result<(), Fail> {
    let doc = a.common.open()?;
    let pages = a.common.pages(&doc)?;
    crate::cmd::ocr::prepare(&doc, &pages, a.ocr, &a.ocr_opts)?;
    let texts = par_map(&pages, a.common.threads, |&p| doc.text_page(p));
    let mut out = std::io::stdout().lock();
    for (i, tp) in texts.into_iter().enumerate() {
        let tp = tp?;
        if a.common.json {
            // JSON Lines: one page per line.
            print_json(&page_json(&tp, a.detail))?;
        } else {
            if i > 0 {
                out.write_all(b"\x0c").map_err(Fail::write)?;
            }
            writeln!(out, "{}", tp.text()).map_err(Fail::write)?;
        }
    }
    Ok(())
}
