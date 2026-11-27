//! CPU rasterisation through hayro and vello_cpu, with per-thread render caches.

use super::HayroBackend;
use crate::error::{Error, Result};
use crate::geom::Transform;
use crate::render::{Bitmap, CancelToken, RenderRequest};
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::Affine;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::{Pixmap, RasterizerSettings, RenderContext, Resources, TargetInit};
use hayro::{RenderCache, RenderSettings};
use std::cell::RefCell;
use std::sync::Arc;

type Cache<'a> = RenderCache<'a>;

self_cell::self_cell!(
    /// A document and the render cache (fonts, glyph outlines) that borrows from it.
    struct Cached {
        owner: Arc<Pdf>,
        #[not_covariant]
        dependent: Cache,
    }
);

struct Slot {
    id: u64,
    renders: u32,
    cached: Cached,
}

/// Renders before a cache is dropped and rebuilt, bounding its glyph caches.
const RENDERS_PER_CACHE: u32 = 400;
/// Documents a thread keeps caches for.
const SLOTS: usize = 3;

thread_local! {
    static CACHES: RefCell<Vec<Slot>> = const { RefCell::new(Vec::new()) };
}

fn with_cache<R>(b: &HayroBackend, f: impl for<'q> FnOnce(&'q Pdf, &RenderCache<'q>) -> R) -> R {
    CACHES.with(|c| {
        let mut slots = c.borrow_mut();
        // Forget documents nobody else holds any more, and stale caches.
        slots.retain(|s| Arc::strong_count(s.cached.borrow_owner()) > 1 && s.renders < RENDERS_PER_CACHE);
        let i = match slots.iter().position(|s| s.id == b.id) {
            Some(i) => i,
            None => {
                if slots.len() >= SLOTS {
                    slots.remove(0);
                }
                slots.push(Slot { id: b.id, renders: 0, cached: Cached::new(b.pdf.clone(), |_| RenderCache::new()) });
                slots.len() - 1
            }
        };
        let slot = &mut slots[i];
        slot.renders += 1;
        slot.cached.with_dependent(|pdf, cache| f(pdf, cache))
    })
}

pub(crate) fn render(b: &HayroBackend, req: &RenderRequest, cancel: &CancelToken) -> Result<Bitmap> {
    if cancel.is_cancelled() {
        return Err(Error::cancelled());
    }
    let size = crate::backend::Backend::page_size(b, req.page)?;
    let region = req.resolved_region(size);
    if region.w == 0 || region.h == 0 || region.w > u16::MAX as u32 || region.h > u16::MAX as u32 {
        return Err(Error::new(crate::error::ErrorKind::InvalidArgument, format!("region {}x{} is empty or too large", region.w, region.h)));
    }
    let mut settings = b.settings.clone();
    if !req.annotations {
        settings.render_content.remove(hayro::hayro_interpret::RenderContent::ANNOTATIONS);
    }
    let (w, h) = (region.w as u16, region.h as u16);
    let scale = req.scale as f64;
    let data = with_cache(b, |pdf, cache| {
        let page = &pdf.pages()[req.page];
        let mut ctx = RenderContext::new(w, h);
        let transform = Affine::translate((-(region.x as f64), -(region.y as f64)))
            * Affine::scale(scale)
            * page.initial_transform(true).to_kurbo();
        hayro::render_into(page, cache, &settings, &RenderSettings::default(), &mut ctx, transform);
        ctx.flush();
        let mut pixmap = Pixmap::new(w, h);
        ctx.render_with(
            &mut pixmap,
            &mut Resources::default(),
            RasterizerSettings { target_init: TargetInit::Clear(WHITE), ..Default::default() },
        );
        // Opaque white underneath, so premultiplied equals straight alpha.
        pixmap.data_as_u8_slice().to_vec()
    });
    let page_to_pixel = Transform::scale(req.scale).then(&Transform::translate(-(region.x as f32), -(region.y as f32)));
    Ok(Bitmap { width: region.w, height: region.h, data, page_to_pixel })
}
