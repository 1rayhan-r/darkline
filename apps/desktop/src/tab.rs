//! One open document: its camera (zoom, scroll, pinch), selection, search and outline.

use crate::layout::{GAP, Layout, MAX_ZOOM, MIN_ZOOM};
use reader_core::{CancelToken, Document, Point, SearchHit, Selection};
use rune::Live;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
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

#[derive(Default)]
pub struct Search {
    pub query: String,
    /// Sorted by page, then position.
    pub hits: Vec<SearchHit>,
    pub current: Option<usize>,
    pub cancel: Option<CancelToken>,
    pub rx: Option<Receiver<Vec<SearchHit>>>,
    pub done: bool,
}

impl Search {
    pub fn hits_on(&self, page: usize) -> &[SearchHit] {
        let a = self.hits.partition_point(|h| h.page < page);
        let b = self.hits.partition_point(|h| h.page <= page);
        &self.hits[a..b]
    }
    pub fn stop(&mut self) {
        if let Some(c) = self.cancel.take() {
            c.cancel();
        }
        self.rx = None;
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
