//! Tables: ruled (lattice) from the page's ruling lines, horizontal rules only (booktabs:
//! hybrid), and borderless (stream) from text alignment.

use crate::model::TableMethod;
use crate::Tables;
use reader_core::{Rect, TextPage};

/// A table found on a page.
pub(crate) struct Found {
    pub bbox: Rect,
    pub rows: Vec<Vec<String>>,
    pub header_rows: usize,
    pub method: TableMethod,
    /// The stream order of its first line, when it was read from lines.
    pub order: Option<usize>,
}

/// A word of the page: its box and text.
struct Word {
    bbox: Rect,
    text: String,
    line: usize,
}

fn words(tp: &TextPage) -> Vec<Word> {
    let mut out = Vec::with_capacity(tp.words.len());
    for (li, l) in tp.lines.iter().enumerate() {
        // Text set vertically (a margin stamp) is in no table.
        if tp.chars.get(l.chars.start).is_some_and(|c| c.quad.direction().y.abs() > 0.7) {
            continue;
        }
        for w in &tp.words[l.words.clone()] {
            let text: String = tp.chars[w.chars.clone()].iter().filter(|c| !c.synthetic).map(|c| c.c).collect();
            if !text.trim().is_empty() {
                out.push(Word { bbox: w.bbox, text, line: li });
            }
        }
    }
    out
}

fn median(mut v: Vec<f32>) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}

/// Words in reading order (rows by baseline, then left to right) as one string; a word broken
/// by a hyphen at a line's end is joined.
fn cell_text(ws: &mut [&Word]) -> String {
    let ws = crate::page::in_rows(ws.to_vec(), |w| w.bbox);
    let mut s = String::new();
    let mut prev: Option<&Word> = None;
    for w in ws {
        if let Some(p) = prev {
            let new_line = w.line != p.line && w.bbox.y0 > p.bbox.y0 + 0.5 * p.bbox.height();
            let hyphen = s.ends_with('-') && s.chars().rev().nth(1).is_some_and(|c| c.is_alphabetic()) && w.text.chars().next().is_some_and(|c| c.is_lowercase());
            if new_line && hyphen {
                s.pop();
            } else {
                s.push(' ');
            }
        }
        s.push_str(&w.text);
        prev = Some(w);
    }
    s
}

/// A horizontal (`y`, `a`..`b` along x) or vertical (`x`, `a`..`b` along y) rule.
#[derive(Clone, Copy, Debug)]
struct Seg {
    at: f32,
    a: f32,
    b: f32,
}

/// Rules along one axis merged: the same line drawn in pieces (or twice) becomes one.
fn merge(mut segs: Vec<Seg>) -> Vec<Seg> {
    segs.sort_by(|p, q| p.at.total_cmp(&q.at).then(p.a.total_cmp(&q.a)));
    let mut out: Vec<Seg> = Vec::new();
    for s in segs {
        if let Some(m) = out.iter_mut().rev().take(8).find(|m| (m.at - s.at).abs() <= 2.0 && s.a <= m.b + 3.0 && s.b >= m.a - 3.0) {
            m.a = m.a.min(s.a);
            m.b = m.b.max(s.b);
            continue;
        }
        out.push(s);
    }
    out
}

/// Values within `tol` of each other as one, sorted.
fn cluster(mut v: Vec<f32>, tol: f32) -> Vec<f32> {
    v.sort_by(f32::total_cmp);
    let mut out: Vec<(f32, usize)> = Vec::new();
    for x in v {
        match out.last_mut() {
            Some((c, n)) if x - *c / *n as f32 <= tol => {
                *c += x;
                *n += 1;
            }
            _ => out.push((x, 1)),
        }
    }
    out.into_iter().map(|(c, n)| c / n as f32).collect()
}

fn find_root(p: &mut [usize], i: usize) -> usize {
    let mut i = i;
    while p[i] != i {
        p[i] = p[p[i]];
        i = p[i];
    }
    i
}

