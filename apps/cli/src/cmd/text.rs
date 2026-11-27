//! Text: plain, layout-preserving, Markdown (headings, lists, paragraphs, tables as best effort),
//! JSON and hOCR; words and characters with boxes.

use crate::Global;
use crate::input::{Common, Input};
use crate::out::{Fail, emit, line, par_stream, print_json, quad, r2, rect, schema};
use clap::{Args, ValueEnum};
use reader_core::{Rect, TextPage, TextSource};
use schemars::JsonSchema;
use serde::Serialize;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, ValueEnum, PartialEq)]
pub enum Format {
    /// Text in reading order; pages separated by a form feed.
    Plain,
    /// Markdown: headings from font size, paragraphs, lists, tables (best effort); `<!-- page N -->` between pages.
    Markdown,
    /// JSON Lines, one `reader.text/1` record per page (same as --json).
    Json,
    /// hOCR (HTML with line and word boxes, in points).
    Hocr,
}

#[derive(Clone, Copy, ValueEnum, PartialEq, Debug)]
pub enum Detail {
    /// Just the text.
    Plain,
    /// Lines with bounding boxes.
    Lines,
    /// Lines and words with bounding boxes and quads.
    Words,
}

#[derive(Args, Debug)]
pub struct TextArgs {
    #[command(flatten)]
    pub common: Common,
    /// Output format (`--json` is the same as `--format json`).
    #[arg(long, short = 'f', value_enum, default_value_t = Format::Plain)]
    pub format: Format,
    /// Keep the page's layout: columns and indentation by spaces, vertical gaps by blank lines.
    #[arg(long)]
    pub layout: bool,
    /// How much geometry JSON includes.
    #[arg(long, value_enum, default_value_t = Detail::Plain)]
    pub detail: Detail,
    /// Recognise text in scanned pages and images: `off`, `auto` (pages and images without
    /// text) or `force` (every page).
    #[arg(long, value_enum, default_value_t = crate::cmd::ocr::OcrMode::Off)]
    pub ocr: crate::cmd::ocr::OcrMode,
    #[command(flatten)]
    pub ocr_opts: crate::cmd::ocr::OcrOpts,
}

#[derive(Serialize, JsonSchema)]
struct Word {
    text: String,
    bbox: [f32; 4],
    quad: [[f32; 2]; 4],
}

#[derive(Serialize, JsonSchema)]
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

#[derive(Serialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Source {
    /// The PDF's own text.
    Pdf,
    /// Recognised from the page image.
    Ocr,
    /// PDF text plus OCR words for image regions without text.
    Mixed,
}

impl From<TextSource> for Source {
    fn from(s: TextSource) -> Self {
        match s {
            TextSource::Pdf => Source::Pdf,
            TextSource::Ocr => Source::Ocr,
            TextSource::Mixed => Source::Mixed,
        }
    }
}

/// `reader.text/1`, one per page.
#[derive(Serialize, JsonSchema)]
pub struct PageText {
    schema: String,
    file: String,
    page: usize,
    width: f32,
    height: f32,
    source: Source,
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    lines: Option<Vec<Line>>,
}

pub fn word_quad(tp: &TextPage, w: &reader_core::TextWord, rtl: bool) -> reader_core::Quad {
    let first = tp.chars[w.chars.start].quad.points;
    let last = tp.chars[w.chars.end - 1].quad.points;
    reader_core::Quad { points: if rtl { [last[0], first[1], first[2], last[3]] } else { [first[0], last[1], last[2], first[3]] } }
}

fn page_json(file: &str, tp: &TextPage, detail: Detail, text: String) -> PageText {
    let lines = (detail != Detail::Plain).then(|| {
        tp.lines
            .iter()
            .map(|l| Line {
                text: tp.text_range(l.chars.clone()),
                bbox: rect(&l.bbox),
                rtl: l.rtl,
                ocr: l.ocr,
                words: (detail == Detail::Words).then(|| tp.words[l.words.clone()].iter().map(|w| Word { text: tp.text_range(w.chars.clone()), bbox: rect(&w.bbox), quad: quad(&word_quad(tp, w, l.rtl)) }).collect()),
            })
            .collect()
    });
    PageText { schema: schema("text"), file: file.to_string(), page: tp.page + 1, width: r2(tp.size.w), height: r2(tp.size.h), source: tp.source.into(), text, lines }
}

