//! The engine boundary.
//!
//! A backend is split in two so either half can be swapped:
//!
//! - [`Backend`] is the document model: pages, sizes, metadata, outline and the positioned
//!   glyphs and images of a page (what text extraction, selection and search are built on).
//! - [`Rasterizer`] turns a page region into pixels. Today that is a CPU rasteriser writing
//!   an RGBA buffer. A GPU rasteriser (drawing into a wgpu texture or render pass) lives in its
//!   own crate that depends on `wgpu`, takes the same document, and is handed to the app
//!   instead; the core never names a GPU type. See `docs/decisions.md`.

use crate::error::Result;
use crate::geom::{Quad, Size};
use crate::outline::OutlineItem;
use crate::render::{Bitmap, CancelToken, RenderRequest};

/// Document metadata from the info dictionary.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct DocInfo {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
    pub creator: Option<String>,
    pub producer: Option<String>,
    pub creation_date: Option<String>,
    pub modification_date: Option<String>,
    /// `"1.7"`, `"2.0"`...
    pub pdf_version: String,
    pub encrypted: bool,
}

/// One glyph as the engine positioned it, in content-stream order.
#[derive(Clone, Debug, PartialEq)]
pub struct RawGlyph {
    /// The Unicode text the glyph stands for (empty when the font has no mapping; can be
    /// several characters for a ligature).
    pub text: String,
    /// The glyph's advance box (font ascent to descent, origin to advance) in page space.
    pub quad: Quad,
    /// The effective font size in page-space points.
    pub size: f32,
    /// Drawn in render mode 3 (invisible, e.g. an OCR layer under a scan).
    pub invisible: bool,
}

/// What a page draws, for text extraction and for telling text pages from image-only ones.
#[derive(Clone, Debug, Default)]
pub struct PageContent {
    pub glyphs: Vec<RawGlyph>,
    /// Each drawn image's unit square in page space.
    pub images: Vec<Quad>,
    /// Vector paths filled or stroked.
    pub paths: usize,
}

/// Objects that replace or add to a document's own: an edit, shown without writing the file.
/// `data` holds them as `N G obj ... endobj`, one after another and unencrypted; `objects`
/// gives each one's number, generation and offset in `data`. `reader-ops` makes them
/// (`EditDoc::overlay`); a changed catalog (a new page list) is one of them.
#[derive(Clone, Debug, Default)]
pub struct Overlay {
    pub data: Vec<u8>,
    pub objects: Vec<(u32, u16, usize)>,
}

/// The document model half of an engine.
pub trait Backend: Send + Sync {
    /// A short engine name (`"hayro"`).
    fn name(&self) -> &'static str;
    fn page_count(&self) -> usize;
    /// The page's displayed size in points (after rotation and the crop box).
    fn page_size(&self, page: usize) -> Result<Size>;
    /// Every page's size. May read every page (tens of milliseconds for 10k pages).
    fn page_sizes(&self) -> Vec<Size> {
        (0..self.page_count()).map(|i| self.page_size(i).unwrap_or_default()).collect()
    }
    /// Whether `page_sizes` is free (already read, or supplied by `seed_page_sizes`).
    fn page_sizes_known(&self) -> bool {
        true
    }
    /// Supply every page's size from elsewhere (a cache of an earlier open), so they need not
    /// be read. Ignored (`false`) when the count doesn't match or sizes are already known.
    fn seed_page_sizes(&self, _sizes: Vec<Size>) -> bool {
        false
    }
    fn info(&self) -> DocInfo;
    fn outline(&self) -> Vec<OutlineItem>;
    /// The page's links to places in the document.
    fn links(&self, _page: usize) -> Vec<crate::outline::PageLink> {
        Vec::new()
    }
    /// Interpret the page and collect its glyphs and images (no pixels).
    fn content(&self, page: usize) -> Result<PageContent>;
    /// The rasteriser for this document.
    fn rasterizer(&self) -> &dyn Rasterizer;
    /// The file's bytes, when the engine holds them (to recognise the file, e.g. for caches).
    fn bytes(&self) -> Option<&[u8]> {
        None
    }
    /// The page's display list at `scale`, for a rasteriser outside the core
    /// (`crate::display`). `None` when the engine has none or the page can't be recorded.
    fn display_list(&self, _page: usize, _scale: f32, _opts: crate::display::ListOptions) -> Option<crate::display::PageList> {
        None
    }
    /// This document with `overlay`'s objects in place of (or beside) its own, sharing the
    /// file's bytes and parsed structure. `None` when the engine can't.
    fn with_overlay(&self, _overlay: Overlay) -> Option<Result<Box<dyn Backend>>> {
        None
    }
}

/// The pixel half of an engine: rasterise a page region on the CPU.
pub trait Rasterizer: Send + Sync {
    /// Render `req` into an RGBA8 bitmap. Check `cancel` as often as the engine allows; a
    /// cancelled render returns `ErrorKind::Cancelled`.
    fn render(&self, req: &RenderRequest, cancel: &CancelToken) -> Result<Bitmap>;
}