/// Ruled tables: cells are the grid of the rules' positions, merged where an inner rule is
/// missing.
fn lattice(hs: &[Seg], vs: &[Seg], words: &[Word], used: &mut [bool], out: &mut Vec<Found>) -> Vec<bool> {
    let n = hs.len() + vs.len();
    let mut parent: Vec<usize> = (0..n).collect();
    for (i, h) in hs.iter().enumerate() {
        for (j, v) in vs.iter().enumerate() {
            if v.at >= h.a - 3.0 && v.at <= h.b + 3.0 && h.at >= v.a - 3.0 && h.at <= v.b + 3.0 {
                let (a, b) = (find_root(&mut parent, i), find_root(&mut parent, hs.len() + j));
                parent[a] = b;
            }
        }
    }
    let mut h_used = vec![false; hs.len()];
    let mut comps: std::collections::HashMap<usize, (Vec<usize>, Vec<usize>)> = Default::default();
    for i in 0..n {
        let r = find_root(&mut parent, i);
        let e = comps.entry(r).or_default();
        if i < hs.len() { e.0.push(i) } else { e.1.push(i - hs.len()) }
    }
    // In a fixed order: which table takes a word must not depend on a hash.
    let mut comps: Vec<(Vec<usize>, Vec<usize>)> = comps.into_values().collect();
    comps.sort_by_key(|(h, v)| (h.first().copied().unwrap_or(usize::MAX), v.first().copied().unwrap_or(usize::MAX)));
    for (hi, vi) in comps {
        if hi.len() < 2 || vi.len() < 2 {
            continue;
        }
        let ys = cluster(hi.iter().map(|&i| hs[i].at).collect(), 3.0);
        let xs = cluster(vi.iter().map(|&i| vs[i].at).collect(), 3.0);
        if ys.len() < 2 || xs.len() < 3 {
            continue;
        }
        let bbox = Rect::new(xs[0], ys[0], *xs.last().unwrap(), *ys.last().unwrap());
        let (nr, nc) = (ys.len() - 1, xs.len() - 1);
        // Is the boundary at column `c` (rows) / row `r` (columns) drawn for this cell?
        let v_drawn = |c: usize, r: usize| {
            let (y0, y1) = (ys[r], ys[r + 1]);
            vi.iter().any(|&i| (vs[i].at - xs[c]).abs() <= 3.0 && vs[i].b.min(y1) - vs[i].a.max(y0) >= 0.5 * (y1 - y0))
        };
        let h_drawn = |r: usize, c: usize| {
            let (x0, x1) = (xs[c], xs[c + 1]);
            hi.iter().any(|&i| (hs[i].at - ys[r]).abs() <= 3.0 && hs[i].b.min(x1) - hs[i].a.max(x0) >= 0.5 * (x1 - x0))
        };
        // Each grid cell's anchor: itself, or the cell it is merged into (left, then up).
        let mut anchor: Vec<Vec<(usize, usize)>> = vec![vec![(0, 0); nc]; nr];
        for r in 0..nr {
            for c in 0..nc {
                anchor[r][c] = if c > 0 && !v_drawn(c, r) {
                    anchor[r][c - 1]
                } else if r > 0 && !h_drawn(r, c) {
                    anchor[r - 1][c]
                } else {
                    (r, c)
                };
            }
        }
        let mut cells: Vec<Vec<Vec<&Word>>> = vec![vec![Vec::new(); nc]; nr];
        let mut any = 0;
        for (wi, w) in words.iter().enumerate() {
            let c = w.bbox.center();
            if used[wi] || !bbox.contains(c) {
                continue;
            }
            let (Some(r), Some(k)) = (ys.windows(2).position(|p| c.y >= p[0] && c.y < p[1]), xs.windows(2).position(|p| c.x >= p[0] && c.x < p[1])) else { continue };
            let (ar, ac) = anchor[r][k];
            cells[ar][ac].push(w);
            used[wi] = true;
            any += 1;
        }
        if any < 2 {
            continue;
        }
        let mut rows: Vec<Vec<String>> = cells.into_iter().map(|row| row.into_iter().map(|mut ws| cell_text(&mut ws)).collect()).collect();
        // Rows and columns with nothing in them were drawn for spacing.
        rows.retain(|r| r.iter().any(|c| !c.is_empty()));
        let keep: Vec<usize> = (0..nc).filter(|&c| rows.iter().any(|r| !r[c].is_empty())).collect();
        let rows: Vec<Vec<String>> = rows.into_iter().map(|r| keep.iter().map(|&c| r[c].clone()).collect()).collect();
        if rows.len() < 2 || keep.len() < 2 {
            continue;
        }
        for &i in &hi {
            h_used[i] = true;
        }
        out.push(Found { bbox, rows, header_rows: 1, method: TableMethod::Lattice, order: None });
    }
    h_used
}

