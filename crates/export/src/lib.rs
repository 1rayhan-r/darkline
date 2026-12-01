//! `reader-export`: PDF to Markdown and plain text, deterministically and fast.
//!
//! One pipeline, then thin writers:
//!
//! 1. **Pages** (in parallel, `page.rs`): each page read with styles (`Document::styled_page`):
//!    lines as styled spans (bold, italic, code, links, raised marks), CJK justification spaces
//!    dropped; tables from ruling lines (lattice), horizontal rules (hybrid) or alignment
//!    (stream, `tables.rs`); figures; lines into blocks; reading order (the page's own when it
//!    reads top to bottom within columns, else a recursive XY-cut).
//! 2. **Document** (in order, `doc.rs`): body size, vocabulary, running heads and feet,
//!    headings (the tags, or the outline generator's heuristic), footnotes, then each block as
//!    headings, paragraphs, lists, code, captions; paragraphs joined across blocks and pages;
//!    a word broken at a line's end joined, keeping its hyphen when the document spells it so.
//! 3. **Writers**: Markdown (CommonMark plus GFM tables and footnotes, `markdown.rs`), plain
//!    text (`text.rs`; paragraphs, lines as on the page, or the page's layout), Word (`docx.rs`,
//!    flowing text with Word's own styles) and Excel (`xlsx.rs`, the tables as worksheets).
//!
//! No models: everything is geometry and the fonts' own information.

mod copy;
mod doc;
#[cfg(feature = "docx")]
mod docx;
#[cfg(feature = "files")]
pub mod files;
mod layout;
mod markdown;
mod model;
mod page;
mod tables;
mod text;
mod tiles;
#[cfg(feature = "xlsx")]
mod xlsx;

pub use copy::{Copy, Piece, PieceKind, TableCell, TableCells, contents_entry, copy_pages, item_marker, pieces, table_cells};
pub use tiles::{FigureRun, figure_runs, justify};
pub use doc::HeadingSource;
pub use layout::layout;
pub use model::{Block, CellSpan, Inline, Link, Source, Span, TableMethod, plain};
pub use text::{Vocabulary, lines_text};

use reader_core::{CancelToken, Document, Error, Rect, Result, Selection};
use std::collections::HashMap;
use std::time::Instant;

/// What to write.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    Markdown,
    Text,
    /// Word (.docx): binary, figures drawn from their page regions.
    #[cfg(feature = "docx")]
    Docx,
    /// Excel (.xlsx): binary, the tables as worksheets.
    #[cfg(feature = "xlsx")]
    Xlsx,
}

/// Which tables an Excel export puts on a sheet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sheets {
    /// A sheet per table (a table running on over the next page is one).
    #[default]
    Table,
    /// A sheet per page, its tables one under another.
    Page,
    /// One sheet, every table one under another.
    Document,
}

/// How plain text is laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextMode {
    /// Reading order, one line per paragraph, a blank line between blocks; words broken at
    /// line ends joined; running heads and feet left out.
    #[default]
    Paragraphs,
    /// As on the page: its lines, in order, with broken words joined.
    Lines,
    /// The page's layout kept with spaces (columns, indentation).
    Layout,
}

/// Which tables to look for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tables {
    #[default]
    Auto,
    /// Ruled tables and tables between horizontal rules only.
    Lattice,
    /// Tables from text alignment only.
    Stream,
    None,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub format: Format,
    pub text_mode: TextMode,
    /// A form feed between pages (plain text).
    pub page_breaks: bool,
    /// `<!-- page N -->` before each page (Markdown).
    pub page_markers: bool,
    /// YAML front matter from the document's metadata (Markdown).
    pub front_matter: bool,
    /// Keep running heads, feet and page numbers.
    pub keep_furniture: bool,
    pub tables: Tables,
    /// Which tables an Excel sheet holds.
    pub sheets: Sheets,
    /// Pages read at once (0: one per core, up to 16).
    pub threads: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self { format: Format::Markdown, text_mode: TextMode::Paragraphs, page_breaks: false, page_markers: false, front_matter: false, keep_furniture: false, tables: Tables::Auto, sheets: Sheets::Table, threads: 0 }
    }
}

/// Saves figures' images (`files::ImageFiles` writes them beside the output).
pub trait ImageWriter: Sync {
    /// Save the images page `page` (0-based) draws; each one's box in page space and its path
    /// as the output should refer to it.
    fn page_images(&self, page: usize) -> Vec<(Rect, String)>;
}

/// One table found.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, schemars::JsonSchema))]
pub struct TableInfo {
    /// 1-based.
    pub page: usize,
    pub rows: usize,
    pub columns: usize,
    pub method: TableMethod,
}

/// Blocks written, by kind.
#[derive(Clone, Debug, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, schemars::JsonSchema))]
pub struct BlockCounts {
    pub headings: usize,
    pub paragraphs: usize,
    pub lists: usize,
    pub list_items: usize,
    pub code: usize,
    pub tables: usize,
    pub figures: usize,
    pub captions: usize,
    pub footnotes: usize,
}

