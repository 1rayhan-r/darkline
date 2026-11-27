//! One open document: its camera (zoom, scroll, pinch), selection, search and outline.

use crate::layout::{GAP, Layout, MAX_ZOOM, MIN_ZOOM};
use reader_core::{CancelToken, Document, FindProgress, PageMatches, Point, SearchHit, Selection};
use rune::Live;
use std::path::PathBuf;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    #[default]
    Width,
    Page,
    None,
}

impl Fit {
    pub fn as_str(self) -> &'static str {
        match self {
            Fit::Width => "width",
            Fit::Page => "page",
            Fit::None => "none",
        }
    }
    pub fn parse(s: &str) -> Self {
        match s {
            "page" => Fit::Page,
            "none" => Fit::None,
            _ => Fit::Width,
        }
    }
}

pub struct OutlineRow {
    pub depth: usize,
    pub title: String,
    pub page: Option<usize>,
    pub top: Option<f32>,
}

/// What the search's threads send the view.
pub enum SearchMsg {
    /// A page with matches, in search order (from the current page on, then wrapping).
    Page(PageMatches),
    Progress(FindProgress),
    /// A page's hit rectangles, resolved on the worker.
    Resolved(usize, Vec<SearchHit>),
    Done,
}

/// The search in a tab. The index (`reader_core::text_index`) finds matches on all cores; the
/// tab keeps only each page's count (the index has the offsets) and the rectangles of the pages
/// it shows, so a search over 10k pages with 100k hits holds a few hundred KB here.
#[derive(Default)]
pub struct Search {
    pub query: String,
    /// The query couldn't be compiled (a bad regular expression).
    pub error: Option<String>,
    /// Matches per page, for pages with any.
    pub pages: BTreeMap<usize, usize>,
    pub progress: FindProgress,
    /// The current hit: its page and its index on the page.
    pub current: Option<(usize, usize)>,
    /// The last jump went to the previous hit: the hit pages that way are prefetched.
    pub back: bool,
    /// Hit rectangles of the pages asked for (on screen, or the current hit's).
    pub resolved: HashMap<usize, Vec<SearchHit>>,
    asked: HashSet<usize>,
    pub cancel: Option<CancelToken>,
    pub rx: Option<Receiver<SearchMsg>>,
    pub resolve: Option<Sender<usize>>,
    pub done: bool,
}

impl Search {
    pub fn new(query: String) -> Self {
        Self { query, ..Default::default() }
    }

    pub fn hits_on(&self, page: usize) -> &[SearchHit] {
        self.resolved.get(&page).map_or(&[], |v| v.as_slice())
    }

    /// Hits found so far.
    pub fn total(&self) -> usize {
        self.pages.values().sum()
    }

    /// The current hit's place among all hits (0-based).
    pub fn position(&self) -> Option<usize> {
        let (p, k) = self.current?;
        Some(self.pages.range(..p).map(|(_, c)| c).sum::<usize>() + k)
    }

    /// The next `n` pages with hits after the current hit's, the way the last jump went, wrapping
    /// around as jumps do: what holding cmd-G shows next.
    pub fn ahead(&self, n: usize) -> Vec<usize> {
        let Some((p, _)) = self.current else { return Vec::new() };
        let pages: Vec<usize> = if self.back {
            self.pages.range(..p).rev().chain(self.pages.range(p + 1..).rev()).map(|(p, _)| *p).take(n).collect()
        } else {
            self.pages.range(p + 1..).chain(self.pages.range(..p)).map(|(p, _)| *p).take(n).collect()
        };
        pages
    }

    /// Resolve a page's hit rectangles on the worker, once.
    pub fn want(&mut self, page: usize) {
        if self.pages.contains_key(&page)
            && self.asked.insert(page)
            && let Some(tx) = &self.resolve
        {
            let _ = tx.send(page);
        }
    }

    /// A page's rectangles resolved here (the current hit's page, when the worker hasn't yet).
    pub fn put(&mut self, page: usize, hits: Vec<SearchHit>) {
        self.asked.insert(page);
        self.resolved.insert(page, hits);
    }

    pub fn stop(&mut self) {
        if let Some(c) = self.cancel.take() {
            c.cancel();
        }
        self.rx = None;
        self.resolve = None;
    }
}