// ---- Geometry helpers shared by layout and Markdown ----

fn median(mut v: Vec<f32>) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    Some(v[v.len() / 2])
}

/// Lines grouped into visual rows (lines whose vertical extents overlap), top to bottom; each
/// row's lines sorted left to right.
fn rows(tp: &TextPage) -> Vec<Vec<usize>> {
    let vertical = vertical_lines(tp);
    let mut order: Vec<usize> = (0..tp.lines.len()).filter(|&i| !tp.lines[i].chars.is_empty() && !vertical.contains(&i)).collect();
    order.sort_by(|&a, &b| {
        let (ra, rb) = (&tp.lines[a].bbox, &tp.lines[b].bbox);
        ((ra.y0 + ra.y1) * 0.5).total_cmp(&((rb.y0 + rb.y1) * 0.5))
    });
    let mut out: Vec<(Rect, Vec<usize>)> = Vec::new();
    for i in order {
        let b = tp.lines[i].bbox;
        if let Some((rb, members)) = out.last_mut() {
            let overlap = b.y1.min(rb.y1) - b.y0.max(rb.y0);
            if overlap > 0.5 * b.height().min(rb.height()) {
                *rb = rb.union(&b);
                members.push(i);
                continue;
            }
        }
        out.push((b, vec![i]));
    }
    for (_, m) in &mut out {
        m.sort_by(|&a, &b| tp.lines[a].bbox.x0.total_cmp(&tp.lines[b].bbox.x0));
    }
    out.into_iter().map(|(_, m)| m).collect()
}

/// Lines set vertically (rotated margin notes, spine text): their boxes span many rows, so
/// layout leaves them out of the grid and prints them after it.
fn vertical_lines(tp: &TextPage) -> Vec<usize> {
    let lh = median(tp.lines.iter().map(|l| l.bbox.height()).collect()).unwrap_or(12.0);
    (0..tp.lines.len())
        .filter(|&i| {
            let l = &tp.lines[i];
            let b = l.bbox;
            let dir = tp.chars.get(l.chars.start).map(|c| c.quad.direction()).unwrap_or(reader_core::Point::new(1.0, 0.0));
            dir.y.abs() > 0.7 || (b.height() > 3.0 * lh && b.height() > 2.0 * b.width())
        })
        .collect()
}

fn char_width(tp: &TextPage) -> f32 {
    median(tp.chars.iter().filter(|c| !c.synthetic && !c.c.is_whitespace()).map(|c| c.quad.bbox().width()).filter(|w| *w > 0.1).collect()).unwrap_or(5.0).max(1.0)
}

/// The page as a character grid: words at columns from their x position, blank lines for gaps.
pub fn layout(tp: &TextPage) -> String {
    let cw = char_width(tp);
    let lh = median(tp.lines.iter().map(|l| l.bbox.height()).collect()).unwrap_or(12.0).max(1.0);
    let left = tp.lines.iter().map(|l| l.bbox.x0).fold(f32::INFINITY, f32::min);
    let mut out = String::new();
    let mut prev_bottom: Option<f32> = None;
    for row in rows(tp) {
        let top = row.iter().map(|&i| tp.lines[i].bbox.y0).fold(f32::INFINITY, f32::min);
        let bottom = row.iter().map(|&i| tp.lines[i].bbox.y1).fold(f32::NEG_INFINITY, f32::max);
        if let Some(pb) = prev_bottom {
            let blank = ((top - pb) / lh).floor().clamp(0.0, 2.0) as usize;
            for _ in 0..blank {
                out.push('\n');
            }
        }
        prev_bottom = Some(bottom);
        // Each line at the column of its left edge; within a line its own spacing stays.
        let mut words: Vec<(f32, String)> = row.iter().map(|&i| (tp.lines[i].bbox.x0, tp.text_range(tp.lines[i].chars.clone()))).collect();
        words.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut cur = 0usize;
        let mut s = String::new();
        for (x, w) in words {
            let mut col = ((x - left) / cw).round().max(0.0) as usize;
            if cur > 0 && col <= cur {
                col = cur + 1;
            }
            while cur < col {
                s.push(' ');
                cur += 1;
            }
            s.push_str(&w);
            cur += w.chars().count();
        }
        out.push_str(s.trim_end());
        out.push('\n');
    }
    for i in vertical_lines(tp) {
        out.push('\n');
        out.push_str(&tp.text_range(tp.lines[i].chars.clone()));
    }
    while out.ends_with('\n') {
        out.pop();
    }
    out
}