/// What an export did.
#[derive(Clone, Debug, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, schemars::JsonSchema))]
pub struct Report {
    /// Pages exported (1-based).
    pub pages: Vec<usize>,
    pub blocks: BlockCounts,
    pub tables: Vec<TableInfo>,
    /// Images saved (as the output refers to them).
    pub images: Vec<String>,
    /// `tagged` (the structure tree's headings), `text` (the heuristic), `none`; absent for
    /// plain text by lines or layout.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub heading_source: Option<String>,
    /// Pages whose text came (in part) from OCR.
    pub ocr_pages: Vec<usize>,
    /// Pages with no text (scans without OCR, drawings).
    pub pages_without_text: Vec<usize>,
    /// Pages with glyphs that map to no characters (their text is missing; try OCR).
    pub unmapped_pages: Vec<usize>,
    /// Running heads, feet and page numbers left out.
    pub furniture_lines: usize,
    /// Pages that couldn't be converted (left out); none, unless something is wrong.
    pub failed_pages: Vec<usize>,
    /// Characters written.
    pub chars: usize,
    pub ms: f64,
}

/// Every page of `pages` read with styles, in parallel, in order.
fn read_pages(doc: &Document, pages: &[usize], ranges: Option<&[Option<std::ops::Range<usize>>]>, how: &page::Read<'_>, threads: usize, cancel: &CancelToken) -> Result<(Vec<page::PageDraft>, Vec<usize>)> {
    let threads = if threads == 0 { std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 16) } else { threads }.min(pages.len().max(1));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results: Vec<(usize, Result<page::PageDraft>)> = std::thread::scope(|sc| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                sc.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= pages.len() || cancel.is_cancelled() {
                            break;
                        }
                        let range = ranges.and_then(|r| r[i].clone());
                        // A page that breaks the pipeline is reported, not lost with the others
                        // this thread read.
                        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| page::read(doc, pages[i], range, how)))
                            .unwrap_or_else(|_| Err(Error::new(reader_core::ErrorKind::Unsupported, format!("page {} couldn't be converted", pages[i] + 1))));
                        mine.push((i, r));
                    }
                    mine
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().unwrap_or_default()).collect()
    });
    if cancel.is_cancelled() {
        return Err(Error::cancelled());
    }
    let mut results = results;
    results.sort_by_key(|(i, _)| *i);
    // The pages that couldn't be read (1-based) beside the others.
    let (mut drafts, mut failed) = (Vec::with_capacity(results.len()), Vec::new());
    for (i, r) in results {
        match r {
            Ok(d) => drafts.push(d),
            Err(e) if e.kind == reader_core::ErrorKind::Cancelled => return Err(e),
            Err(_) => failed.push(pages[i] + 1),
        }
    }
    Ok((drafts, failed))
}

/// The document model of `pages` (0-based, in order) and its report (images saved through
/// `images` when given).
pub fn convert(doc: &Document, pages: &[usize], opts: &Options, images: Option<&dyn ImageWriter>, cancel: &CancelToken) -> Result<(Vec<Block>, Report)> {
    let t0 = Instant::now();
    // The flow's blocks, as reading mode, Word and Excel have them: one reading of a document's
    // headings, lists and tables for every format.
    let pass = Pass::sample(doc, cancel)?;
    let (drafts, failed) = flow_drafts(doc, pages, &pass, opts.tables, images, opts.threads, cancel)?;
    let mut report = Report { pages: pages.iter().map(|p| p + 1).collect(), failed_pages: failed, ..Default::default() };
    for d in &drafts {
        if d.source != reader_core::TextSource::Pdf {
            report.ocr_pages.push(d.page + 1);
        }
        if d.chars == 0 {
            report.pages_without_text.push(d.page + 1);
        }
        if d.unmapped > 0 && d.unmapped * 20 > d.chars {
            report.unmapped_pages.push(d.page + 1);
        }
        for it in &d.items {
            if let page::Item::Table { rows, method, .. } = it {
                report.tables.push(TableInfo { page: d.page + 1, rows: rows.len(), columns: rows.first().map_or(0, |r| r.len()), method: *method });
            }
            if let page::Item::Figure { path: Some(p), .. } = it {
                report.images.push(p.clone());
            }
        }
    }
    let built = doc::build(drafts, pass.tagged, opts, &[&pass.measures, &flow_edges(doc, pages)], true);
    report.heading_source = built.heading_source.map(|s| match s {
        HeadingSource::Tagged => "tagged".into(),
        HeadingSource::Text => "text".into(),
        HeadingSource::None => "none".into(),
    });
    report.furniture_lines = built.counts.furniture;
    count(&built.blocks, &mut report.blocks);
    report.ms = t0.elapsed().as_secs_f64() * 1000.0;
    Ok((built.blocks, report))
}

fn count(blocks: &[Block], c: &mut BlockCounts) {
    for b in blocks {
        match b {
            Block::Title(_) | Block::Heading { .. } => c.headings += 1,
            Block::Para(_) => c.paragraphs += 1,
            Block::List { items, .. } => {
                c.lists += 1;
                c.list_items += items.len();
            }
            Block::Code(_) => c.code += 1,
            Block::Table { .. } => c.tables += 1,
            Block::Figure { .. } => c.figures += 1,
            Block::Caption(_) => c.captions += 1,
            Block::Footnote { .. } => c.footnotes += 1,
            Block::Page { .. } => {}
        }
    }
}

/// A flow's report: its pages, blocks and tables (the binary formats write the flow).
#[cfg(any(feature = "docx", feature = "xlsx"))]
fn flow_report(f: &Flow) -> Report {
    let mut report = Report { pages: f.pages.iter().map(|p| p + 1).collect(), ..Default::default() };
    for b in &f.blocks {
        if let (Block::Table { rows, method, .. }, Some((page, _))) = (&b.block, b.region) {
            report.tables.push(TableInfo { page: page + 1, rows: rows.len(), columns: rows.first().map_or(0, |r| r.len()), method: *method });
        }
    }
    count(&f.blocks.iter().map(|b| b.block.clone()).collect::<Vec<_>>(), &mut report.blocks);
    report
}

