//! What copying reading mode's selection gives (the column's `selection_copy`): its texts in
//! reading order, a blank line between paragraphs, a list's items a line each with their markers,
//! and a table's rows a line each with a tab between cells, as many as the columns between them:
//! an empty cell, or one a merged cell covers, still holds its place, as a spreadsheet pastes it
//! (Rune's own join gives one tab between texts side by side, so Table 3's sparse rows slid left).
//! A selectable text's key says what it is (view.rs); one without a key is a paragraph.

use rune::TextSelection;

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

/// A contents entry's title, and its page number beside it.
pub const ENTRY: &str = "t";
pub const ENTRY_PAGE: &str = "n";

#[derive(Clone, Copy, PartialEq)]
enum Kind<'a> {
    /// Newlines it wants before and after it, and what goes before it.
    Text(u8, &'a str),
    EntryPage,
    Cell(&'a str, usize, usize),
}

fn kind(key: Option<&str>) -> Kind<'_> {
    let Some(key) = key else { return Kind::Text(2, "") };
    if let Some(rest) = key.strip_prefix("c|") {
        let mut it = rest.rsplitn(3, '|');
        if let (Some(at), Some(row), Some(table)) = (it.next(), it.next(), it.next())
            && let (Ok(at), Ok(row)) = (at.parse(), row.parse())
        {
            return Kind::Cell(table, row, at);
        }
    }
    match key {
        ENTRY => Kind::Text(1, ""),
        ENTRY_PAGE => Kind::EntryPage,
        _ => match key.split_once('|') {
            Some(("li", prefix)) => Kind::Text(1, prefix),
            Some(("fn", prefix)) => Kind::Text(2, prefix),
            _ => Kind::Text(2, ""),
        },
    }
}

fn breaks(k: Kind) -> usize {
    match k {
        Kind::Text(n, _) => n as usize,
        Kind::EntryPage | Kind::Cell(..) => 1,
    }
}

pub fn join(sel: &TextSelection) -> Option<String> {
    let mut out = String::new();
    let mut prev: Option<Kind> = None;
    let (mut pieces, mut first_prefix, mut first_whole) = (0, 0, false);
    let tabs = |out: &mut String, n: usize| out.extend(std::iter::repeat_n('\t', n));
    for t in sel.texts().iter().filter(|t| t.is_selected()) {
        let k = kind(t.key());
        if let Some(p) = prev {
            match (p, k) {
                (Kind::Cell(pt, pr, pa), Kind::Cell(table, row, at)) if pt == table => {
                    if pr == row {
                        tabs(&mut out, at.saturating_sub(pa).max(1));
                    } else {
                        out.push('\n');
                        tabs(&mut out, at);
                    }
                }
                (_, Kind::EntryPage) => out.push('\t'),
                _ => {
                    let have = out.bytes().rev().take_while(|&b| b == b'\n').count();
                    out.extend(std::iter::repeat_n('\n', breaks(p).max(breaks(k)).saturating_sub(have)));
                    if let Kind::Cell(_, _, at) = k {
                        tabs(&mut out, at);
                    }
                }
            }
        }
        let prefix = match k {
            Kind::Text(_, prefix) if t.range().start == 0 => prefix,
            _ => "",
        };
        if pieces == 0 {
            (first_prefix, first_whole) = (prefix.len(), t.is_whole());
        }
        out.push_str(prefix);
        out.push_str(t.text());
        pieces += 1;
        prev = Some(k);
    }
    // A part of one item alone, without its marker.
    if pieces == 1 && !first_whole {
        out.drain(..first_prefix);
    }
    (!out.is_empty()).then_some(out)
}