/// Where to put the view once the document is open (from the saved session).
#[derive(Clone, Copy, Debug)]
pub struct Restore {
    pub page: usize,
    pub page_offset: f32,
    pub zoom: f32,
}

/// The parts of the view that, when they change, need the view rebuilt (rather than only the
/// live camera values moved).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VisKey {
    pub first: usize,
    pub last: usize,
    pub current: usize,
    pub cell: (i32, i32),
}

/// The layout and scroll a freshly opened document starts at: a saved position, or the top at
/// the fit zoom.
pub fn initial_view(sizes: std::sync::Arc<Vec<reader_core::Size>>, fit: Fit, restore: Option<Restore>, viewport: [f32; 2], scale: f32) -> (Layout, [f32; 2]) {
    let probe = Layout::new(sizes.clone(), 1.0, viewport[0], scale);
    let m = probe.max_page_size();
    let fit_zoom = |fit: Fit| {
        let zw = (viewport[0] - 2.0 * GAP) / m.w.max(1.0);
        let zh = (viewport[1] - 2.0 * GAP) / m.h.max(1.0);
        match fit {
            Fit::Page => zw.min(zh),
            _ => zw.min(4.0),
        }
    };
    let zoom = match restore {
        Some(r) if fit == Fit::None => r.zoom,
        _ => fit_zoom(fit),
    };
    let layout = Layout::new(sizes, zoom.clamp(MIN_ZOOM, MAX_ZOOM), viewport[0], scale);
    let mut scroll = [0.0, 0.0];
    if let Some(r) = restore
        && r.page < layout.len()
    {
        let h = layout.sizes[r.page].h * layout.zoom;
        scroll[1] = layout.tops[r.page] - GAP + r.page_offset * (h + GAP);
    }
    // Clamp as `apply_scroll` does, so a prerender asks for the same tiles.
    let maxy = (layout.height - viewport[1]).max(0.0);
    scroll[1] = ((scroll[1].clamp(0.0, maxy)) * scale).round() / scale;
    (layout, scroll)
}

pub struct Tab {
    pub id: u64,
    pub path: PathBuf,
    pub title: String,
    pub doc: Option<Document>,
    pub error: Option<String>,
    pub layout: Layout,
    pub fit: Fit,
    /// The view's top-left in content points (at `layout.zoom`).
    pub scroll: [f32; 2],
    /// Content y the world element is placed from, so coordinates stay small in long files.
    pub origin_y: f32,
    /// Extra scale while a pinch is in progress (1 at rest), and when it last moved.
    pub pinch: f32,
    pub pinch_at: Option<Instant>,
    pub offset: Live<[f32; 2]>,
    pub scale: Live<f32>,
    pub selection: Option<Selection>,
    pub search: Search,
    pub outline: Vec<OutlineRow>,
    pub restore: Option<Restore>,
    pub vis: VisKey,
    pub opened_at: Instant,
    pub first_paint: Option<f32>,
    /// Laid out for a real viewport (not yet when the document beat the first layout).
    pub placed: bool,
    pub edit: crate::edit::TabEdit,
}

impl Tab {
    pub fn new(id: u64, path: PathBuf) -> Self {
        let title = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
        Self {
            id,
            path,
            title,
            doc: None,
            error: None,
            layout: Layout::default(),
            fit: Fit::Width,
            scroll: [0.0, 0.0],
            origin_y: 0.0,
            pinch: 1.0,
            pinch_at: None,
            offset: Live::new([0.0, 0.0]),
            scale: Live::new(1.0),
            selection: None,
            search: Search::default(),
            outline: Vec::new(),
            restore: None,
            vis: VisKey::default(),
            opened_at: Instant::now(),
            first_paint: None,
            placed: false,
            edit: Default::default(),
        }
    }

    pub fn zoom(&self) -> f32 {
        self.layout.zoom
    }

    /// The zoom a fit mode gives for a viewport.
    pub fn fit_zoom(&self, fit: Fit, viewport: [f32; 2]) -> Option<f32> {
        let m = self.layout.max_page_size();
        if m.w <= 0.0 || viewport[0] <= 0.0 {
            return None;
        }
        let zw = (viewport[0] - 2.0 * GAP) / m.w;
        let zh = (viewport[1] - 2.0 * GAP) / m.h;
        Some(match fit {
            Fit::Width => zw.min(4.0),
            Fit::Page => zw.min(zh),
            Fit::None => return None,
        })
    }