/// Export `pages` (0-based, in order) of `doc` as `opts` says, into `out`.
pub fn export(doc: &Document, pages: &[usize], opts: &Options, images: Option<&dyn ImageWriter>, cancel: &CancelToken, out: &mut dyn std::io::Write) -> Result<Report> {
    let t0 = Instant::now();
    // Nothing written once cancelled, however far the work got.
    let go = || if cancel.is_cancelled() { Err(Error::cancelled()) } else { Ok(()) };
    let (s, mut report) = match (opts.format, opts.text_mode) {
        (Format::Text, TextMode::Lines | TextMode::Layout) => {
            let mut s = String::new();
            let vocab = if opts.text_mode == TextMode::Lines { Vocabulary::sample(doc) } else { Vocabulary::default() };
            for (k, &p) in pages.iter().enumerate() {
                if cancel.is_cancelled() {
                    return Err(Error::cancelled());
                }
                let tp = doc.text_page(p)?;
                if k > 0 {
                    s.push_str(if opts.page_breaks { "\n\x0c" } else { "\n\n" });
                }
                s.push_str(&if opts.text_mode == TextMode::Layout { layout(&tp) } else { lines_text(&tp, &vocab) });
            }
            s.push('\n');
            (s, Report { pages: pages.iter().map(|p| p + 1).collect(), ..Default::default() })
        }
        #[cfg(feature = "docx")]
        (Format::Docx, _) => {
            // The flow reading mode shows, so both read a document alike; figures are drawn from
            // their regions.
            let f = flow(doc, pages, &Pass::sample(doc, cancel)?, cancel)?;
            let (bytes, media, chars) = docx::write(&f, doc, opts, cancel)?;
            go()?;
            out.write_all(&bytes)?;
            return Ok(Report { images: media, chars, ms: t0.elapsed().as_secs_f64() * 1000.0, ..flow_report(&f) });
        }
        #[cfg(feature = "xlsx")]
        (Format::Xlsx, _) => {
            // The flow reading mode shows, so both read a document alike.
            let f = flow(doc, pages, &Pass::sample(doc, cancel)?, cancel)?;
            let (bytes, _, chars) = xlsx::write(&f, opts, cancel)?;
            go()?;
            out.write_all(&bytes)?;
            return Ok(Report { chars, ms: t0.elapsed().as_secs_f64() * 1000.0, ..flow_report(&f) });
        }
        _ => {
            let (blocks, report) = convert(doc, pages, opts, images, cancel)?;
            let s = match opts.format {
                Format::Markdown => markdown::write(&blocks, opts, &doc.info()),
                _ => text::write(&blocks, opts),
            };
            (s, report)
        }
    };
    go()?;
    out.write_all(s.as_bytes())?;
    report.chars = s.chars().count();
    report.ms = t0.elapsed().as_secs_f64() * 1000.0;
    Ok(report)
}

/// The Markdown of a selection (Copy as Markdown): its pages' text within the selection, with
/// headings, lists, code, emphasis and links; no images or page marks.
pub fn selection_markdown(doc: &Document, sel: &Selection, cancel: &CancelToken) -> Result<String> {
    let (a, b) = sel.range();
    let last = b.page.min(doc.page_count().saturating_sub(1));
    let pages: Vec<usize> = (a.page..=last).collect();
    let mut ranges = Vec::new();
    for &p in &pages {
        let n = doc.text_page(p)?.chars.len();
        ranges.push(Some(sel.page_range(p, n).unwrap_or(0..0)));
    }
    let opts = Options { tables: Tables::None, ..Options::default() };
    let how = page::Read { tables: Tables::None, headings: true, images: None, tagged: None };
    let (drafts, _) = read_pages(doc, &pages, Some(&ranges), &how, 0, cancel)?;
    let built = doc::build(drafts, false, &opts, &[], true);
    Ok(markdown::write(&built.blocks, &opts, &doc.info()).trim_end().to_string())
}

// ---- Reflow: a window of pages as the whole document would flow it ----

/// Pages a document's measures are taken from: all of a shorter document, else this many spread
/// through it.
const SAMPLE: usize = 24;

/// The pages of an `n`-page document its measures are taken from (0-based).
pub(crate) fn sample_pages(n: usize) -> Vec<usize> {
    if n <= SAMPLE { (0..n).collect() } else { (0..SAMPLE).map(|k| k * (n - 1) / (SAMPLE - 1)).collect() }
}
/// Pages on each side of a window read for running heads and feet (four: a head set on odd pages
/// only still shows twice).
const NEIGHBOURS: usize = 4;

/// A document's own measures (body size, running heads and feet, heading sizes, vocabulary) from a
/// sample of its pages, and its tagged headings: taken once, kept with the document, so a window of
/// pages converts on its own as the whole document would.
pub struct Pass {
    measures: doc::Measures,
    /// Its headings are tagged: a window's come from the structure tree, for its own pages.
    tagged: bool,
}

impl Pass {
    /// The document's body text size in points, from the sample (none without text): a reader
    /// draws a page's figure or table at the scale its own text has to the page's.
    pub fn body_size(&self) -> Option<f32> {
        self.measures.body_size()
    }