/// Columns of the words in `rows` (each a row's words): the gutters no row's words cover
/// (but for a few spanning cells, as in a header).
fn columns(rows: &[Vec<&Word>], size: f32) -> Vec<(f32, f32)> {
    let x0 = rows.iter().flatten().map(|w| w.bbox.x0).fold(f32::MAX, f32::min);
    let x1 = rows.iter().flatten().map(|w| w.bbox.x1).fold(f32::MIN, f32::max);
    if x1 <= x0 {
        return Vec::new();
    }
    let step = 0.5;
    let n = ((x1 - x0) / step).ceil() as usize + 1;
    let mut cover = vec![0usize; n];
    for row in rows {
        let mut mark = vec![false; n];
        for w in row {
            let (a, b) = (((w.bbox.x0 - x0) / step) as usize, (((w.bbox.x1 - x0) / step) as usize).min(n - 1));
            for m in &mut mark[a..=b] {
                *m = true;
            }
        }
        for (c, m) in cover.iter_mut().zip(mark) {
            *c += m as usize;
        }
    }
    let allowed = rows.len() / 5;
    let min_gap = (0.6 * size / step) as usize;
    let mut cols = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < n {
        if cover[i] <= allowed {
            let s = i;
            while i < n && cover[i] <= allowed {
                i += 1;
            }
            if i - s >= min_gap.max(2) && s > 0 && i < n {
                cols.push((x0 + start as f32 * step, x0 + s as f32 * step));
                start = i;
            }
        } else {
            i += 1;
        }
    }
    cols.push((x0 + start as f32 * step, x1));
    cols
}

/// Words into rows by their lines' vertical overlap, top to bottom.
fn rows_of(ws: Vec<&Word>) -> Vec<Vec<&Word>> {
    let mut ws = ws;
    ws.sort_by(|a, b| a.bbox.y0.total_cmp(&b.bbox.y0));
    let mut rows: Vec<(Rect, Vec<&Word>)> = Vec::new();
    for w in ws {
        if let Some((r, m)) = rows.last_mut()
            && w.bbox.y1.min(r.y1) - w.bbox.y0.max(r.y0) > 0.4 * w.bbox.height().min(r.height())
        {
            *r = r.union(&w.bbox);
            m.push(w);
            continue;
        }
        rows.push((w.bbox, vec![w]));
    }
    rows.into_iter().map(|(_, m)| m).collect()
}

