//! What copying reading mode's selection gives (the column's `selection_copy`): its texts in
//! reading order, a blank line between paragraphs, a list's items a line each with their markers,
//! and a table's rows a line each with a tab between cells, as many as the columns between them:
//! an empty cell, or one a merged cell covers, still holds its place, as a spreadsheet pastes it
//! (Rune's own join gives one tab between texts side by side, so Table 3's sparse rows slid left).
//! A selectable text's key says what it is (view.rs); one without a key is a paragraph.
//!
//! Cmd+A selects the loaded windows only; its copy is the whole document's (`document`, on a
//! worker from the flow, by the same rules).

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};

use reader_core::CancelToken;
use reader_export::{Block, Flow, Pass, TableMethod};
use rune::{TextSelection, Tx};

use crate::app::App;

/// A table cell: its table (the block's row key), row and first column.
pub fn cell_key(table: &str, row: usize, at: usize) -> String {
    format!("c|{table}|{row}|{at}")
}

/// A list item, `prefix` ("- ", "1. ") put back before it when it's copied from its start.
pub fn item_key(prefix: &str) -> String {
    format!("li|{prefix}")
}

/// A footnote, its mark put back before it.
pub fn note_key(prefix: &str) -> String {
    format!("fn|{prefix}")
}

/// A list item's marker as copied.
pub fn item_prefix(ordered: bool, number: Option<u32>) -> String {
    match (ordered, number) {
        (true, Some(m)) => format!("{m}. "),
        _ => "- ".to_string(),
    }
}

/// A contents entry's title, and its page number beside it.
pub const ENTRY: &str = "t";
pub const ENTRY_PAGE: &str = "n";

#[derive(Clone, PartialEq)]
enum Kind {
    /// Newlines it wants before and after it, and what goes before it.
    Text(u8, String),
    EntryPage,
    Cell(String, usize, usize),
}

fn kind(key: Option<&str>) -> Kind {
    let Some(key) = key else { return Kind::Text(2, String::new()) };
    if let Some(rest) = key.strip_prefix("c|") {
        let mut it = rest.rsplitn(3, '|');
        if let (Some(at), Some(row), Some(table)) = (it.next(), it.next(), it.next())
            && let (Ok(at), Ok(row)) = (at.parse(), row.parse())
        {
            return Kind::Cell(table.to_string(), row, at);
        }
    }
    match key {
        ENTRY => Kind::Text(1, String::new()),
        ENTRY_PAGE => Kind::EntryPage,
        _ => match key.split_once('|') {
            Some(("li", prefix)) => Kind::Text(1, prefix.to_string()),
            Some(("fn", prefix)) => Kind::Text(2, prefix.to_string()),
            _ => Kind::Text(2, String::new()),
        },
    }
}

fn breaks(k: &Kind) -> usize {
    match k {
        Kind::Text(n, _) => *n as usize,
        Kind::EntryPage | Kind::Cell(..) => 1,
    }
}

/// Copied text, a piece at a time.
#[derive(Default)]
struct Join {
    out: String,
    prev: Option<Kind>,
    pieces: usize,
    first_prefix: usize,
    first_whole: bool,
}

impl Join {
    /// Adds `text` of kind `k`: taken `from_start` (its prefix before it), `whole`.
    fn push(&mut self, k: Kind, text: &str, from_start: bool, whole: bool) {
        let tabs = |out: &mut String, n: usize| out.extend(std::iter::repeat_n('\t', n));
        if let Some(p) = &self.prev {
            match (p, &k) {
                (Kind::Cell(pt, pr, pa), Kind::Cell(table, row, at)) if pt == table => {
                    if pr == row {
                        tabs(&mut self.out, at.saturating_sub(*pa).max(1));
                    } else {
                        self.out.push('\n');
                        tabs(&mut self.out, *at);
                    }
                }
                (_, Kind::EntryPage) => self.out.push('\t'),
                _ => {
                    let have = self.out.bytes().rev().take_while(|&b| b == b'\n').count();
                    self.out.extend(std::iter::repeat_n('\n', breaks(p).max(breaks(&k)).saturating_sub(have)));
                    if let Kind::Cell(_, _, at) = k {
                        tabs(&mut self.out, at);
                    }
                }
            }
        }
        let prefix = match &k {
            Kind::Text(_, prefix) if from_start => prefix.as_str(),
            _ => "",
        };
        if self.pieces == 0 {
            (self.first_prefix, self.first_whole) = (prefix.len(), whole);
        }
        self.out.push_str(prefix);
        self.out.push_str(text);
        self.pieces += 1;
        self.prev = Some(k);
    }

    fn finish(mut self) -> Option<String> {
        // A part of one item alone, without its marker.
        if self.pieces == 1 && !self.first_whole {
            self.out.drain(..self.first_prefix);
        }
        (!self.out.is_empty()).then_some(self.out)
    }
}

pub fn join(sel: &TextSelection) -> Option<String> {
    let mut j = Join::default();
    for t in sel.texts().iter().filter(|t| t.is_selected()) {
        j.push(kind(t.key()), t.text(), t.range().start == 0, t.is_whole());
    }
    j.finish()
}