    pub fn sample(doc: &Document, cancel: &CancelToken) -> Result<Pass> {
        let n = doc.page_count();
        let pages = sample_pages(n);
        // Tagged headings, from the sample's pages and the first ones (a title, the first chapter):
        // a page at a time, not the whole structure tree (the PDF Reference's takes 150 ms to walk,
        // and holds none).
        let first: Vec<usize> = (0..n.min(16)).filter(|p| !pages.contains(p)).collect();
        let tagged = pages.iter().chain(&first).map(|&p| doc.page_headings(p).len()).sum::<usize>() >= 2;
        // Read as the flow reads its pages, tables found: a table's header words on several pages
        // ("This Month" over the Treasury statement's tables) are no running head. No slower.
        let how = page::Read { tables: Tables::Auto, headings: !tagged, images: None, tagged: None };
        let (drafts, _) = read_pages(doc, &pages, None, &how, 0, cancel)?;
        let mut measures = doc::Measures::default();
        for d in &drafts {
            measures.measure(d, !tagged);
        }
        Ok(Pass { measures, tagged })
    }
}

/// A block of a flow, with where it is on the pages: its lines, and a figure's or table's region
/// (page, box) to render in its place.
#[derive(Clone, Debug)]
pub struct FlowBlock {
    pub block: Block,
    pub source: Vec<Source>,
    pub region: Option<(usize, Rect)>,
}

/// Pages flowed for reading.
#[derive(Clone, Debug)]
pub struct Flow {
    /// The pages, 0-based, in order.
    pub pages: Vec<usize>,
    pub blocks: Vec<FlowBlock>,
    /// Text left out: running heads, feet and page numbers, vertical lines.
    pub left_out: Vec<Source>,
    /// The document's body text size in points ([`Pass::body_size`]), when it has text.
    pub body_size: Option<f32>,
    /// The figures a reading view sets together as galleries ([`figure_runs`]): a run doesn't
    /// cross windows.
    pub runs: Vec<FigureRun>,
}

/// A figure of the document, as `figures` lists them.
#[derive(Clone, Debug, PartialEq)]
pub struct FigureRef {
    /// 0-based.
    pub page: usize,
    /// Its region on the page, in page space.
    pub rect: Rect,
    /// Its alt text: its caption's start, else "Figure".
    pub alt: String,
    /// The caption under it, or under the figures beside it when they share one.
    pub caption: Option<String>,
}

/// Every figure of the document in reading order, as reading mode shows them: an image viewer
/// steps through them all, by the same index on every platform. Flows the document six pages at
/// a time, as the readers do, with `pass`.
pub fn figures(doc: &Document, pass: &Pass, cancel: &CancelToken) -> Result<Vec<FigureRef>> {
    let n = doc.page_count();
    let mut out: Vec<FigureRef> = Vec::new();
    for w in (0..n).step_by(6) {
        let pages: Vec<usize> = (w..(w + 6).min(n)).collect();
        // The figures since the last caption: it's theirs (Figure 2's two halves share one).
        let mut waiting = Vec::new();
        for b in flow(doc, &pages, pass, cancel)?.blocks {
            match (&b.block, b.region) {
                (Block::Figure { alt, .. }, Some((page, rect))) => {
                    waiting.push(out.len());
                    out.push(FigureRef { page, rect, alt: alt.clone(), caption: None });
                }
                (Block::Caption(t), _) => {
                    let text = plain(t);
                    for &i in &waiting {
                        out[i].caption = Some(text.clone());
                    }
                    waiting.clear();
                }
                (Block::Page { .. }, _) => {}
                _ => waiting.clear(),
            }
        }
    }
    Ok(out)
}

/// `pages` (0-based, in order) flowed: their blocks in reading order with their sources, the
/// document's measures from `pass`.
pub fn flow(doc: &Document, pages: &[usize], pass: &Pass, cancel: &CancelToken) -> Result<Flow> {
    let opts = Options::default();
    let (drafts, _) = flow_drafts(doc, pages, pass, Tables::Auto, None, opts.threads, cancel)?;
    let built = doc::build(drafts, pass.tagged, &opts, &[&pass.measures, &flow_edges(doc, pages)], false);
    let mut blocks: Vec<FlowBlock> = built.blocks.into_iter().zip(built.sources).map(|(block, s)| FlowBlock { block, source: s.lines, region: s.region }).collect();
    number_notes(&mut blocks);
    let runs = figure_runs(&blocks);
    Ok(Flow { pages: pages.to_vec(), blocks, left_out: built.left_out, body_size: pass.body_size(), runs })
}

/// Footnotes numbered once per document, not per window: page p's k-th note (0-based p, in the
/// order the page sets its notes) is `(p + 1) * 1000 + k`, whichever window flows it, and the
/// marks referring to it say so. A reading view looks a mark's note up among all its loaded
/// windows by that number (each window numbered its own from 1: page 7's "5" opened page 1's "∗").
fn number_notes(blocks: &mut [FlowBlock]) {
    let mut ids: HashMap<u32, u32> = HashMap::new();
    let mut on_page: HashMap<usize, u32> = HashMap::new();
    for fb in blocks.iter() {
        if let Block::Footnote { n, .. } = &fb.block
            && *n > 0
            && !ids.contains_key(n)
        {
            let page = fb.source.first().map_or(0, |s| s.page);
            let k = on_page.entry(page).or_default();
            *k += 1;
            ids.insert(*n, (page as u32 + 1) * 1000 + *k);
        }
    }
    let renote = |spans: &mut [Span]| {
        for s in spans {
            s.note = s.note.and_then(|n| ids.get(&n).copied());
        }
    };
    for fb in blocks.iter_mut() {
        match &mut fb.block {
            Block::Footnote { n, text, referenced, .. } => {
                *n = ids.get(n).copied().unwrap_or(0);
                *referenced &= *n > 0;
                renote(text);
            }
            Block::Title(t) | Block::Para(t) | Block::Caption(t) | Block::Heading { text: t, .. } => renote(t),
            Block::List { items, .. } => items.iter_mut().for_each(|(_, _, t)| renote(t)),
            Block::Code(_) | Block::Table { .. } | Block::Figure { .. } | Block::Page { .. } => {}
        }
    }
}