    /// The document's exact page sizes replace provisional ones: re-lay out, keeping the page
    /// at the top of the view where it is (most long documents have one page size, so nothing
    /// moves but the scroll bar).
    pub fn set_sizes(&mut self, sizes: std::sync::Arc<Vec<reader_core::Size>>, viewport: [f32; 2], scale: f32) {
        if sizes.len() != self.layout.len() && self.layout.len() != 0 {
            // The tree had fewer pages than its count promised: start from the top.
            self.layout = Layout::new(sizes, self.layout.zoom.max(MIN_ZOOM), viewport[0].max(1.0), scale);
            self.apply_scroll(viewport, scale);
            return;
        }
        if !self.placed {
            self.layout = Layout::new(sizes, 1.0, viewport[0].max(1.0), scale);
            return;
        }
        let l = &self.layout;
        let y = self.scroll[1];
        let p = l.tops.partition_point(|t| *t <= y).saturating_sub(1).min(l.len().saturating_sub(1));
        let frac = (y - l.tops[p]) / (l.sizes[p].h * l.zoom + GAP);
        let zoom = l.zoom;
        self.layout = Layout::new(sizes, zoom, viewport[0], scale);
        if let Some(z) = self.fit_zoom(self.fit, viewport)
            && self.fit != Fit::None
            && (z - zoom).abs() > 1e-4
        {
            self.layout = Layout::new(self.layout.sizes.clone(), z, viewport[0], scale);
        }
        let l = &self.layout;
        self.scroll[1] = l.tops[p] + frac * (l.sizes[p].h * l.zoom + GAP);
        self.apply_scroll(viewport, scale);
    }

    /// Clamp the scroll to the content and push it to the live offset, on whole device pixels.
    pub fn apply_scroll(&mut self, viewport: [f32; 2], scale: f32) {
        let maxx = (self.layout.width - viewport[0]).max(0.0);
        let maxy = (self.layout.height - viewport[1]).max(0.0);
        let snap = |v: f32| (v * scale).round() / scale;
        self.scroll = [snap(self.scroll[0].clamp(0.0, maxx)), snap(self.scroll[1].clamp(0.0, maxy))];
        if self.layout.width <= viewport[0] {
            self.scroll[0] = 0.0;
        }
        self.offset.set([-self.scroll[0], -(self.scroll[1] - self.origin_y)]);
        self.scale.set(1.0);
        self.pinch = 1.0;
    }

    /// Re-lay out at `zoom`, keeping the content point under `anchor` (view points) still.
    pub fn zoom_to(&mut self, zoom: f32, anchor: [f32; 2], viewport: [f32; 2], scale: f32) {
        let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        if self.layout.len() == 0 {
            return;
        }
        let w = Point::new(self.scroll[0] + anchor[0], self.scroll[1] + anchor[1]);
        let (page, pt) = self.layout.to_page(w);
        self.layout = Layout::new(self.layout.sizes.clone(), zoom, viewport[0], scale);
        let nw = self.layout.to_view(page, pt);
        self.scroll = [nw.x - anchor[0], nw.y - anchor[1]];
        self.apply_scroll(viewport, scale);
    }

    /// The page most of the view's upper part shows.
    pub fn current_page(&self, viewport: [f32; 2]) -> usize {
        self.layout.page_at(self.scroll[1] + viewport[1] * 0.3)
    }

    pub fn go_to(&mut self, page: usize, top: Option<f32>, viewport: [f32; 2], scale: f32) {
        if page >= self.layout.len() {
            return;
        }
        let y = self.layout.tops[page] + top.unwrap_or(0.0) * self.layout.zoom - if top.is_some() { 24.0 } else { GAP };
        self.scroll[1] = y;
        self.apply_scroll(viewport, scale);
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_pages_ahead_follow_the_jumps_and_wrap() {
        let mut s = Search::new("x".into());
        s.pages = [(2, 1), (5, 3), (9, 1), (14, 2)].into_iter().collect();
        assert!(s.ahead(3).is_empty());
        s.current = Some((5, 1));
        assert_eq!(s.ahead(2), [9, 14]);
        assert_eq!(s.ahead(9), [9, 14, 2]);
        s.back = true;
        assert_eq!(s.ahead(9), [2, 14, 9]);
    }
}
