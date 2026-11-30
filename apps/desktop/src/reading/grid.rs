//! A text table set out for the reading column: its merged cells (the flow's `merged`, as Word
//! and Excel export them) across their columns and rows, the cells they cover not drawn, and the
//! columns that hold nothing left out, as iOS sets them (`ios-reading-tables`).

use reader_export::CellSpan;

/// One cell as drawn: over rows `row..row + rows` and kept columns `at..at + cols`.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub row: usize,
    pub rows: usize,
    pub at: usize,
    pub cols: usize,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    /// The source columns kept, in order.
    pub kept: Vec<usize>,
    /// Each kept column's least width (its longest word, a merged cell's shared out) and its
    /// share of what's left (its longest single cell, in characters, 4 to 40).
    pub least: Vec<f32>,
    pub share: Vec<f32>,
    pub cells: Vec<Cell>,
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
    let mut cells = Vec::new();
    for r in 0..n {
        for c in (0..m).filter(|&c| under[r * m + c].is_none()) {
            let (h, w) = top[r * m + c].unwrap_or((1, 1));
            let (a, k) = span(c, w);
            if k > 0 {
                cells.push(Cell { row: r, rows: h, at: a, cols: k, text: text(r, c).to_string() });
            }
        }
    }
    Grid { kept, least: least_w, share, cells }
}
