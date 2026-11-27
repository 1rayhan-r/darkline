//! The text layer of a page: characters with quads in reading order, grouped into words and
//! lines, with hit-testing. Built from the engine's positioned glyphs, or from OCR words.

use crate::backend::RawGlyph;
use crate::geom::{Point, Quad, Rect, Size};
use std::ops::Range;
use unicode_normalization::UnicodeNormalization;

/// Where a page's text came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum TextSource {
    /// The PDF's own text.
    Pdf,
    /// Recognised from the page image.
    Ocr,
    /// PDF text plus OCR words for image regions without text.
    Mixed,
}

/// One character. Synthetic spaces between words have `synthetic` set and a quad spanning
/// the gap, so a selection highlight covers them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextChar {
    pub c: char,
    pub quad: Quad,
    pub size: f32,
    pub synthetic: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextLine {
    /// Characters of the line, in logical order.
    pub chars: Range<usize>,
    pub words: Range<usize>,
    pub bbox: Rect,
    /// The line's base direction is right-to-left.
    pub rtl: bool,
    /// The line ends in a hyphen that splits a word continued on the next line (copy and
    /// search join the halves).
    pub hyphenated: bool,
    /// Recognised by OCR rather than drawn as text.
    pub ocr: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextWord {
    pub chars: Range<usize>,
    pub bbox: Rect,
}

/// A page's text in reading order. Caret positions are indices `0..=chars.len()`: position
/// `i` is before character `i`.
#[derive(Clone, Debug)]
pub struct TextPage {
    pub page: usize,
    pub size: Size,
    pub chars: Vec<TextChar>,
    pub words: Vec<TextWord>,
    pub lines: Vec<TextLine>,
    pub source: TextSource,
}

fn is_rtl(c: char) -> bool {
    matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF)
}