/// A grid from rows of words and columns; a header row's phrase spanning several columns goes
/// in each (so "BLEU" heads both of its columns).
fn grid(rows: &[Vec<&Word>], cols: &[(f32, f32)], header_rows: usize) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    for (ri, row) in rows.iter().enumerate() {
        let mut cells: Vec<Vec<&Word>> = vec![Vec::new(); cols.len()];
        if ri < header_rows {
            // Phrases: words closer than a space and a half.
            let mut sorted = row.clone();
            sorted.sort_by(|a, b| a.bbox.x0.total_cmp(&b.bbox.x0));
            let mut phrases: Vec<Vec<&Word>> = Vec::new();
            for w in sorted {
                match phrases.last_mut() {
                    Some(p) if w.bbox.x0 - p.last().unwrap().bbox.x1 < 0.5 * w.bbox.height() => p.push(w),
                    _ => phrases.push(vec![w]),
                }
            }
            for p in phrases {
                let (a, b) = (p[0].bbox.x0, p.last().unwrap().bbox.x1);
                let hit: Vec<usize> = (0..cols.len()).filter(|&c| b.min(cols[c].1) - a.max(cols[c].0) > 0.0).collect();
                let hit = if hit.is_empty() { vec![col_of(cols, (a + b) / 2.0)] } else { hit };
                for c in hit {
                    cells[c].extend(p.iter().copied());
                }
            }
        } else {
            for w in row {
                cells[col_of(cols, w.bbox.center().x)].push(w);
            }
        }
        out.push(cells.into_iter().map(|mut ws| cell_text(&mut ws)).collect());
    }
    out
}

/// The column holding `x`, else the nearest.
fn col_of(cols: &[(f32, f32)], x: f32) -> usize {
    let dist = |c: &(f32, f32)| if x < c.0 { c.0 - x } else if x > c.1 { x - c.1 } else { 0.0 };
    (0..cols.len()).min_by(|&a, &b| dist(&cols[a]).total_cmp(&dist(&cols[b]))).unwrap_or(0)
}

/// Header rows written as one (GFM has one): each column's texts joined.
fn one_header(mut rows: Vec<Vec<String>>, header_rows: usize) -> Vec<Vec<String>> {
    if header_rows <= 1 || rows.len() <= header_rows {
        return rows;
    }
    let head: Vec<Vec<String>> = rows.drain(..header_rows).collect();
    let n = head[0].len();
    let joined: Vec<String> = (0..n)
        .map(|c| {
            let mut parts: Vec<&str> = Vec::new();
            for r in &head {
                let t = r[c].as_str();
                if !t.is_empty() && parts.last() != Some(&t) {
                    parts.push(t);
                }
            }
            parts.join(" ")
        })
        .collect();
    rows.insert(0, joined);
    rows
}