// ---- Markdown ----

fn line_size(tp: &TextPage, l: usize) -> f32 {
    median(tp.chars[tp.lines[l].chars.clone()].iter().filter(|c| !c.synthetic && !c.c.is_whitespace()).map(|c| c.size).collect()).unwrap_or(0.0)
}

fn body_size(tp: &TextPage) -> f32 {
    let mut counts: std::collections::HashMap<i32, usize> = Default::default();
    for c in tp.chars.iter().filter(|c| !c.synthetic && !c.c.is_whitespace()) {
        *counts.entry((c.size * 2.0).round() as i32).or_insert(0) += 1;
    }
    counts.into_iter().max_by_key(|&(s, n)| (n, -s)).map(|(s, _)| s as f32 / 2.0).unwrap_or(10.0)
}

fn bullet(s: &str) -> Option<(bool, &str)> {
    let t = s.trim_start();
    for b in ['•', '◦', '▪', '‣', '●', '○', '■', '–', '-', '*', '·'] {
        if let Some(rest) = t.strip_prefix(b)
            && (rest.starts_with(' ') || rest.is_empty())
        {
            return Some((false, rest.trim_start()));
        }
    }
    let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
    if (1..=3).contains(&digits) {
        let rest = &t[digits..];
        if (rest.starts_with(". ") || rest.starts_with(") ")) && rest.len() > 2 {
            return Some((true, t));
        }
    }
    None
}

fn escape_md(s: &str) -> String {
    s.replace('|', "\\|")
}

/// Tables: runs of three or more visual rows that split into two or more short cells at
/// aligned column positions. Returns the rows (as cell strings) and the lines they use.
fn tables(tp: &TextPage, rows: &[Vec<usize>]) -> Vec<(Vec<Vec<String>>, Vec<usize>)> {
    let body = body_size(tp);
    let gap = body.max(4.0) * 1.2;
    let cells_of = |row: &Vec<usize>| -> Vec<(f32, String)> {
        let mut words: Vec<(f32, f32, String)> = row.iter().flat_map(|&i| tp.words[tp.lines[i].words.clone()].iter().map(|w| (w.bbox.x0, w.bbox.x1, tp.text_range(w.chars.clone())))).collect();
        words.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut cells: Vec<(f32, f32, String)> = Vec::new();
        for (x0, x1, t) in words {
            match cells.last_mut() {
                Some(c) if x0 - c.1 < gap => {
                    c.2.push(' ');
                    c.2.push_str(&t);
                    c.1 = x1;
                }
                _ => cells.push((x0, x1, t)),
            }
        }
        cells.into_iter().map(|(x, _, t)| (x, t)).collect()
    };
    let cells: Vec<Vec<(f32, String)>> = rows.iter().map(cells_of).collect();
    let tabular = |c: &Vec<(f32, String)>| c.len() >= 2 && c.iter().map(|x| x.1.chars().count()).sum::<usize>() / c.len() <= 28;
    let mut out = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        if !tabular(&cells[i]) {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < rows.len() && tabular(&cells[j]) {
            j += 1;
        }
        if j - i >= 3 {
            // Column anchors: cell starts clustered across the run.
            let mut xs: Vec<f32> = cells[i..j].iter().flat_map(|r| r.iter().map(|c| c.0)).collect();
            xs.sort_by(f32::total_cmp);
            let mut anchors: Vec<(f32, usize)> = Vec::new();
            for x in xs {
                match anchors.last_mut() {
                    Some((a, n)) if x - *a < gap * 1.5 => {
                        *a = (*a * *n as f32 + x) / (*n + 1) as f32;
                        *n += 1;
                    }
                    _ => anchors.push((x, 1)),
                }
            }
            // Keep columns most rows use.
            let min_use = ((j - i) as f32 * 0.3).ceil() as usize;
            let anchors: Vec<f32> = anchors.into_iter().filter(|(_, n)| *n >= min_use.max(2)).map(|(a, _)| a).collect();
            if anchors.len() >= 2 {
                let mut table = Vec::new();
                for r in &cells[i..j] {
                    let mut row = vec![String::new(); anchors.len()];
                    for (x, t) in r {
                        let k = anchors.iter().enumerate().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map(|(k, _)| k).unwrap_or(0);
                        if !row[k].is_empty() {
                            row[k].push(' ');
                        }
                        row[k].push_str(t);
                    }
                    table.push(row);
                }
                let lines = rows[i..j].iter().flatten().copied().collect();
                out.push((table, lines));
            }
        }
        i = j;
    }
    out
}

