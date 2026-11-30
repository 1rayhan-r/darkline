//! A text table set out for the reading column: its merged cells (the flow's `merged`, as Word
//! and Excel export them) across their columns and rows, the cells they cover not drawn, and the
//! columns that hold nothing left out, as iOS sets them (`ios-reading-tables`).

use reader_export::CellSpan;

/// One cell of a row as drawn: over kept columns `at..at + cols`.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub at: usize,
    pub cols: usize,
    /// Its words; empty where a cell merged from a row above goes on (its place kept).
    pub text: String,
    /// A rule under it: not inside a cell merged down over the next row.
    pub rule: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    /// The source columns kept, in order.
    pub kept: Vec<usize>,
    /// Each kept column's least width (its longest word, a merged cell's shared out) and its
    /// share of what's left (its longest single cell, in characters, 4 to 40).
    pub least: Vec<f32>,
    pub share: Vec<f32>,
    pub rows: Vec<Vec<Cell>>,
}

/// `rows` with `spans`; `least` is the least width a cell's words need.
pub fn lay(rows: &[Vec<String>], spans: &[CellSpan], least: &dyn Fn(&str) -> f32) -> Grid {
    let n = rows.len();
    let m = rows.iter().map(Vec::len).max().unwrap_or(0).max(spans.iter().filter(|s| s.row < n).map(|s| s.col + 1).max().unwrap_or(0));
    let text = |r: usize, c: usize| rows.get(r).and_then(|x| x.get(c)).map_or("", |t| t.trim());
    // Each merged cell by its top left (clipped to the table; one overlapping another left out),
    // and which merged cell covers each other cell.
    let mut top: Vec<Option<(usize, usize)>> = vec![None; n * m];
    let mut under: Vec<Option<(usize, usize)>> = vec![None; n * m];
    for s in spans.iter().filter(|s| s.row < n && s.col < m) {
        let (h, w) = (s.rows.max(1).min(n - s.row), s.cols.max(1).min(m - s.col));
        let cells = || (s.row..s.row + h).flat_map(move |r| (s.col..s.col + w).map(move |c| r * m + c));
        if (h, w) == (1, 1) || cells().any(|k| top[k].is_some() || under[k].is_some()) {
            continue;
        }
        top[s.row * m + s.col] = Some((h, w));
        for k in cells().skip(1) {
            under[k] = Some((s.row, s.col));
        }
    }
    let kept: Vec<usize> = (0..m).filter(|&c| (0..n).any(|r| under[r * m + c].is_none() && !text(r, c).is_empty())).collect();
    let at = |c: usize| kept.iter().position(|&k| k >= c).unwrap_or(kept.len());
    let span = |c: usize, w: usize| (at(c), at(c + w) - at(c));
    let mut least_w = vec![28.0f32; kept.len()];
    let mut share = vec![4.0f32; kept.len()];
    for r in 0..n {
        for (k, &c) in kept.iter().enumerate() {
            if under[r * m + c].is_none() && top[r * m + c].is_none_or(|(_, w)| w == 1) {
                least_w[k] = least_w[k].max(least(text(r, c)));
                share[k] = share[k].max(text(r, c).chars().count().min(40) as f32);
            }
        }
    }
    // A merged cell's columns together hold its longest word.
    for r in 0..n {
        for c in 0..m {
            let Some((_, w)) = top[r * m + c].filter(|&(_, w)| w > 1) else { continue };
            let (a, k) = span(c, w);
            let short = least(text(r, c)) - least_w[a..a + k].iter().sum::<f32>();
            if k > 0 && short > 0.0 {
                least_w[a..a + k].iter_mut().for_each(|x| *x += short / k as f32);
            }
        }
    }
    let mut out = Vec::with_capacity(n);
    for r in 0..n {
        let mut line = Vec::new();
        for c in 0..m {
            let (h, w, words) = match (under[r * m + c], top[r * m + c]) {
                // Under a cell merged from a row above, at its first column: its place, empty.
                (Some((r0, c0)), _) if r0 < r && c0 == c => {
                    let (h, w) = top[r0 * m + c0].expect("merged");
                    (h - (r - r0), w, "")
                }
                (Some(_), _) => continue,
                (None, Some((h, w))) => (h, w, text(r, c)),
                (None, None) => (1, 1, text(r, c)),
            };
            let (a, k) = span(c, w);
            if k > 0 {
                line.push(Cell { at: a, cols: k, text: words.to_string(), rule: h == 1 });
            }
        }
        out.push(line);
    }
    Grid { kept, least: least_w, share, rows: out }
}