/// `pages` read for the flow: a tagged document's headings from its structure tree, page by page,
/// else found in the text (`pass` decides which, for the whole document); figures written out
/// through `images` when given.
fn flow_drafts(doc: &Document, pages: &[usize], pass: &Pass, tables: Tables, images: Option<&dyn ImageWriter>, threads: usize, cancel: &CancelToken) -> Result<(Vec<page::PageDraft>, Vec<usize>)> {
    let mut tagged: page::Tagged = Default::default();
    if pass.tagged {
        for &p in pages {
            let hs = doc.page_headings(p);
            if !hs.is_empty() {
                tagged.insert(p, hs.into_iter().map(|h| (h.level, h.mcids, h.text)).collect());
            }
        }
    }
    let how = page::Read { tables, headings: !pass.tagged, images, tagged: pass.tagged.then_some(&tagged) };
    read_pages(doc, pages, None, &how, threads, cancel)
}

/// Running heads and feet on the pages around `pages` too: a chapter's own.
fn flow_edges(doc: &Document, pages: &[usize]) -> doc::Measures {
    let mut edges = doc::Measures::default();
    if let (Some(&a), Some(&b)) = (pages.first(), pages.last()) {
        for p in (a.saturating_sub(NEIGHBOURS)..a).chain(b + 1..(b + 1 + NEIGHBOURS).min(doc.page_count())) {
            if let Ok(tp) = doc.text_page(p) {
                edges.edges(&tp);
            }
        }
    }
    edges
}

/// What a block of a page's running text is, for editing it as a paragraph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextKind {
    Paragraph,
    Heading,
    Caption,
    Footnote,
    List,
}

/// A block of a page's running text: its kind, and its lines on the page (each one's box and
/// characters), in reading order.
#[derive(Clone, Debug)]
pub struct TextBlock {
    pub kind: TextKind,
    pub lines: Vec<Source>,
}

impl TextBlock {
    /// Why it's edited a line at a time whatever its lines: a list's items, and footnotes in a
    /// row, aren't told apart by its lines (two of a thesis's footnotes read as one block).
    pub fn line_only(&self) -> Option<&'static str> {
        matches!(self.kind, TextKind::List | TextKind::Footnote).then_some("Lists and footnotes are edited a line at a time for now.")
    }
}

/// Page `page`'s blocks of running text, as reading mode flows them (columns, tables, figures,
/// running heads and feet already told apart), the document's measures from `pass`: of a
/// paragraph carried over from or on to another page, the lines on this one.
pub fn text_blocks(doc: &Document, page: usize, pass: &Pass, cancel: &CancelToken) -> Result<Vec<TextBlock>> {
    let f = flow(doc, &[page], pass, cancel)?;
    Ok(f.blocks
        .into_iter()
        .filter_map(|b| {
            let kind = match &b.block {
                Block::Para(_) => TextKind::Paragraph,
                Block::Title(_) | Block::Heading { .. } => TextKind::Heading,
                Block::Caption(_) => TextKind::Caption,
                Block::Footnote { .. } => TextKind::Footnote,
                Block::List { .. } => TextKind::List,
                _ => return None,
            };
            // A footnote's mark set apart is a source of its own on its line's box: one line.
            let mut lines: Vec<Source> = Vec::new();
            for s in b.source.into_iter().filter(|s| s.page == page) {
                match lines.last_mut() {
                    Some(l) if l.rect == s.rect => l.chars = l.chars.start.min(s.chars.start)..l.chars.end.max(s.chars.end),
                    _ => lines.push(s),
                }
            }
            (!lines.is_empty()).then_some(TextBlock { kind, lines })
        })
        .collect())
}

#[cfg(feature = "json")]
mod json;
#[cfg(feature = "json")]
pub use json::figures_json;

#[cfg(test)]
mod tests {
    use super::*;

    /// A PDF from object bodies (each without `N 0 obj`).
    fn pdf(objs: &[String]) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offs = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offs.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let x = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f\r\n", objs.len() + 1).as_bytes());
        for o in offs {
            out.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
        out
    }