pub fn markdown(tp: &TextPage) -> String {
    let body = body_size(tp);
    let geo = rows(tp);
    let found = tables(tp, &geo);
    let mut in_table = vec![None; tp.lines.len()];
    for (t, (_, lines)) in found.iter().enumerate() {
        for &l in lines {
            in_table[l] = Some(t);
        }
    }
    let mut emitted = vec![false; found.len()];
    let mut blocks: Vec<String> = Vec::new();
    let mut para = String::new();
    let mut para_hyphen = false;
    let mut prev: Option<usize> = None;
    let flush = |para: &mut String, blocks: &mut Vec<String>| {
        if !para.trim().is_empty() {
            blocks.push(para.trim().to_string());
        }
        para.clear();
    };
    for (li, l) in tp.lines.iter().enumerate() {
        if l.chars.is_empty() {
            continue;
        }
        if let Some(t) = in_table[li] {
            if !emitted[t] {
                emitted[t] = true;
                flush(&mut para, &mut blocks);
                let rows = &found[t].0;
                let mut s = String::new();
                for (k, r) in rows.iter().enumerate() {
                    s.push_str("| ");
                    s.push_str(&r.iter().map(|c| escape_md(c)).collect::<Vec<_>>().join(" | "));
                    s.push_str(" |\n");
                    if k == 0 {
                        s.push_str(&format!("|{}\n", " --- |".repeat(r.len())));
                    }
                }
                blocks.push(s.trim_end().to_string());
            }
            prev = None;
            continue;
        }
        let text: String = tp.chars[l.chars.clone()].iter().map(|c| c.c).collect::<String>().trim().to_string();
        if text.is_empty() {
            continue;
        }
        let size = line_size(tp, li);
        let ratio = if body > 0.0 { size / body } else { 1.0 };
        let heading = ratio >= 1.18 && text.chars().count() < 120 && text.chars().any(char::is_alphabetic);
        let gap_break = prev.is_some_and(|p| {
            let pb = &tp.lines[p].bbox;
            let lh = pb.height().max(l.bbox.height()).max(1.0);
            l.bbox.y0 - pb.y1 > lh * 0.9 || l.bbox.y1 < pb.y0 || (l.bbox.x0 - pb.x0) > lh * 1.5
        });
        if heading {
            flush(&mut para, &mut blocks);
            let level = if ratio >= 1.8 { 1 } else if ratio >= 1.4 { 2 } else { 3 };
            // A heading wrapped over two lines continues the previous block.
            let prev_heading = prev.is_some_and(|p| (line_size(tp, p) - size).abs() < 0.5) && blocks.last().is_some_and(|b| b.starts_with('#'));
            let close = prev.is_some_and(|p| {
                let pb = &tp.lines[p].bbox;
                l.bbox.y0 - pb.y1 < pb.height().max(l.bbox.height()) * 0.9 && l.bbox.y0 >= pb.y0
            });
            if prev_heading && close {
                let last = blocks.last_mut().unwrap();
                last.push(' ');
                last.push_str(&text);
            } else {
                blocks.push(format!("{} {text}", "#".repeat(level)));
            }
            prev = Some(li);
            para_hyphen = false;
            continue;
        }
        if let Some((numbered, rest)) = bullet(&text) {
            flush(&mut para, &mut blocks);
            para = if numbered { rest.to_string() } else { format!("- {rest}") };
        } else if gap_break || prev.is_some_and(|p| blocks.last().is_some_and(|b| b.starts_with('#')) && para.is_empty() && tp.lines[p].bbox.y1 > 0.0) && para.is_empty() {
            flush(&mut para, &mut blocks);
            para = text.clone();
        } else if para.is_empty() {
            para = text.clone();
        } else if para_hyphen && para.ends_with('-') {
            para.pop();
            para.push_str(&text);
        } else {
            para.push(' ');
            para.push_str(&text);
        }
        para_hyphen = l.hyphenated;
        prev = Some(li);
    }
    flush(&mut para, &mut blocks);
    blocks.join("\n\n")
}