/// Scripts written without spaces between words (Chinese, Japanese). Korean is written with
/// spaces, so Hangul is not one of them.
pub(crate) fn is_cjk(c: char) -> bool {
    let u = c as u32;
    matches!(u, 0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
        && !matches!(u, 0x3130..=0x318F)
}

fn is_strong_ltr(c: char) -> bool {
    c.is_alphabetic() && !is_rtl(c)
}

/// Split a quad along its text direction into `n` equal parts.
fn split_quad(q: &Quad, n: usize) -> Vec<Quad> {
    if n <= 1 {
        return vec![*q];
    }
    let [tl, tr, br, bl] = q.points;
    let lerp = |a: Point, b: Point, t: f32| Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
    (0..n)
        .map(|i| {
            let (t0, t1) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
            Quad { points: [lerp(tl, tr, t0), lerp(tl, tr, t1), lerp(bl, br, t1), lerp(bl, br, t0)] }
        })
        .collect()
}

/// Expand compatibility forms (ligatures, Arabic presentation forms) so copy and search see
/// plain letters.
fn normalize(text: &str) -> Vec<char> {
    let mut out = Vec::with_capacity(text.len());
    for c in text.chars() {
        let u = c as u32;
        if matches!(u, 0xFB00..=0xFB4F | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF | 0xFF00..=0xFFEF) {
            out.extend(c.to_string().nfkc());
        } else if c == '\u{00A0}' {
            out.push(' ');
        } else if !c.is_control() && c != '\u{FEFF}' && c != '\u{200B}' {
            out.push(c);
        }
    }
    out
}

/// A glyph after normalisation, before layout.
#[derive(Clone, Copy)]
struct G {
    c: char,
    quad: Quad,
    size: f32,
    /// Origin along the text direction and across it (baseline), in the line's frame.
    along: f32,
    across: f32,
    end: f32,
}

fn project(q: &Quad, dir: Point) -> (f32, f32, f32) {
    let o = q.points[3]; // bottom-left: origin at the descent
    let e = q.points[2];
    let along = o.x * dir.x + o.y * dir.y;
    let end = e.x * dir.x + e.y * dir.y;
    let across = -o.x * dir.y + o.y * dir.x;
    (along, across, end)
}

impl TextPage {
    pub fn empty(page: usize, size: Size) -> Self {
        Self { page, size, chars: Vec::new(), words: Vec::new(), lines: Vec::new(), source: TextSource::Pdf }
    }

    /// Lay out glyphs (in content-stream order) into lines and words in reading order.
    pub fn from_glyphs(page: usize, size: Size, glyphs: &[RawGlyph]) -> Self {
        // 1. Normalise and split multi-character glyphs; keep whitespace as break hints.
        let mut runs: Vec<Vec<G>> = Vec::new();
        let mut cur: Vec<G> = Vec::new();
        let mut cur_dir = Point::new(1.0, 0.0);
        let mut last: Option<G> = None;
        for g in glyphs {
            let chars = normalize(&g.text);
            if chars.is_empty() {
                continue;
            }
            let dir = g.quad.direction();
            // The first glyph sets the direction: on a rotated page text runs down or up the
            // page, and starting from left-to-right split its first glyph off.
            if last.is_none() {
                cur_dir = dir;
            }
            let mut parts = split_quad(&g.quad, chars.len());
            // A right-to-left ligature's characters run from its right edge.
            if chars.len() > 1 && is_rtl(chars[0]) {
                parts.reverse();
            }
            for (c, q) in chars.into_iter().zip(parts) {
                let (along, across, end) = project(&q, cur_dir);
                let size = g.size.max(0.1);
                let ng = G { c, quad: q, size, along, across, end };
                let breaks = match last {
                    None => false,
                    Some(p) => {
                        let same_dir = (dir.x * cur_dir.x + dir.y * cur_dir.y) > 0.95;
                        let tol = 0.45 * p.size.max(size);
                        let gap = along - p.end;
                        let backwards_ok = is_rtl(c) || is_rtl(p.c) || c.is_whitespace() || p.c.is_whitespace();
                        !same_dir
                            || (across - p.across).abs() > tol
                            || gap > 4.0 * p.size.max(size)
                            || (gap < -1.5 * p.size.max(size) - (p.end - p.along).abs() && !backwards_ok)
                    }
                };
                if breaks {
                    runs.push(std::mem::take(&mut cur));
                    cur_dir = dir;
                }
                let (along, across, end) = project(&q, cur_dir);
                let ng = G { along, across, end, ..ng };
                cur.push(ng);
                last = Some(ng);
            }
        }
        if !cur.is_empty() {
            runs.push(cur);
        }

        // 2. Each run is a line: order visually, then logically, and find words. A run that
        // repeats the one before it at almost the same place is simulated bold; drop it.
        let mut tp = TextPage::empty(page, size);
        let mut prev: Option<Vec<G>> = None;
        for mut run in runs {
            if let Some(p) = &prev
                && p.len() == run.len()
                && p.iter().zip(&run).all(|(a, b)| a.c == b.c && (a.along - b.along).abs() < 0.15 * a.size && (a.across - b.across).abs() < 0.15 * a.size)
            {
                continue;
            }
            prev = Some(run.clone());
            run.sort_by(|a, b| a.along.total_cmp(&b.along));
            // Drop exact duplicates (fake bold drawn twice).
            run.dedup_by(|b, a| a.c == b.c && (a.along - b.along).abs() < 0.05 * a.size && (a.across - b.across).abs() < 0.05 * a.size);
            tp.push_line(run);
        }
        tp
    }

    fn push_line(&mut self, visual: Vec<G>) {
        // Insert word gaps as spaces (visual order), drop original whitespace (re-added).
        let mut cells: Vec<(char, Quad, f32, bool)> = Vec::with_capacity(visual.len() + 8);
        let mut prev: Option<G> = None;
        let mut pending_space = false;
        for g in visual {
            if g.c.is_whitespace() {
                pending_space = prev.is_some();
                continue;
            }
            if let Some(p) = prev {
                let gap = g.along - p.end;
                let threshold = if is_cjk(p.c) || is_cjk(g.c) { 0.8 } else { 0.18 };
                if pending_space || gap > threshold * p.size.max(g.size) {
                    let [_, ptr, pbr, _] = p.quad.points;
                    let [gtl, _, _, gbl] = g.quad.points;
                    cells.push((' ', Quad { points: [ptr, gtl, gbl, pbr] }, p.size, true));
                }
            }
            cells.push((g.c, g.quad, g.size, false));
            prev = Some(g);
            pending_space = false;
        }
        if cells.is_empty() {
            return;
        }
        // Base direction from the first strong character in visual order from the right
        // for RTL lines (more RTL letters than LTR letters).
        let rtl_n = cells.iter().filter(|c| is_rtl(c.0)).count();
        let ltr_n = cells.iter().filter(|c| is_strong_ltr(c.0)).count();
        let rtl = rtl_n > ltr_n;
        if rtl {
            // Visual to logical for an RTL base: reverse, then put LTR runs (with the
            // neutrals between their letters) back in reading order.
            cells.reverse();
            let mut i = 0;
            while i < cells.len() {
                if is_strong_ltr(cells[i].0) || cells[i].0.is_ascii_digit() {
                    let mut j = i;
                    let mut last_strong = i;
                    while j < cells.len() && !is_rtl(cells[j].0) {
                        if is_strong_ltr(cells[j].0) || cells[j].0.is_ascii_digit() {
                            last_strong = j;
                        }
                        j += 1;
                    }
                    cells[i..=last_strong].reverse();
                    i = last_strong + 1;
                } else {
                    i += 1;
                }
            }
        }
        let start = self.chars.len();
        let wstart = self.words.len();
        let mut bbox = Rect::EMPTY;
        let mut word: Option<(usize, Rect)> = None;
        for (c, q, size, synthetic) in cells {
            let idx = self.chars.len();
            let qb = q.bbox();
            if synthetic {
                if let Some((ws, wb)) = word.take() {
                    self.words.push(TextWord { chars: ws..idx, bbox: wb });
                }
            } else {
                bbox = bbox.union(&qb);
                word = Some(match word {
                    Some((ws, wb)) => (ws, wb.union(&qb)),
                    None => (idx, qb),
                });
            }
            self.chars.push(TextChar { c, quad: q, size, synthetic });
        }
        if let Some((ws, wb)) = word.take() {
            self.words.push(TextWord { chars: ws..self.chars.len(), bbox: wb });
        }
        self.lines.push(TextLine { chars: start..self.chars.len(), words: wstart..self.words.len(), bbox, rtl, hyphenated: false, ocr: false });
    }

    /// The text of `range` (caret positions), lines joined by `\n`; a word hyphenated across
    /// two lines is joined back without its hyphen.
    pub fn text_range(&self, range: Range<usize>) -> String {
        let mut s = String::new();
        let (a, b) = (range.start.min(self.chars.len()), range.end.min(self.chars.len()));
        let mut join = false;
        for line in &self.lines {
            let (la, lb) = (line.chars.start.max(a), line.chars.end.min(b));
            if la >= lb {
                continue;
            }
            if join {
                if s.ends_with('-') {
                    s.pop();
                }
            } else if !s.is_empty() {
                s.push('\n');
            }
            s.extend(self.chars[la..lb].iter().map(|c| c.c));
            join = line.hyphenated && lb == line.chars.end;
        }
        s
    }

    /// All text of the page, lines joined by `\n`.
    pub fn text(&self) -> String {
        self.text_range(0..self.chars.len())
    }

    pub fn line_of(&self, index: usize) -> Option<usize> {
        let i = index.min(self.chars.len().saturating_sub(1));
        self.lines.iter().position(|l| l.chars.contains(&i))
    }

    pub fn word_of(&self, index: usize) -> Option<&TextWord> {
        self.words.iter().find(|w| w.chars.contains(&index))
    }

    /// The character whose box contains `p`.
    pub fn char_at(&self, p: Point) -> Option<usize> {
        self.chars.iter().position(|c| !c.synthetic && c.quad.bbox().contains(p))
    }

    /// The line nearest `p`: vertical distance counts four times horizontal, and lines that
    /// both contain `p` go to the one whose middle is nearer.
    fn nearest_line(&self, p: Point) -> Option<&TextLine> {
        let dist = |r: &Rect| {
            let dy = if p.y < r.y0 { r.y0 - p.y } else if p.y > r.y1 { p.y - r.y1 } else { 0.0 };
            let dx = if p.x < r.x0 { r.x0 - p.x } else if p.x > r.x1 { p.x - r.x1 } else { 0.0 };
            dy * 4.0 + dx + 0.01 * (p.y - (r.y0 + r.y1) * 0.5).abs()
        };
        self.lines.iter().min_by(|a, b| dist(&a.bbox).total_cmp(&dist(&b.bbox)))
    }

    /// The character under or nearest `p` (on the nearest line), for word and line selection.
    pub fn char_near(&self, p: Point) -> Option<usize> {
        if let Some(i) = self.char_at(p) {
            return Some(i);
        }
        let line = self.nearest_line(p)?;
        line.chars.clone().filter(|i| !self.chars[*i].synthetic).min_by(|a, b| {
            let d = |i: usize| {
                let r = self.chars[i].quad.bbox();
                if p.x < r.x0 { r.x0 - p.x } else if p.x > r.x1 { p.x - r.x1 } else { 0.0 }
            };
            d(*a).total_cmp(&d(*b))
        })
    }

    /// The caret position closest to `p`, for starting and extending a selection.
    pub fn caret_at(&self, p: Point) -> usize {
        let Some(line) = self.nearest_line(p) else { return 0 };
        let mut best = (f32::INFINITY, line.chars.start);
        for i in line.chars.clone() {
            let b = self.chars[i].quad.bbox();
            let mid = (b.x0 + b.x1) * 0.5;
            let d = (p.x - mid).abs();
            if d < best.0 {
                // Before or after this character, by the side of its middle, in the line's
                // direction.
                let after = if line.rtl { p.x < mid } else { p.x > mid };
                best = (d, if after { i + 1 } else { i });
            }
        }
        best.1
    }

    /// Highlight rectangles for caret range `range`: one per line it touches.
    pub fn range_rects(&self, range: Range<usize>) -> Vec<Rect> {
        let mut out = Vec::new();
        for line in &self.lines {
            let (a, b) = (line.chars.start.max(range.start), line.chars.end.min(range.end));
            if a >= b {
                continue;
            }
            let mut r = Rect::EMPTY;
            for c in &self.chars[a..b] {
                r = r.union(&c.quad.bbox());
            }
            if !r.is_empty() {
                out.push(r);
            }
        }
        out
    }
}