/// All of a selection's texts whole: Cmd+A's (a drag or Shift-click since takes less).
pub fn is_all(sel: &TextSelection) -> bool {
    sel.texts().iter().any(|t| t.is_selected()) && sel.texts().iter().all(|t| t.is_empty() || t.is_whole())
}

/// The whole document's text as `join` copies all of the column: `windows` the flow's, in order
/// with their numbers (row keys `r{w}.{i}`), `flipped` the tables shown the other way. What the
/// column draws as pictures (figures, a table shown as its page) has no text to copy.
pub fn document(windows: impl Iterator<Item = (usize, Flow)>, flipped: &HashSet<String>) -> String {
    let mut j = Join::default();
    let para = |j: &mut Join, prefix: String, text: &str| j.push(Kind::Text(2, prefix), text, true, true);
    for (w, flow) in windows {
        for (i, fb) in flow.blocks.iter().enumerate() {
            let key = format!("r{w}.{i}");
            match &fb.block {
                Block::Title(t) | Block::Para(t) | Block::Caption(t) | Block::Heading { text: t, .. } => para(&mut j, String::new(), &reader_export::plain(t)),
                Block::Footnote { mark, text, .. } => para(&mut j, format!("{mark} "), &reader_export::plain(text)),
                Block::Code(lines) => para(&mut j, String::new(), &lines.join("\n")),
                Block::List { ordered, items } => {
                    for (_, number, t) in items {
                        if let Some((title, num, ..)) = super::view::contents_entry(t) {
                            j.push(Kind::Text(1, String::new()), &title, true, true);
                            j.push(Kind::EntryPage, &num, true, true);
                        } else {
                            j.push(Kind::Text(1, item_prefix(*ordered, *number)), &reader_export::plain(t), true, true);
                        }
                    }
                }
                Block::Table { rows, method, spans, .. } => {
                    let ruled = matches!(method, TableMethod::Lattice | TableMethod::Hybrid);
                    if ruled == flipped.contains(&key) && fb.region.is_some() {
                        continue;
                    }
                    for c in super::grid::lay(rows, spans, &|_| 0.0).cells.iter().filter(|c| !c.text.is_empty()) {
                        j.push(Kind::Cell(key.clone(), c.row, c.at), &c.text, true, true);
                    }
                }
                _ => {}
            }
        }
    }
    j.finish().unwrap_or_default()
}


/// Cmd+A over the column, and the whole document's text for its copy.
#[derive(Default)]
pub struct All {
    /// Cmd+A selected all of the column, and nothing has cleared it since.
    pub on: bool,
    /// A copy of it asked for the whole document's text (the column's copy handler sets it).
    pub wanted: Arc<AtomicBool>,
    /// That text, once built: kept until the document, or the way a table shows, changes.
    pub text: Option<Arc<str>>,
    building: Option<(Receiver<Option<String>>, CancelToken)>,
}

impl All {
    pub fn cancel(&self) {
        if let Some((_, c)) = &self.building {
            c.cancel();
        }
    }
}

/// Every frame: a copy of all asked for, its text built on a worker from the flow (the windows
/// already flowed as they are, the rest flowed a window at a time), then put on the clipboard.
pub(super) fn poll(s: &mut App, tx: &mut Tx) {
    let Some(tab) = s.tab_mut() else { return };
    let doc = tab.doc.clone();
    let r = &mut tab.reading;
    if let Some((rx, _)) = &r.all.building
        && let Ok(text) = rx.try_recv()
    {
        r.all.building = None;
        if let Some(text) = text {
            let text: Arc<str> = text.into();
            if r.all.on {
                tx.copy(text.to_string());
            }
            r.all.text = Some(text);
        }
    }
    if !r.all.wanted.swap(false, Ordering::Relaxed) || r.all.text.is_some() || r.all.building.is_some() {
        return;
    }
    let Some(doc) = doc else { return };
    let cached: Vec<(usize, Option<Flow>)> = (0..super::windows(&doc)).map(|w| (w, r.flowed.get(&w).cloned())).collect();
    let (pass, flipped, cancel, (send, rx)) = (r.pass.clone(), r.flipped.clone(), CancelToken::new(), channel());
    r.all.building = Some((rx, cancel.clone()));
    let _ = std::thread::Builder::new().name("reading-copy".into()).spawn(move || {
        let pass = match pass.map_or_else(|| Pass::sample(&doc, &cancel).map(Arc::new), Ok) {
            Ok(p) => p,
            Err(_) => {
                let _ = send.send(None);
                return crate::ocr::wake();
            }
        };
        let failed = std::cell::Cell::new(false);
        let windows = cached.into_iter().map_while(|(w, f)| {
            let f = f.map(Ok).unwrap_or_else(|| {
                let pages: Vec<usize> = (w * super::WINDOW..((w + 1) * super::WINDOW).min(doc.page_count())).collect();
                reader_export::flow(&doc, &pages, &pass, &cancel)
            });
            f.inspect_err(|_| failed.set(true)).ok().map(|f| (w, f))
        });
        let text = document(windows, &flipped);
        if !cancel.is_cancelled() {
            let _ = send.send((!failed.get()).then_some(text));
            crate::ocr::wake();
        }
    });
}
