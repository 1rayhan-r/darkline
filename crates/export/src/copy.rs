//! What copying reading mode's text gives, the same on every platform: its texts in reading order,
//! a blank line between paragraphs, a list's items a line each with their markers (put back when
//! an item is copied from its start), a footnote with its mark, a contents entry's title and page
//! number tab-separated, and a table's rows a line each with a tab between cells, as many as the
//! columns between them: an empty cell, or one a merged cell covers, keeps its place, as a
//! spreadsheet pastes it. Figures have no text.
//!
//! Each block shows its text as *pieces* (`pieces`), which a reading view draws as its selectable
//! texts and a selection's ends are placed in: a paragraph, heading, caption, footnote or code block
//! is one; a list one per item (a contents entry two: its title and its page number); a table one
//! per cell that holds something, in reading order (`table_cells`).

use crate::model::{Block, CellSpan, Link, Span, plain};
use crate::{Flow, Pass};
use reader_core::{CancelToken, Document, Result};

/// A table cell as a reading view sets it: over rows `row..row + rows` and kept columns
/// `at..at + cols` (the columns that hold something; one a merged cell covers isn't a cell).
#[derive(Clone, Debug, PartialEq)]
pub struct TableCell {
    pub row: usize,
    pub rows: usize,
    pub at: usize,
    pub cols: usize,
    pub text: String,
}

/// A table's cells: `kept`, its source columns that hold something, in order; `cells`, row by row,
/// each where it starts (its text trimmed; an empty one is a cell too, drawn with its rule).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableCells {
    pub kept: Vec<usize>,
    pub cells: Vec<TableCell>,
}

/// `rows` with `spans` (the flow's `merged`, as Word and Excel export them): each merged cell over
/// its columns and rows (clipped to the table; one overlapping another left out), the cells it
/// covers not cells, and the columns that hold nothing left out.
pub fn table_cells(rows: &[Vec<String>], spans: &[CellSpan]) -> TableCells {
    let n = rows.len();
    let m = rows.iter().map(Vec::len).max().unwrap_or(0).max(spans.iter().filter(|s| s.row < n).map(|s| s.col + 1).max().unwrap_or(0));
    let text = |r: usize, c: usize| rows.get(r).and_then(|x| x.get(c)).map_or("", |t| t.trim());
    let mut top: Vec<Option<(usize, usize)>> = vec![None; n * m];
    let mut under = vec![false; n * m];
    for s in spans.iter().filter(|s| s.row < n && s.col < m) {
        let (h, w) = (s.rows.max(1).min(n - s.row), s.cols.max(1).min(m - s.col));
        let cells = || (s.row..s.row + h).flat_map(move |r| (s.col..s.col + w).map(move |c| r * m + c));
        if (h, w) == (1, 1) || cells().any(|k| top[k].is_some() || under[k]) {
            continue;
        }
        top[s.row * m + s.col] = Some((h, w));
        for k in cells().skip(1) {
            under[k] = true;
        }
    }
    let kept: Vec<usize> = (0..m).filter(|&c| (0..n).any(|r| !under[r * m + c] && !text(r, c).is_empty())).collect();
    let at = |c: usize| kept.iter().position(|&k| k >= c).unwrap_or(kept.len());
    let mut cells = Vec::new();
    for r in 0..n {
        for c in (0..m).filter(|&c| !under[r * m + c]) {
            let (h, w) = top[r * m + c].unwrap_or((1, 1));
            let (a, k) = (at(c), at(c + w) - at(c));
            if k > 0 {
                cells.push(TableCell { row: r, rows: h, at: a, cols: k, text: text(r, c).to_string() });
            }
        }
    }
    TableCells { kept, cells }
}

/// A contents page's entry as the flow gives it (a title, " … ", its page number, both linked):
/// the title, the number, and where it goes.
pub fn contents_entry(spans: &[Span]) -> Option<(String, String, usize, Option<f32>)> {
    let [.., dots, num] = spans else { return None };
    let Some(Link::Page(p, top)) = &num.link else { return None };
    (dots.text.trim() == "…" && num.text.chars().count() <= 6).then(|| (plain(&spans[..spans.len() - 2]), num.text.clone(), *p, *top))
}

/// A list item's marker as copied: "1. ", else "- ".
pub fn item_marker(ordered: bool, number: Option<u32>) -> String {
    match (ordered, number) {
        (true, Some(m)) => format!("{m}. "),
        _ => "- ".to_string(),
    }
}

/// One of a block's texts, as a reading view draws it, and how copying joins it.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub text: String,
    pub kind: PieceKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PieceKind {
    /// Text, and what goes before it when it's copied from its start (a list item's marker, a
    /// footnote's mark). A blank line between blocks; a block's own pieces (its items) a line each.
    Text { prefix: String },
    /// A contents entry's page number, a tab after its title.
    EntryPage,
    /// A table cell, at `row` and kept column `at`.
    Cell { row: usize, at: usize },
}

fn text(text: String, prefix: String) -> Piece {
    Piece { text, kind: PieceKind::Text { prefix } }
}

