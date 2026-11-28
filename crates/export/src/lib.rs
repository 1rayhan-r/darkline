//! \`reader-export\`: PDF to Markdown and plain text, deterministically and fast.
//!
//! One pipeline, then thin writers:
//!
//! 1. **Pages** (in parallel, \`page.rs\`): each page read with styles (\`Document::styled_page\`):
//!    lines as styled spans (bold, italic, code, links, raised marks), CJK justification spaces
//!    dropped; tables from ruling lines (lattice), horizontal rules (hybrid) or alignment
//!    (stream, \`tables.rs\`); figures; lines into blocks; reading order (the page's own when it
//!    reads top to bottom within columns, else a recursive XY-cut).
//! 2. **Document** (in order, \`doc.rs\`): body size, vocabulary, running heads and feet,
//!    headings (the tags, or the outline generator's heuristic), footnotes, then each block as
//!    headings, paragraphs, lists, code, captions; paragraphs joined across blocks and pages;
//!    a word broken at a line's end joined, keeping its hyphen when the document spells it so.
//! 3. **Writers**: Markdown (CommonMark plus GFM tables and footnotes, \`markdown.rs\`) and plain
//!    text (\`text.rs\`; paragraphs, lines as on the page, or the page's layout).
//!
//! No models: everything is geometry and the fonts' own information.

mod doc;
#[cfg(feature = "files")]
pub mod files;
mod layout;
mod markdown;
mod model;
mod page;
mod tables;
mod text;

pub use doc::HeadingSource;
pub use layout::layout;
pub use model::{Block, Inline, Link, Span, TableMethod, plain};
pub use text::lines_text;

use reader_core::{CancelToken, Document, Error, Rect, Result, Selection};
use std::time::Instant;

/// What to write.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    Markdown,
    Text,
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
    /// \`<!-- page N -->\` before each page (Markdown).
    pub page_markers: bool,
    /// YAML front matter from the document's metadata (Markdown).
    pub front_matter: bool,
    /// Keep running heads, feet and page numbers.
    pub keep_furniture: bool,
    pub tables: Tables,
    /// Pages read at once (0: one per core, up to 16).
    pub threads: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self { format: Format::Markdown, text_mode: TextMode::Paragraphs, page_breaks: false, page_markers: false, front_matter: false, keep_furniture: false, tables: Tables::Auto, threads: 0 }
    }
}

/// Saves figures' images (\`files::ImageFiles\` writes them beside the output).
pub trait ImageWriter: Sync {
    /// Save the images page \`page\` (0-based) draws; each one's box in page space and its path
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
    /// \`tagged\` (the structure tree's headings), \`text\` (the heuristic), \`none\`; absent for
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

/// Every page of \`pages\` read with styles, in parallel, in order.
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

/// The document model of \`pages\` (0-based, in order) and its report (images saved through
/// \`images\` when given).
pub fn convert(doc: &Document, pages: &[usize], opts: &Options, images: Option<&dyn ImageWriter>, cancel: &CancelToken) -> Result<(Vec<Block>, Report)> {
    let t0 = Instant::now();
    // Tagged headings (two or more in the pages), read with each page's glyphs.
    let mut tagged: page::Tagged = Default::default();
    for h in doc.structure_headings() {
        if let Some(p) = h.page.filter(|p| pages.contains(p)) {
            tagged.entry(p).or_default().push((h.level, h.mcids, h.text));
        }
    }
    let is_tagged = tagged.values().map(|v| v.len()).sum::<usize>() >= 2;
    let how = page::Read { tables: opts.tables, headings: !is_tagged, images, tagged: is_tagged.then_some(&tagged) };
    let (drafts, failed) = read_pages(doc, pages, None, &how, opts.threads, cancel)?;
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
    let built = doc::build(drafts, is_tagged, opts);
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

/// Export \`pages\` (0-based, in order) of \`doc\` as \`opts\` says, into \`out\`.
pub fn export(doc: &Document, pages: &[usize], opts: &Options, images: Option<&dyn ImageWriter>, cancel: &CancelToken, out: &mut dyn std::io::Write) -> Result<Report> {
    let t0 = Instant::now();
    let (s, mut report) = match (opts.format, opts.text_mode) {
        (Format::Text, TextMode::Lines | TextMode::Layout) => {
            let mut s = String::new();
            for (k, &p) in pages.iter().enumerate() {
                if cancel.is_cancelled() {
                    return Err(Error::cancelled());
                }
                let tp = doc.text_page(p)?;
                if k > 0 {
                    s.push_str(if opts.page_breaks { "\n\x0c" } else { "\n\n" });
                }
                s.push_str(&if opts.text_mode == TextMode::Layout { layout(&tp) } else { lines_text(&tp) });
            }
            s.push('\n');
            (s, Report { pages: pages.iter().map(|p| p + 1).collect(), ..Default::default() })
        }
        _ => {
            let (blocks, report) = convert(doc, pages, opts, images, cancel)?;
            let s = match opts.format {
                Format::Markdown => markdown::write(&blocks, opts, &doc.info()),
                Format::Text => text::write(&blocks, opts),
            };
            (s, report)
        }
    };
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
    let built = doc::build(drafts, false, &opts);
    Ok(markdown::write(&built.blocks, &opts, &doc.info()).trim_end().to_string())
}
