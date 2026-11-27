//! Glyph and image collection: a hayro `Device` that records instead of drawing.

use super::HayroBackend;
use crate::backend::{PageContent, RawGlyph};
use crate::geom::{Point, Quad};
use hayro_interpret::font::{Glyph, GlyphRun};
use hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro_interpret::util::TransformExt;
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, SoftMask,
    interpret_page,
};
use kurbo::{Affine, BezPath, Rect as KRect};

/// Glyph-space box of an em, in the 1000-units-per-em space glyph transforms map from.
const ASCENT: f64 = 880.0;
const DESCENT: f64 = -220.0;

struct Collect {
    out: PageContent,
    calls: u64,
    /// Measure fonts and ink (`Backend::content_styled`).
    styled: bool,
    /// Marked-content ids, innermost last (`None` for a sequence without one).
    marked: Vec<Option<i32>>,
}

/// Device calls one page's text extraction may take (the heaviest real page makes ~41 k).
/// Past it, interpretation stops, as rendering does (`Guard`).
const MAX_TEXT_CALLS: u64 = 500_000;

impl Collect {
    fn charge(&mut self) {
        self.calls += 1;
        if self.calls > MAX_TEXT_CALLS {
            std::panic::resume_unwind(Box::new(super::render::StopRender));
        }
    }
}

fn quad(t: Affine, x0: f64, y0: f64, x1: f64, y1: f64) -> Quad {
    // Glyph space is y-up; page space is y-down, which `t` already flips.
    let p = |x: f64, y: f64| {
        let q = t * kurbo::Point::new(x, y);
        Point::new(q.x as f32, q.y as f32)
    };
    Quad { points: [p(x0, y1), p(x1, y1), p(x1, y0), p(x0, y0)] }
}

impl<'a> Device<'a> for Collect {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {
        self.charge();
        self.out.paths += 1;
    }
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        self.charge();
        let invisible = matches!(mode, DrawMode::Invisible);
        let vertical = run.writing_mode() == WritingMode::Vertical;
        let mcid = self.marked.iter().rev().find_map(|m| *m);
        // The run's font, from its first outline glyph (Type 1 fonts say nothing: key 0).
        let (font, weight) = if self.styled {
            run.glyphs()
                .iter()
                .find_map(|g| match &**g {
                    Glyph::Outline(o) => Some(o.font_data()),
                    _ => None,
                })
                .flatten()
                .map(|f| {
                    let name = f.postscript_name.unwrap_or_default();
                    let bold = ["bold", "black", "heavy", "semibold", "demi"].iter().any(|w| name.to_ascii_lowercase().contains(w));
                    let weight = f.weight.unwrap_or(if bold { 700 } else { 400 }).max(if bold { 700 } else { 0 });
                    ((f.cache_key as u32).max(1), weight.min(1000) as u16)
                })
                .unwrap_or((0, 0))
        } else {
            (0, 0)
        };
        for g in run.glyphs() {
            let t = props.transform * g.transform();
            let advance = match &**g {
                Glyph::Outline(o) => o.advance_width(),
                Glyph::Type3(t3) => t3.advance_width(),
            }
            .filter(|a| a.is_finite() && *a > 0.0)
            .unwrap_or(500.0) as f64;
            let q = if vertical { quad(t, -500.0, -advance, 500.0, 0.0) } else { quad(t, 0.0, DESCENT, advance, ASCENT) };
            let [a, b, c, d, ..] = t.as_coeffs();
            let size = ((a * d - b * c).abs().sqrt() * 1000.0) as f32;
            let text = match g.as_unicode() {
                Some(BfString::Char(c)) => c.to_string(),
                Some(BfString::String(s)) => s,
                None => String::new(),
            };
            let ink = match &**g {
                Glyph::Outline(o) if self.styled && text.chars().next().is_some_and(|c| c.is_alphanumeric()) => {
                    (kurbo::Shape::area(&o.outline()).abs() / (advance * 1000.0)) as f32
                }
                _ => 0.0,
            };
            self.out.glyphs.push(RawGlyph { text, quad: q, size, invisible, mcid, font, weight, ink });
        }
    }
    fn begin_marked_content(&mut self, _tag: &[u8], properties: Option<&hayro_interpret::hayro_syntax::object::Dict<'_>>) {
        self.marked.push(properties.and_then(|p| p.get::<i32>(b"MCID")));
    }
    fn end_marked_content(&mut self) {
        self.marked.pop();
    }
    fn draw_image(&mut self, image: Image<'a, '_>, props: ImageDrawProps<'a>) {
        self.charge();
        // The transform maps the image's pixel grid.
        let (w, h) = (image.width() as f64, image.height() as f64);
        self.out.images.push(quad(props.transform, 0.0, 0.0, w, h));
    }
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

pub(crate) fn content(b: &HayroBackend, index: usize) -> PageContent {
    collect(b, index, false)
}

pub(crate) fn content_styled(b: &HayroBackend, index: usize) -> PageContent {
    collect(b, index, true)
}

fn collect(b: &HayroBackend, index: usize, styled: bool) -> PageContent {
    let mut dev = Collect { out: PageContent::default(), calls: 0, styled, marked: Vec::new() };
    // The thread's render cache holds the document's parsed fonts: a fresh cache per page spent
    // 37% of extraction parsing them again. A stop at the call cap keeps what was collected.
    super::raster::guarded(b, || {
        super::raster::with_cache(b, |pdf, cache| {
            let Some(page) = pdf.pages().get(index) else { return };
            // A detached copy: the shared page would keep its decoded content stream for good,
            // so a pass over every page would hold all of them.
            let page = &page.detached();
            let (w, h) = page.render_dimensions();
            let mut ctx = Context::new(
                page.initial_transform(true).to_kurbo(),
                KRect::new(0.0, 0.0, w as f64, h as f64),
                &cache.interpreter_cache,
                page.xref(),
                b.settings.clone(),
            );
            interpret_page(page, &mut ctx, &mut dev);
        })
    });
    dev.out
}