    /// Copy as Markdown: the blocks taken, cut where the copy starts and ends, a paragraph's bold
    /// kept; part of one list item alone is a paragraph; part of a table keeps the rows taken, the
    /// cells not taken empty.
    #[test]
    fn a_copy_as_markdown_cuts_its_blocks_where_it_starts_and_ends() {
        let bold = |t: &str| Span { text: t.into(), bold: true, ..Default::default() };
        let para = Block::Para(vec![Span::plain("Read "), bold("this"), Span::plain(" twice.")]);
        let list = Block::List { ordered: true, items: vec![(0, Some(1), vec![Span::plain("first item")]), (0, Some(2), vec![Span::plain("second item")])] };
        let rows = vec![vec!["Name".to_string(), "Q1".to_string()], vec!["A".to_string(), "1".to_string()], vec!["B".to_string(), "2".to_string()]];
        let table = Block::Table { rows, header_rows: 1, method: TableMethod::Lattice, spans: vec![], widths: vec![] };
        let mut c = Copy::markdown();
        c.block(&para, Some((0, 2)), None);
        c.block(&list, None, None);
        // To the third cell's end ("A"): the header row, then A beside an empty cell.
        c.block(&table, None, Some((2, 1)));
        assert_eq!(c.finish_markdown(), "ad **this** twice.\n\n1. first item\n2. second item\n\n| Name | Q1 |\n| --- | --- |\n| A |  |");
        let mut one = Copy::markdown();
        one.block(&list, Some((1, 3)), Some((1, 6)));
        assert_eq!(one.finish_markdown(), "ond");
    }

    /// A table cell's dot leader is layout, not text (the census's Table A-1): four dots or more
    /// at its end go, an ellipsis or a cell of dots alone stays.
    #[test]
    fn a_table_cells_dot_leader_is_dropped() {
        assert_eq!(doc::unleader("All households . . . . . . . . . . .".into()), "All households");
        assert_eq!(doc::unleader("Female householder, no spouse present . . . . . . . .".into()), "Female householder, no spouse present");
        assert_eq!(doc::unleader("Total.........".into()), "Total");
        assert_eq!(doc::unleader("and so on...".into()), "and so on...");
        assert_eq!(doc::unleader(". . . .".into()), ". . . .");
        assert_eq!(doc::unleader("4.92".into()), "4.92");
    }