/// Tables between horizontal rules of one width (booktabs' top, middle and bottom rules).
fn hybrid(hs: &[Seg], h_used: &[bool], words: &[Word], code: &[bool], used: &mut [bool], out: &mut Vec<Found>) {
    let mut free: Vec<Seg> = hs.iter().zip(h_used).filter(|(s, u)| !**u && s.b - s.a >= 60.0).map(|(s, _)| *s).collect();
    free.sort_by(|a, b| a.at.total_cmp(&b.at));
    let mut taken = vec![false; free.len()];
    for i in 0..free.len() {
        if taken[i] {
            continue;
        }
        let s = free[i];
        let set: Vec<usize> = (i..free.len()).filter(|&j| !taken[j] && (free[j].a - s.a).abs() <= 6.0 && (free[j].b - s.b).abs() <= 6.0).collect();
        // Consecutive rules with words between them, not too far apart.
        let mut run = vec![set[0]];
        for &j in &set[1..] {
            let (top, bottom) = (free[*run.last().unwrap()].at, free[j].at);
            let between = words.iter().enumerate().filter(|(k, w)| !used[*k] && w.bbox.center().y > top && w.bbox.center().y < bottom && w.bbox.center().x > s.a - 2.0 && w.bbox.center().x < s.b + 2.0).count();
            if between == 0 || bottom - top > 500.0 {
                break;
            }
            run.push(j);
        }
        if run.len() < 2 {
            continue;
        }
        let (top, bottom) = (free[run[0]].at, free[*run.last().unwrap()].at);
        let region = Rect::new(s.a - 2.0, top, s.b + 2.0, bottom);
        let mut mine: Vec<usize> = (0..words.len()).filter(|&k| !used[k] && region.contains(words[k].bbox.center())).collect();
        // A code panel's borders: what's between them is code.
        if mine.iter().filter(|&&k| code.get(words[k].line).copied().unwrap_or(false)).count() * 2 >= mine.len() {
            continue;
        }
        let ws: Vec<&Word> = mine.iter().map(|&k| &words[k]).collect();
        let size = median(ws.iter().map(|w| w.bbox.height()).collect());
        let mut rows = rows_of(ws);
        // A caption under the top rule ("TABLE 3.1 White-space characters"): not a row, but the
        // table's caption, left to the page's lines. Also over a header alone, the rows on the
        // next page (the PDF Reference's TABLE 3.4): the header stays a table of its own.
        let mut region = region;
        let mut captioned = false;
        if rows.len() >= 2 && crate::doc::caption(&cell_text(&mut rows[0].clone())) {
            let cap = rows.remove(0);
            mine.retain(|&k| !cap.iter().any(|w| std::ptr::eq(*w, &words[k])));
            region.y0 = rows[0].iter().map(|w| w.bbox.y0).fold(f32::MAX, f32::min) - 2.0;
            captioned = true;
        }
        // Likewise a figure's caption under a drawing between two rules (the PDF Reference's
        // FIGURE 6.3): the region ends above it.
        if rows.len() >= 2 && crate::doc::caption(&cell_text(&mut rows[rows.len() - 1].clone())) {
            let cap = rows.pop().unwrap();
            mine.retain(|&k| !cap.iter().any(|w| std::ptr::eq(*w, &words[k])));
            region.y1 = cap.iter().map(|w| w.bbox.y0).fold(f32::MAX, f32::min) - 2.0;
            captioned = true;
        }
        if rows.len() < 2 && !captioned {
            continue;
        }
        // The header: the rows above the second rule, when there are three or more.
        let header_rows = if run.len() >= 3 { rows.iter().filter(|r| r[0].bbox.center().y < free[run[1]].at).count().max(1) } else { 1 };
        let body: Vec<Vec<&Word>> = rows[header_rows.min(rows.len())..].to_vec();
        let cols = columns(if body.len() >= 2 { &body } else { &rows }, size);
        if cols.len() < 2 {
            continue;
        }
        // Mostly filled rows of short cells: a table, not prose or code between two rules (the
        // borders of panels).
        let grid_rows = grid(&rows, &cols, header_rows);
        let filled = grid_rows.iter().filter(|r| r.iter().filter(|c| !c.is_empty()).count() >= 2).count();
        let short = grid_rows.iter().filter(|r| r.iter().all(|c| c.chars().count() <= 50)).count();
        if filled * 10 < grid_rows.len() * 6 || short * 10 < grid_rows.len() * 7 {
            continue;
        }
        for &j in &run {
            taken[j] = true;
        }
        for k in mine {
            used[k] = true;
        }
        out.push(Found { bbox: region, rows: one_header(grid_rows, header_rows), header_rows: 1, method: TableMethod::Hybrid, order: None });
    }
}