/// `block`'s pieces in reading order (none for a figure or a page's start).
pub fn pieces(block: &Block) -> Vec<Piece> {
    match block {
        Block::Title(t) | Block::Para(t) | Block::Caption(t) | Block::Heading { text: t, .. } => vec![text(plain(t), String::new())],
        Block::Footnote { mark, text: t, .. } => vec![text(plain(t), format!("{mark} "))],
        Block::Code(lines) => vec![text(lines.join("\n"), String::new())],
        Block::List { ordered, items } => items
            .iter()
            .flat_map(|(_, number, t)| match contents_entry(t) {
                Some((title, num, ..)) => vec![text(title, String::new()), Piece { text: num, kind: PieceKind::EntryPage }],
                None => vec![text(plain(t), item_marker(*ordered, *number))],
            })
            .collect(),
        Block::Table { rows, spans, .. } => table_cells(rows, spans).cells.into_iter().filter(|c| !c.text.is_empty()).map(|c| Piece { kind: PieceKind::Cell { row: c.row, at: c.at }, text: c.text }).collect(),
        _ => Vec::new(),
    }
}

/// Copied text, a block at a time, in reading order.
#[derive(Default)]
pub struct Copy {
    out: String,
    /// The last piece's kind and its block (`block`'s call).
    prev: Option<(PieceKind, usize)>,
    blocks: usize,
    pieces: usize,
    first_prefix: usize,
    first_whole: bool,
}

impl Copy {
    /// Adds `block`'s text from `from` (a piece and a byte offset in its text; the block's start
    /// when None) to `to` (its end when None), each clamped to the block. Blocks come in reading
    /// order, each once.
    pub fn block(&mut self, block: &Block, from: Option<(usize, usize)>, to: Option<(usize, usize)>) {
        let id = self.blocks;
        self.blocks += 1;
        let ps = pieces(block);
        let (p0, o0) = from.unwrap_or((0, 0));
        let (p1, o1) = to.unwrap_or((usize::MAX, usize::MAX));
        for (k, p) in ps.into_iter().enumerate().filter(|(k, _)| *k >= p0 && *k <= p1) {
            let a = if k == p0 { floor(&p.text, o0) } else { 0 };
            let b = if k == p1 { floor(&p.text, o1) } else { p.text.len() };
            if a >= b {
                continue;
            }
            self.piece(p.kind, &p.text[a..b], a == 0, a == 0 && b == p.text.len(), id);
        }
    }

    fn piece(&mut self, kind: PieceKind, text: &str, from_start: bool, whole: bool, block: usize) {
        let tabs = |out: &mut String, n: usize| out.extend(std::iter::repeat_n('\t', n));
        if let Some((p, pb)) = &self.prev {
            match (p, &kind) {
                (PieceKind::Cell { row: pr, at: pa }, PieceKind::Cell { row, at }) if *pb == block => {
                    if pr == row {
                        tabs(&mut self.out, at.saturating_sub(*pa).max(1));
                    } else {
                        self.out.push('\n');
                        tabs(&mut self.out, *at);
                    }
                }
                (_, PieceKind::EntryPage) => self.out.push('\t'),
                _ => {
                    let want = if *pb == block { 1 } else { 2 };
                    let have = self.out.bytes().rev().take_while(|&b| b == b'\n').count();
                    self.out.extend(std::iter::repeat_n('\n', want - have.min(want)));
                    if let PieceKind::Cell { at, .. } = kind {
                        tabs(&mut self.out, at);
                    }
                }
            }
        }
        let prefix = match &kind {
            PieceKind::Text { prefix, .. } if from_start => prefix.as_str(),
            _ => "",
        };
        if self.pieces == 0 {
            (self.first_prefix, self.first_whole) = (prefix.len(), whole);
        }
        self.out.push_str(prefix);
        self.out.push_str(text);
        self.pieces += 1;
        self.prev = Some((kind, block));
    }

    pub fn finish(mut self) -> String {
        // Part of one item alone: without its marker.
        if self.pieces == 1 && !self.first_whole {
            self.out.drain(..self.first_prefix);
        }
        self.out
    }
}

fn floor(s: &str, at: usize) -> usize {
    s.floor_char_boundary(at.min(s.len()))
}

/// The whole document's text as copying all of it gives, flowed six pages at a time with `pass`'s
/// measures (as reading mode flows it).
pub fn copy_document(doc: &Document, pass: &Pass, cancel: &CancelToken) -> Result<String> {
    let mut c = Copy::default();
    copy_pages(doc, 0..doc.page_count(), pass, cancel, &mut c)?;
    Ok(c.finish())
}

/// Every block of `pages` into `c`, flowed six at a time.
pub fn copy_pages(doc: &Document, pages: std::ops::Range<usize>, pass: &Pass, cancel: &CancelToken, c: &mut Copy) -> Result<()> {
    let mut at = pages.start;
    while at < pages.end {
        let window: Vec<usize> = (at..(at + 6).min(pages.end)).collect();
        let flow: Flow = crate::flow(doc, &window, pass, cancel)?;
        for fb in &flow.blocks {
            c.block(&fb.block, None, None);
        }
        at += 6;
    }
    Ok(())
}