    /// A short line just under a picture, centred on it or flush with its start edge, is its
    /// caption, though it doesn't say "Figure 2" (Wikipedia's, as Cairo's mosques' names); a short
    /// line under a picture but outside it stays a paragraph.
    #[test]
    fn a_short_line_centred_under_a_picture_is_its_caption() {
        let image = "<< /Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length 25 >>\nstream\nff000000ff000000ffffffff>\nendstream".to_string();
        let line = |x: i32, y: i32, s: &str| format!("BT /F1 10 Tf {x} {y} Td ({s}) Tj ET\n");
        let mut content = String::new();
        for (k, words) in ["The page reads as a paragraph of running text, long enough to be the body", "of the document and not a label on a figure or the name under a picture."].iter().enumerate() {
            content += &line(72, 740 - 14 * k as i32, words);
        }
        // A picture centred on the page, its name centred under it ("The old mosque", about 70 points).
        content += "q 150 0 0 150 231 540 cm /Im1 Do Q\n";
        content += &line(271, 526, "The old mosque");
        for (k, words) in ["Then more of the document follows as running text, long enough to be the body", "of the page, after the picture and its name and before the next picture."].iter().enumerate() {
            content += &line(72, 490 - 14 * k as i32, words);
        }
        // A picture at the right, a short line under it at the text's left edge.
        content += "q 150 0 0 150 380 330 cm /Im1 Do Q\n";
        content += &line(72, 316, "Some words here");
        for (k, words) in ["And the document goes on as running text, long enough to be the body of", "the page, between the pictures and their names and the lines under them."].iter().enumerate() {
            content += &line(72, 290 - 14 * k as i32, words);
        }
        // A picture at the left, its name flush with its left edge just under it.
        content += "q 150 0 0 150 72 90 cm /Im1 Do Q\n";
        content += &line(72, 80, "A bridge at dusk");
        let bytes = pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /XObject << /Im1 5 0 R >> /Font << /F1 6 0 R >> >> >>".into(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            image,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        ]);
        let path = std::env::temp_dir().join(format!("reader-export-named-{}.pdf", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let doc = Document::open(&path).unwrap();
        let cancel = CancelToken::new();
        let all = figures(&doc, &Pass::sample(&doc, &cancel).unwrap(), &cancel).unwrap();
        let _ = std::fs::remove_file(&path);
        let got: Vec<Option<&str>> = all.iter().map(|f| f.caption.as_deref()).collect();
        assert_eq!(got, vec![Some("The old mosque"), None, Some("A bridge at dusk")], "{all:#?}");
    }

    /// Footnotes are numbered once per document: two windows with a note each (each "1" on its
    /// page) give page 1's note 1001 and page 2's 2001, flowed alone or together, and each mark
    /// refers to its own page's note.
    #[test]
    fn footnotes_keep_their_number_in_any_window() {
        let page = |which: &str| {
            let line = |y: i32, s: &str| format!("BT /F1 10 Tf 72 {y} Td ({s}) Tj ET\n");
            let mut c = String::new();
            // Each page's own words: lines two pages share are a running head's.
            for (k, words) in [format!("The {which} page reads as running text, long enough to be the body of the"), format!("document, with more words on the {which} page so that it reads as a paragraph,")].iter().enumerate() {
                c += &line(700 - 14 * k as i32, words);
            }
            // The mark raised and smaller, straight after the line's last word.
            c += &format!("BT /F1 10 Tf 72 672 Td (and the {which} page's last line refers to a note) Tj /F1 6 Tf 4 Ts (1) Tj 0 Ts ET\n");
            for (k, words) in [format!("Then the {which} page goes on as running text, long enough to be the body of"), format!("the document, so that the {which} page's note is set apart from the words above.")].iter().enumerate() {
                c += &line(640 - 14 * k as i32, words);
            }
            c += &format!("BT /F1 7 Tf 72 60 Td (1 The {which} page's note says where the words above come from.) Tj ET\n");
            c
        };
        let (one, two) = (page("first"), page("second"));
        let bytes = pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 5 0 R /Resources << /Font << /F1 7 0 R >> >> >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R /Resources << /Font << /F1 7 0 R >> >> >>".into(),
            format!("<< /Length {} >>\nstream\n{one}\nendstream", one.len()),
            format!("<< /Length {} >>\nstream\n{two}\nendstream", two.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        ]);
        let path = std::env::temp_dir().join(format!("reader-export-notes-{}.pdf", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let doc = Document::open(&path).unwrap();
        let cancel = CancelToken::new();
        let pass = Pass::sample(&doc, &cancel).unwrap();
        // Each footnote's number, and the notes its pages' text refers to.
        let notes = |pages: &[usize]| {
            let f = flow(&doc, pages, &pass, &cancel).unwrap();
            let ns: Vec<u32> = f.blocks.iter().filter_map(|b| if let Block::Footnote { n, .. } = b.block { Some(n) } else { None }).collect();
            let refs: Vec<u32> = f.blocks.iter().filter_map(|b| if let Block::Para(t) = &b.block { Some(t) } else { None }).flatten().filter_map(|s| s.note).collect();
            (ns, refs)
        };
        let (alone1, alone2, both) = (notes(&[0]), notes(&[1]), notes(&[0, 1]));
        let _ = std::fs::remove_file(&path);
        assert_eq!(alone1, (vec![1001], vec![1001]));
        assert_eq!(alone2, (vec![2001], vec![2001]));
        assert_eq!(both, (vec![1001, 2001], vec![1001, 2001]));
    }

    /// Figure runs as every reading view sets them: two figures each with its own caption, two
    /// sharing one, a page's start inside a run, a figure alone (no run), and an Arabic run.
    #[test]
    fn figure_runs_group_figures_with_their_captions() {
        let fig = || FlowBlock { block: Block::Figure { path: None, alt: "Figure".into() }, source: vec![], region: Some((0, reader_core::Rect::new(0.0, 0.0, 100.0, 50.0))) };
        let text = |b: Block| FlowBlock { block: b, source: vec![], region: None };
        let cap = |t: &str| text(Block::Caption(vec![Span::plain(t)]));
        let para = |t: &str| text(Block::Para(vec![Span::plain(t)]));
        let page = || text(Block::Page { page: 1, empty: false, reflows: true });
        let blocks = vec![
            para("Words before."), // 0
            fig(), cap("One"), fig(), cap("Two"), // 1-4: each its own
            para("Between."), // 5
            fig(), page(), fig(), cap("Both"), // 6-9: across a page's start, one caption for both
            para("Between."), // 10
            fig(), cap("Alone"), // 11-12: no run
            para("كلمات"), // 13
            fig(), fig(), // 14-15: the words after are Arabic
            para("كلمات أخرى"),
        ];
        let runs = figure_runs(&blocks);
        let want = |figures: Vec<(usize, Option<usize>)>, shared, rtl| FigureRun { figures, shared, rtl };
        assert_eq!(runs, vec![want(vec![(1, Some(2)), (3, Some(4))], None, false), want(vec![(6, None), (8, None)], Some(9), false), want(vec![(14, None), (15, None)], None, true)]);
    }

    /// Gallery rows: pictures fill a row near its height, a wide one takes a row of its own, and a
    /// last row that would stretch past half again the height doesn't fill.
    #[test]
    fn justify_packs_tiles_into_rows_near_their_height() {
        assert_eq!(justify(&[1.0, 1.0, 1.0, 1.0], 400.0, 100.0, 0.0), vec![(0..4, true)]);
        assert_eq!(justify(&[1.0, 1.0, 6.0, 1.0, 1.0], 400.0, 100.0, 0.0), vec![(0..3, true), (3..5, false)]);
        assert_eq!(justify(&[1.0, 1.0, 8.0, 1.0, 1.0], 400.0, 100.0, 0.0), vec![(0..2, true), (2..3, true), (3..5, false)]);
        assert_eq!(justify(&[1.0], 400.0, 100.0, 6.0), vec![(0..1, false)]);
        assert_eq!(justify(&[], 400.0, 100.0, 6.0), vec![]);
    }

    /// Two pictures side by side over one caption, a paragraph, then a third over its own.
    #[test]
    fn figures_are_listed_in_reading_order_with_their_captions() {
        let image = "<< /Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length 25 >>\nstream\nff000000ff000000ffffffff>\nendstream".to_string();
        let line = |x: i32, y: i32, s: &str| format!("BT /F1 10 Tf {x} {y} Td ({s}) Tj ET\n");
        let mut content = String::from("q 150 0 0 150 72 560 cm /Im1 Do Q q 150 0 0 150 300 560 cm /Im1 Do Q\n");
        content += &line(72, 540, "Figure 1: Two pictures side by side, the caption running under both of them.");
        for (k, words) in ["The text between the figures reads as a paragraph of the page, long enough", "to be the body of the document and not a label on a figure or a caption."].iter().enumerate() {
            content += &line(72, 500 - 14 * k as i32, words);
        }
        content += "q 150 0 0 150 72 250 cm /Im1 Do Q\n";
        content += &line(72, 230, "Figure 2: A third picture alone.");
        let bytes = pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /XObject << /Im1 5 0 R >> /Font << /F1 6 0 R >> >> >>".into(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            image,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        ]);
        let path = std::env::temp_dir().join(format!("reader-export-figures-{}.pdf", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let doc = Document::open(&path).unwrap();
        let cancel = CancelToken::new();
        let all = figures(&doc, &Pass::sample(&doc, &cancel).unwrap(), &cancel).unwrap();
        let _ = std::fs::remove_file(&path);
        let got: Vec<(i32, i32, Option<&str>)> = all.iter().map(|f| (f.rect.x0 as i32, f.rect.y0 as i32, f.caption.as_deref())).collect();
        let (one, two) = (Some("Figure 1: Two pictures side by side, the caption running under both of them."), Some("Figure 2: A third picture alone."));
        assert_eq!(got, vec![(72, 82, one), (300, 82, one), (72, 392, two)], "{all:#?}");
    }

    /// A label beside a picture, outside its box, over the picture's caption, set smaller than the
    /// text (issue13915's Figure 8, its "“1”"): a paragraph of its own. The paragraph carried over from the page before goes on
    /// after the caption, not from the label, and the figure keeps its caption as alt text.
    #[test]
    fn a_figures_label_doesnt_take_the_paragraph_after_its_caption() {
        let image = "<< /Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length 25 >>\nstream\nff000000ff000000ffffffff>\nendstream".to_string();
        let line = |x: i32, y: i32, s: &str| format!("BT /F1 10 Tf {x} {y} Td ({s}) Tj ET\n");
        let mut one = String::new();
        for (k, words) in ["The first page reads as a paragraph of running text, long enough to be the", "body of the document, and its last sentence goes on to the next page where it"].iter().enumerate() {
            one += &line(72, 700 - 14 * k as i32, words);
        }
        let mut two = "q 200 0 0 150 150 560 cm /Im1 Do Q\n".to_string();
        // Set smaller than the text, as a figure's words are.
        two += "BT /F1 7 Tf 356 640 Td (label) Tj ET\n";
        two += &line(72, 520, "Figure 3: A picture with a label beside it, set as the figure's caption.");
        for (k, words) in ["ends after the figure, as the carried over paragraph goes on and finishes here.", "Then another paragraph of the document follows, long enough to be running text."].iter().enumerate() {
            two += &line(72, 480 - 14 * k as i32, words);
        }
        let bytes = pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 5 0 R /Resources << /Font << /F1 8 0 R >> >> >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R /Resources << /XObject << /Im1 7 0 R >> /Font << /F1 8 0 R >> >> >>".into(),
            format!("<< /Length {} >>\nstream\n{one}\nendstream", one.len()),
            format!("<< /Length {} >>\nstream\n{two}\nendstream", two.len()),
            image,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        ]);
        let path = std::env::temp_dir().join(format!("reader-export-figure-label-{}.pdf", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let doc = Document::open(&path).unwrap();
        let (blocks, _) = convert(&doc, &[0, 1], &Options::default(), None, &CancelToken::new()).unwrap();
        let _ = std::fs::remove_file(&path);
        let text = |b: &Block| match b {
            Block::Para(t) => format!("para: {}", crate::model::plain(t)),
            Block::Caption(t) => format!("caption: {}", crate::model::plain(t)),
            Block::Figure { alt, .. } => format!("figure: {alt}"),
            _ => String::new(),
        };
        let got: Vec<String> = blocks.iter().map(text).filter(|t| !t.is_empty()).collect();
        assert!(got.iter().any(|t| t.starts_with("para: The first page") && t.contains("where it ends after the figure")), "{got:#?}");
        assert!(got.contains(&"para: label".to_string()), "{got:#?}");
        assert!(got.iter().any(|t| t.starts_with("figure: Figure 3:")), "{got:#?}");
    }

    /// Two pictures side by side over one caption, the right one's top higher (attention.pdf's
    /// Figure 2): listed left to right, as the caption names them, not by their tops.
    #[test]
    fn figures_side_by_side_are_listed_left_to_right() {
        let image = "<< /Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length 25 >>\nstream\nff000000ff000000ffffffff>\nendstream".to_string();
        let line = |x: i32, y: i32, s: &str| format!("BT /F1 10 Tf {x} {y} Td ({s}) Tj ET\n");
        let mut content = line(72, 740, "The paragraph before the figure reads as the body of the page, long enough to");
        content += &line(72, 726, "be text and not a label: the figure below it comes next in reading order.");
        // The left picture 100 pt tall from y 520, the right one 160 pt tall from y 500: its top higher.
        content += "q 100 0 0 100 100 520 cm /Im1 Do Q q 140 0 0 160 320 500 cm /Im1 Do Q\n";
        content += &line(72, 480, "Figure 2: (left) One kind of attention. (right) Another kind, several of the first.");
        for (k, words) in ["The text after the figures reads as a paragraph of the page, long enough", "to be the body of the document and not a label on a figure or a caption."].iter().enumerate() {
            content += &line(72, 440 - 14 * k as i32, words);
        }
        let bytes = pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /XObject << /Im1 5 0 R >> /Font << /F1 6 0 R >> >> >>".into(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            image,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        ]);
        let path = std::env::temp_dir().join(format!("reader-export-figure-row-{}.pdf", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let doc = Document::open(&path).unwrap();
        let cancel = CancelToken::new();
        let all = figures(&doc, &Pass::sample(&doc, &cancel).unwrap(), &cancel).unwrap();
        let _ = std::fs::remove_file(&path);
        let lefts: Vec<i32> = all.iter().map(|f| f.rect.x0 as i32).collect();
        assert_eq!(lefts, vec![100, 320], "{all:#?}");
    }
}