// ---- hOCR ----

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn bbox(r: &Rect) -> String {
    format!("bbox {} {} {} {}", r.x0.floor().max(0.0) as i64, r.y0.floor().max(0.0) as i64, r.x1.ceil() as i64, r.y1.ceil() as i64)
}

fn hocr_page(file: &str, tp: &TextPage) -> String {
    let p = tp.page + 1;
    let mut s = format!("<div class=\"ocr_page\" id=\"page_{p}\" title=\"image &quot;{}&quot;; bbox 0 0 {} {}; ppageno {}\">\n", esc(file), tp.size.w.round() as i64, tp.size.h.round() as i64, tp.page);
    for (li, l) in tp.lines.iter().enumerate() {
        if l.chars.is_empty() {
            continue;
        }
        let dir = if l.rtl { " dir=\"rtl\"" } else { "" };
        s.push_str(&format!(" <span class=\"ocr_line\" id=\"line_{p}_{}\" title=\"{}\"{dir}>", li + 1, bbox(&l.bbox)));
        for (wi, w) in tp.words[l.words.clone()].iter().enumerate() {
            if wi > 0 {
                s.push(' ');
            }
            s.push_str(&format!("<span class=\"ocrx_word\" id=\"word_{p}_{}_{}\" title=\"{}\">{}</span>", li + 1, wi + 1, bbox(&w.bbox), esc(&tp.text_range(w.chars.clone()))));
        }
        s.push_str("</span>\n");
    }
    s.push_str("</div>\n");
    s
}

const HOCR_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\" \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd\">\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xml:lang=\"en\" lang=\"en\">\n<head>\n<title></title>\n<meta http-equiv=\"Content-Type\" content=\"text/html;charset=utf-8\"/>\n<meta name=\"ocr-system\" content=\"reader\"/>\n<meta name=\"ocr-capabilities\" content=\"ocr_page ocr_line ocrx_word\"/>\n</head>\n<body>\n";

// ---- Commands ----

/// Text pages of `input` in order, handed to `f` as each is ready (built in parallel).
pub fn stream_pages(input: &Input, pages: &[usize], threads: usize, mut f: impl FnMut(usize, Arc<TextPage>) -> Result<(), Fail>) -> Result<(), Fail> {
    let doc = input.doc()?;
    let mut err = None;
    par_stream(pages, threads, |&p| doc.text_page(p).map_err(Fail::from), |i, r| {
        match r.and_then(|tp| f(i, tp)) {
            Ok(()) => true,
            Err(e) => {
                err = Some(e);
                false
            }
        }
    });
    err.map_or(Ok(()), Err)
}

pub fn run(a: &TextArgs, g: &Global) -> Result<(), Fail> {
    let format = if g.json { Format::Json } else { a.format };
    let files = a.common.inputs()?;
    let many = files.len() > 1;
    if format == Format::Hocr {
        emit(HOCR_HEAD.as_bytes())?;
    }
    let mut first_file = true;
    let r = a.common.each(g.json, |input| {
        let pages = a.common.pages(input)?;
        crate::cmd::ocr::prepare(input.doc()?, &pages, a.ocr, &a.ocr_opts)?;
        if many && matches!(format, Format::Plain | Format::Markdown) {
            line(format!("{}==> {} <==", if first_file { "" } else { "\n" }, input.name))?;
        }
        first_file = false;
        stream_pages(input, &pages, g.threads, |i, tp| match format {
            Format::Json => {
                let text = if a.layout { layout(&tp) } else { tp.text() };
                print_json(&page_json(&input.name, &tp, a.detail, text))
            }
            Format::Plain => {
                let mut s = if i > 0 { "\x0c".to_string() } else { String::new() };
                s.push_str(&if a.layout { layout(&tp) } else { tp.text() });
                line(s)
            }
            Format::Markdown => {
                let mut s = if i > 0 { "\n".to_string() } else { String::new() };
                s.push_str(&format!("<!-- page {} -->\n\n", tp.page + 1));
                s.push_str(&markdown(&tp));
                line(s)
            }
            Format::Hocr => emit(hocr_page(&input.name, &tp).as_bytes()),
        })
    });
    if format == Format::Hocr {
        emit(b"</body>\n</html>\n")?;
    }
    r
}

