//! Render requests, bitmaps and cancellation.

use crate::geom::{PixelRect, Size, Transform};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// What to rasterise: a region of one page at a scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderRequest {
    pub page: usize,
    /// Device pixels per page-space point (zoom × display scale; 1.0 is 72 dpi).
    pub scale: f32,
    /// The pixels to produce, in the page's pixel grid at `scale`. `None` renders the whole page.
    pub region: Option<PixelRect>,
    /// Draw annotation appearances (form fields, stamps). On by default.
    pub annotations: bool,
}

impl RenderRequest {
    pub fn page(page: usize, scale: f32) -> Self {
        Self { page, scale, region: None, annotations: true }
    }
    pub fn region(mut self, region: PixelRect) -> Self {
        self.region = Some(region);
        self
    }
    /// The whole page's pixel size at `scale`.
    pub fn full_pixels(page_size: Size, scale: f32) -> (u32, u32) {
        ((page_size.w * scale).ceil().max(1.0) as u32, (page_size.h * scale).ceil().max(1.0) as u32)
    }
    /// The region this request covers, clamped to the page.
    pub fn resolved_region(&self, page_size: Size) -> PixelRect {
        let (fw, fh) = Self::full_pixels(page_size, self.scale);
        match self.region {
            None => PixelRect::new(0, 0, fw, fh),
            Some(r) => {
                let x = r.x.min(fw);
                let y = r.y.min(fh);
                PixelRect::new(x, y, r.w.min(fw - x), r.h.min(fh - y))
            }
        }
    }
}

/// An RGBA8 image: straight alpha, sRGB, rows top first, `width * height * 4` bytes.
/// Pages render onto opaque white, so alpha is 255.
#[derive(Clone)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
    /// Maps page space to this bitmap's pixels (for OCR: pixel quads back to page space with
    /// the inverse).
    pub page_to_pixel: Transform,
}

impl std::fmt::Debug for Bitmap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Bitmap({}x{})", self.width, self.height)
    }
}

impl Bitmap {
    pub fn byte_len(&self) -> usize {
        self.data.len()
    }
}

/// A flag a caller sets to stop work it no longer needs. Clone it freely.
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}
