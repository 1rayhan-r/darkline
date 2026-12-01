//! A text table's columns for the reading column: its cells as the core sets them
//! (`reader_export::table_cells`: merged cells over their columns and rows, the cells they cover
//! and the columns that hold nothing left out, as on iOS and Android), each kept column's least
//! width and its share of the rest.

use reader_export::{CellSpan, TableCell};

#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    /// The source columns kept, in order.
    pub kept: Vec<usize>,
    /// Each kept column's least width (its longest word, a merged cell's shared out) and its
    /// share of what's left (its longest single cell, in characters, 4 to 40).
    pub least: Vec<f32>,
    pub share: Vec<f32>,
    pub cells: Vec<TableCell>,
}

/// `rows` with `spans`; `least` is the least width a cell's words need.
pub fn lay(rows: &[Vec<String>], spans: &[CellSpan], least: &dyn Fn(&str) -> f32) -> Grid {
    let t = reader_export::table_cells(rows, spans);
    let mut least_w = vec![28.0f32; t.kept.len()];
    let mut share = vec![4.0f32; t.kept.len()];
    for c in t.cells.iter().filter(|c| c.cols == 1) {
        least_w[c.at] = least_w[c.at].max(least(&c.text));
        share[c.at] = share[c.at].max(c.text.chars().count().min(40) as f32);
    }
    // A merged cell's columns together hold its longest word.
    for c in t.cells.iter().filter(|c| c.cols > 1) {
        let cols = c.at..c.at + c.cols;
        let short = least(&c.text) - least_w[cols.clone()].iter().sum::<f32>();
        if short > 0.0 {
            least_w[cols].iter_mut().for_each(|x| *x += short / c.cols as f32);
        }
    }
    Grid { kept: t.kept, least: least_w, share, cells: t.cells }
}