#[derive(Args, Debug)]
pub struct WordsArgs {
    #[command(flatten)]
    pub common: Common,
    /// Recognise text in scanned pages and images first: `off`, `auto` or `force`.
    #[arg(long, value_enum, default_value_t = crate::cmd::ocr::OcrMode::Off)]
    pub ocr: crate::cmd::ocr::OcrMode,
    #[command(flatten)]
    pub ocr_opts: crate::cmd::ocr::OcrOpts,
}

#[derive(Serialize, JsonSchema)]
struct WordBox {
    text: String,
    bbox: [f32; 4],
    quad: [[f32; 2]; 4],
    /// Index of the line (in reading order) on the page, from 0.
    line: usize,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    rtl: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    ocr: bool,
}

/// `reader.words/1`, one per page.
#[derive(Serialize, JsonSchema)]
pub struct PageWords {
    schema: String,
    file: String,
    page: usize,
    width: f32,
    height: f32,
    words: Vec<WordBox>,
}

pub fn words(a: &WordsArgs, g: &Global) -> Result<(), Fail> {
    a.common.each(g.json, |input| {
        let pages = a.common.pages(input)?;
        crate::cmd::ocr::prepare(input.doc()?, &pages, a.ocr, &a.ocr_opts)?;
        if !g.json {
            line("page\tx0\ty0\tx1\ty1\tline\ttext")?;
        }
        stream_pages(input, &pages, g.threads, |_, tp| {
            let mut words = Vec::new();
            for (li, l) in tp.lines.iter().enumerate() {
                for w in &tp.words[l.words.clone()] {
                    words.push(WordBox { text: tp.text_range(w.chars.clone()), bbox: rect(&w.bbox), quad: quad(&word_quad(&tp, w, l.rtl)), line: li, rtl: l.rtl, ocr: l.ocr });
                }
            }
            if g.json {
                return print_json(&PageWords { schema: schema("words"), file: input.name.clone(), page: tp.page + 1, width: r2(tp.size.w), height: r2(tp.size.h), words });
            }
            let mut s = String::new();
            for w in &words {
                s.push_str(&format!("{}\t{}\t{}\t{}\t{}\t{}\t{}\n", tp.page + 1, w.bbox[0], w.bbox[1], w.bbox[2], w.bbox[3], w.line, w.text));
            }
            emit(s.as_bytes())
        })
    })
}

#[derive(Args, Debug)]
pub struct CharsArgs {
    #[command(flatten)]
    pub common: Common,
    /// Include the synthetic spaces inserted between words.
    #[arg(long)]
    pub spaces: bool,
}

#[derive(Serialize, JsonSchema)]
struct CharBox {
    c: String,
    bbox: [f32; 4],
    quad: [[f32; 2]; 4],
    /// Font size in points.
    size: f32,
    /// A space inserted between words (not drawn).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    synthetic: bool,
}

/// `reader.chars/1`, one per page.
#[derive(Serialize, JsonSchema)]
pub struct PageChars {
    schema: String,
    file: String,
    page: usize,
    width: f32,
    height: f32,
    chars: Vec<CharBox>,
}

pub fn chars(a: &CharsArgs, g: &Global) -> Result<(), Fail> {
    a.common.each(g.json, |input| {
        let pages = a.common.pages(input)?;
        if !g.json {
            line("page\tx0\ty0\tx1\ty1\tsize\tchar")?;
        }
        stream_pages(input, &pages, g.threads, |_, tp| {
            let chars: Vec<CharBox> = tp
                .chars
                .iter()
                .filter(|c| a.spaces || !c.synthetic)
                .map(|c| CharBox { c: c.c.to_string(), bbox: rect(&c.quad.bbox()), quad: quad(&c.quad), size: r2(c.size), synthetic: c.synthetic })
                .collect();
            if g.json {
                return print_json(&PageChars { schema: schema("chars"), file: input.name.clone(), page: tp.page + 1, width: r2(tp.size.w), height: r2(tp.size.h), chars });
            }
            let mut s = String::new();
            for c in &chars {
                s.push_str(&format!("{}\t{}\t{}\t{}\t{}\t{}\t{}\n", tp.page + 1, c.bbox[0], c.bbox[1], c.bbox[2], c.bbox[3], c.size, c.c));
            }
            emit(s.as_bytes())
        })
    })
}
