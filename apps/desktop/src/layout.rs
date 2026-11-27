//! Where pages sit in the continuous vertical scroll at a zoom: pure math, no UI.

use reader_core::{Point, Rect, Size};
use std::ops::Range;
use std::sync::Arc;

/// Space between pages and around them, in view points at any zoom.
pub const GAP: f32 = 12.0;
pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 16.0;

#[derive(Clone, Default)]
pub struct Layout {
    pub zoom: f32,
    pub sizes: Arc<Vec<Size>>,
    pub tops: Vec<f32>,
    pub bottoms: Vec<f32>,
    pub lefts: Vec<f32>,
    /// The scrollable content's size in view points.
    pub width: f32,
    pub height: f32,
}

impl Layout {
    /// Pages centred in `viewport`, each edge on a device pixel at `scale`. An axis scrolls only
    /// where the pages overflow the view: the margins around them give way first (`GAP` once
    /// they overflow by twice that), and on an axis they fit they sit in the middle, as PDFKit's.
    pub fn new(sizes: Arc<Vec<Size>>, zoom: f32, viewport: [f32; 2], scale: f32) -> Self {
        let snap = |v: f32| (v * scale).round() / scale;
        // Tiles render at a scale quantised to 1/256 (`TileKey::quantize`); a zoom on the same
        // grid draws them one device pixel per pixel, so nothing is resampled.
        let zoom = reader_core::TileKey::quantize(zoom * scale) as f32 / 256.0 / scale;
        let max_w = sizes.iter().map(|s| s.w).fold(0.0, f32::max) * zoom;
        let pages_h = sizes.iter().map(|s| s.h * zoom).sum::<f32>() + GAP * sizes.len().saturating_sub(1) as f32;
        let margin = |pages: f32, view: f32| ((pages - view) * 0.5).clamp(0.0, GAP);
        let width = viewport[0].max(max_w + 2.0 * margin(max_w, viewport[0]));
        let height = viewport[1].max(pages_h + 2.0 * margin(pages_h, viewport[1]));
        let (mut tops, mut bottoms, mut lefts) = (Vec::with_capacity(sizes.len()), Vec::with_capacity(sizes.len()), Vec::with_capacity(sizes.len()));
        let mut y = (height - pages_h) * 0.5;
        for s in sizes.iter() {
            let top = snap(y);
            tops.push(top);
            bottoms.push(top + s.h * zoom);
            lefts.push(snap((width - s.w * zoom) * 0.5));
            y = top + s.h * zoom + GAP;
        }
        Self { zoom, sizes, tops, bottoms, lefts, width, height }
    }

    pub fn len(&self) -> usize {
        self.tops.len()
    }

    pub fn page_rect(&self, i: usize) -> Rect {
        let s = self.sizes[i];
        Rect::from_xywh(self.lefts[i], self.tops[i], s.w * self.zoom, s.h * self.zoom)
    }

    /// Pages that intersect the band `y0..y1`.
    pub fn range(&self, y0: f32, y1: f32) -> Range<usize> {
        let first = self.bottoms.partition_point(|b| *b <= y0);
        let last = self.tops.partition_point(|t| *t < y1);
        first..last.max(first)
    }

    /// The page at height `y`, the nearer one in a gap.
    pub fn page_at(&self, y: f32) -> usize {
        if self.tops.is_empty() {
            return 0;
        }
        let i = self.tops.partition_point(|t| *t <= y).saturating_sub(1);
        if i + 1 < self.len() && y > (self.bottoms[i] + self.tops[i + 1]) * 0.5 { i + 1 } else { i }
    }

    /// A content point as a page and a page-space point.
    pub fn to_page(&self, w: Point) -> (usize, Point) {
        let i = self.page_at(w.y);
        (i, Point::new((w.x - self.lefts[i]) / self.zoom, (w.y - self.tops[i]) / self.zoom))
    }

    pub fn to_view(&self, page: usize, p: Point) -> Point {
        Point::new(self.lefts[page] + p.x * self.zoom, self.tops[page] + p.y * self.zoom)
    }

    pub fn max_page_size(&self) -> Size {
        self.sizes.iter().fold(Size::default(), |a, s| Size::new(a.w.max(s.w), a.h.max(s.h)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_stack_and_map_back() {
        let sizes = Arc::new(vec![Size::new(600.0, 800.0); 3]);
        let l = Layout::new(sizes, 1.0, [1000.0, 700.0], 2.0);
        assert_eq!(l.tops, vec![12.0, 824.0, 1636.0]);
        assert_eq!((l.width, l.height), (1000.0, 2448.0));
        assert_eq!(l.range(0.0, 900.0), 0..2);
        assert_eq!(l.range(830.0, 840.0), 1..2);
        let (p, pt) = l.to_page(Point::new(250.0, 830.0));
        assert_eq!(p, 1);
        assert_eq!(l.to_view(p, pt), Point::new(250.0, 830.0));
    }

    #[test]
    fn pages_that_fit_sit_in_the_middle_and_margins_give_way_first() {
        let sizes = Arc::new(vec![Size::new(600.0, 800.0); 2]);
        // Both fit: centred both ways, nothing to scroll.
        let l = Layout::new(sizes.clone(), 0.5, [1000.0, 1000.0], 2.0);
        assert_eq!((l.width, l.height, l.lefts[0], l.tops[0]), (1000.0, 1000.0, 350.0, 94.0));
        // A page 1 pt narrower than the view: no margins, no sideways scrolling.
        let l = Layout::new(sizes.clone(), 1.0, [601.0, 500.0], 2.0);
        assert_eq!((l.width, l.lefts[0]), (601.0, 0.5));
        // 4 pt wider: margins of 2, so 8 pt to scroll; 24 pt or more wider: the full GAP.
        assert_eq!(Layout::new(sizes.clone(), 1.0, [596.0, 500.0], 2.0).width, 604.0);
        assert_eq!(Layout::new(sizes, 1.0, [500.0, 500.0], 2.0).width, 624.0);
    }
}