/// Borderless tables: three rows or more that split into short cells at the same places.
fn stream(tp: &TextPage, words: &[Word], used: &mut [bool], out: &mut Vec<Found>) {
    let free: Vec<&Word> = words.iter().enumerate().filter(|(k, _)| !used[*k]).map(|(_, w)| w).collect();
    if free.is_empty() {
        return;
    }
    let size = median(free.iter().map(|w| w.bbox.height()).collect()).max(4.0);
    let gap = size * 1.2;
    let rows = rows_of(free);
    // Cells of a row: words closer than `gap` together.
    let cells_of = |row: &Vec<&Word>| -> Vec<(f32, f32, String)> {
        let mut ws = row.clone();
        ws.sort_by(|a, b| a.bbox.x0.total_cmp(&b.bbox.x0));
        let mut cells: Vec<(f32, f32, String)> = Vec::new();
        for w in ws {
            match cells.last_mut() {
                Some(c) if w.bbox.x0 - c.1 < gap => {
                    c.2.push(' ');
                    c.2.push_str(&w.text);
                    c.1 = w.bbox.x1;
                }
                _ => cells.push((w.bbox.x0, w.bbox.x1, w.text.clone())),
            }
        }
        cells
    };
    let cells: Vec<Vec<(f32, f32, String)>> = rows.iter().map(cells_of).collect();
    let tabular = |c: &Vec<(f32, f32, String)>| c.len() >= 2 && c.iter().map(|x| x.2.chars().count()).sum::<usize>() / c.len() <= 28 && !c.iter().any(|x| x.2.contains("..") || x.2.contains(". ."));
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
            let min_use = (((j - i) as f32 * 0.3).ceil() as usize).max(2);
            let anchors: Vec<f32> = anchors.into_iter().filter(|(_, n)| *n >= min_use).map(|(a, _)| a).collect();
            // Columns of names and addresses (an author block) align too: a table has a column
            // of figures, or every row filled alike.
            let numeric = |s: &str| {
                let t = s.trim();
                !t.is_empty() && t.chars().filter(|c| c.is_ascii_digit()).count() * 2 >= t.chars().filter(|c| !c.is_whitespace()).count()
            };
            let regular = cells[i..j].iter().all(|r| r.len() == anchors.len());
            if anchors.len() >= 2 {
                let mut table = Vec::new();
                for r in &cells[i..j] {
                    let mut row = vec![String::new(); anchors.len()];
                    for (x, _, t) in r {
                        let k = anchors.iter().enumerate().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map(|(k, _)| k).unwrap_or(0);
                        if !row[k].is_empty() {
                            row[k].push(' ');
                        }
                        row[k].push_str(t);
                    }
                    table.push(row);
                }
                let figures = (0..anchors.len()).any(|c| {
                    let filled: Vec<&String> = table.iter().map(|r: &Vec<String>| &r[c]).filter(|s| !s.is_empty()).collect();
                    filled.len() >= 2 && filled.iter().filter(|s| numeric(s)).count() * 2 >= filled.len()
                });
                if !figures && !regular {
                    i = j;
                    continue;
                }
                let mine: Vec<&Word> = rows[i..j].iter().flatten().copied().collect();
                let bbox = mine.iter().fold(Rect::EMPTY, |r, w| r.union(&w.bbox));
                let order = mine.iter().map(|w| w.line).min();
                for w in &mine {
                    if let Some(k) = words.iter().position(|o| std::ptr::eq(o, *w)) {
                        used[k] = true;
                    }
                }
                let _ = tp;
                out.push(Found { bbox, rows: table, header_rows: 1, method: TableMethod::Stream, order });
            }
        }
        i = j;
    }
}

/// The page's tables; `code[line]` marks lines set in a fixed-pitch font (no stream tables).
pub(crate) fn find(tp: &TextPage, rules: &[Rect], mode: Tables, code: &[bool]) -> Vec<Found> {
    let words = words(tp);
    let mut used = vec![false; words.len()];
    let mut out = Vec::new();
    if matches!(mode, Tables::Auto | Tables::Lattice) && !rules.is_empty() {
        let hs = merge(rules.iter().filter(|r| r.width() >= r.height()).map(|r| Seg { at: (r.y0 + r.y1) / 2.0, a: r.x0, b: r.x1 }).collect());
        let vs = merge(rules.iter().filter(|r| r.width() < r.height()).map(|r| Seg { at: (r.x0 + r.x1) / 2.0, a: r.y0, b: r.y1 }).collect());
        let h_used = lattice(&hs, &vs, &words, &mut used, &mut out);
        hybrid(&hs, &h_used, &words, code, &mut used, &mut out);
    }
    if matches!(mode, Tables::Auto | Tables::Stream) {
        for (k, w) in words.iter().enumerate() {
            if code.get(w.line).copied().unwrap_or(false) {
                used[k] = true;
            }
        }
        stream(tp, &words, &mut used, &mut out);
    }
    out
}
