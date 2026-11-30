//! Glyph and image collection: a hayro `Device` that records instead of drawing.

use super::HayroBackend;
use crate::backend::{FontInfo, PageContent, RawGlyph};
use crate::geom::{Point, Quad, Rect};
use hayro_interpret::font::{Glyph, GlyphRun};
use hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro_interpret::util::TransformExt;
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, SoftMask,
    interpret_page,
};
use hayro_interpret::hayro_syntax::object::{Array, Dict, Name, Object};
use kurbo::{Affine, BezPath, PathEl, Rect as KRect};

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
    /// Fonts read so far (styled): the font dictionary's identity, its `RawGlyph::font` key and
    /// weight. A page uses a handful, so a list.
    fonts: Vec<(u64, u32, u16)>,
    /// Font dictionaries' identities by where their bytes are (address, length): each hashed
    /// once, not for every run set in it.
    seen: Vec<((usize, usize), u64)>,
}

/// Rules kept per page at most (a map draws hundreds of thousands of strokes).
const MAX_RULES: usize = 20_000;

/// Words in font names that say how a font is set.
const BOLD_NAMES: [&str; 5] = ["bold", "black", "heavy", "semibold", "demi"];
const ITALIC_NAMES: [&str; 4] = ["italic", "oblique", "cmti", "cmsl"];
const MONO_NAMES: [&str; 9] = ["mono", "courier", "consol", "menlo", "code", "cmtt", "typewriter", "inconsolata", "lucidaconsole"];

/// `/BaseFont` without a subset prefix (six capitals and `+`).
fn base_name(dict: &Dict<'_>) -> String {
    let name = dict.get::<Name<'_>>(b"BaseFont").map(|n| n.as_str().to_string()).unwrap_or_default();
    match name.split_once('+') {
        Some((tag, rest)) if tag.len() == 6 && tag.chars().all(|c| c.is_ascii_uppercase()) => rest.to_string(),
        _ => name,
    }
}

/// The font's descriptor: its own, or its descendant's for a composite font.
fn descriptor<'a>(dict: &Dict<'a>) -> Option<Dict<'a>> {
    dict.get::<Dict<'_>>(b"FontDescriptor").or_else(|| dict.get::<Array<'_>>(b"DescendantFonts")?.iter::<Object<'_>>().next()?.into_dict()?.get::<Dict<'_>>(b"FontDescriptor"))
}

impl Collect {
    /// The run's font key and weight, reading its dictionary the first time the page uses it.
    fn font_of(&mut self, run: &GlyphRun<'_, '_>) -> (u32, u16) {
        let data = || {
            run.glyphs().iter().find_map(|g| match &**g {
                Glyph::Outline(o) => Some(o.font_data()),
                _ => None,
            })
            .flatten()
        };
        let Some(dict) = run.font_dict() else {
            // The fallback font: what its program says.
            return data()
                .map(|f| {
                    let name = f.postscript_name.unwrap_or_default().to_ascii_lowercase();
                    let bold = BOLD_NAMES.iter().any(|w| name.contains(w));
                    ((f.cache_key as u32).max(1), f.weight.unwrap_or(if bold { 700 } else { 400 }).max(if bold { 700 } else { 0 }).min(1000) as u16)
                })
                .unwrap_or((0, 0));
        };
        // Its object and its own bytes: a dictionary written inline in the page's resources has
        // the page's object number, as every other font written there does.
        let bytes = dict.data();
        let at = (bytes.as_ptr() as usize, bytes.len());
        let id = match self.seen.iter().find(|s| s.0 == at) {
            Some(&(_, id)) => id,
            None => {
                use std::hash::{Hash, Hasher};
                let mut h = rustc_hash::FxHasher::default();
                dict.obj_id().hash(&mut h);
                bytes.hash(&mut h);
                let id = h.finish();
                self.seen.push((at, id));
                id
            }
        };
        if let Some(&(_, key, weight)) = self.fonts.iter().find(|f| f.0 == id) {
            return (key, weight);
        }
        let name = base_name(dict);
        let lower = name.to_ascii_lowercase();
        let desc = descriptor(dict);
        let flags = desc.as_ref().and_then(|d| d.get::<u32>(b"Flags")).unwrap_or(0);
        let angle = desc.as_ref().and_then(|d| d.get::<f32>(b"ItalicAngle")).unwrap_or(0.0);
        let program = data();
        let bold = BOLD_NAMES.iter().any(|w| lower.contains(w) || program.as_ref().and_then(|f| f.postscript_name.as_ref()).is_some_and(|p| p.to_ascii_lowercase().contains(w)));
        // Fonts whose program says: its weight (400 when it doesn't, 700 when the name says
        // bold). A Type 1 font says nothing: 0, which leaves bold to the ink (the name's word is
        // in `FontInfo::bold`).
        let weight = match &program {
            Some(f) => f.weight.unwrap_or(if bold { 700 } else { 400 }).max(if bold { 700 } else { 0 }),
            None => 0,
        }
        .min(1000) as u16;
        let italic = flags & 64 != 0 || angle.abs() > 0.5 || program.as_ref().is_some_and(|f| f.is_italic) || ITALIC_NAMES.iter().any(|w| lower.contains(w)) || lower.ends_with("-it");
        let mono = flags & 1 != 0 || program.as_ref().is_some_and(|f| f.is_monospace) || MONO_NAMES.iter().any(|w| lower.contains(w));
        let key = ((id ^ (id >> 32)) as u32).max(1);
        self.fonts.push((id, key, weight));
        self.out.fonts.push(FontInfo { key, name, bold, italic, mono });
        (key, weight)
    }
}

/// Straight horizontal and vertical strokes, and thin filled bars, of `path` drawn with `t`.
fn rules(path: &BezPath, t: Affine, mode: &DrawMode, out: &mut Vec<Rect>) {
    let els = path.elements();
    if out.len() >= MAX_RULES || els.len() > 4096 {
        return;
    }
    let [a, b, c, d, ..] = t.as_coeffs();
    let scale = (a * d - b * c).abs().sqrt();
    let stroke = match mode {
        DrawMode::Stroke(s) | DrawMode::FillAndStroke(_, s) => Some((s.line_width as f64 * scale).max(0.1)),
        _ => None,
    };
    let fill = matches!(mode, DrawMode::Fill(_) | DrawMode::FillAndStroke(..));
    let mut sub: Vec<kurbo::Point> = Vec::new();
    let flush = |sub: &mut Vec<kurbo::Point>, out: &mut Vec<Rect>| {
        let pts: Vec<kurbo::Point> = sub.drain(..).map(|p| t * p).collect();
        if pts.len() < 2 {
            return;
        }
        let axis = |p: kurbo::Point, q: kurbo::Point| (p.y - q.y).abs() < 0.3 || (p.x - q.x).abs() < 0.3;
        if let Some(w) = stroke {
            for s in pts.windows(2) {
                let (p, q) = (s[0], s[1]);
                if axis(p, q) && (p - q).hypot() >= 4.0 && out.len() < MAX_RULES {
                    let r = KRect::from_points(p, q).inflate(w / 2.0, w / 2.0);
                    out.push(Rect::new(r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32));
                }
            }
        }
        if fill && (4..=5).contains(&pts.len()) && pts.windows(2).all(|s| axis(s[0], s[1])) {
            let r = pts.iter().fold(KRect::from_points(pts[0], pts[0]), |r, p| r.union_pt(*p));
            let (thin, long) = (r.width().min(r.height()), r.width().max(r.height()));
            if thin <= 3.0 && long >= 4.0 && out.len() < MAX_RULES {
                out.push(Rect::new(r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32));
            }
        }
    };
    for el in els {
        match *el {
            PathEl::MoveTo(p) => {
                flush(&mut sub, out);
                sub.push(p);
            }
            PathEl::LineTo(p) => sub.push(p),
            PathEl::ClosePath => {
                if let (Some(f), Some(l)) = (sub.first().copied(), sub.last().copied())
                    && f != l
                {
                    sub.push(f);
                }
                flush(&mut sub, out);
            }
            // A curve: not a rule; what came before it still can be.
            PathEl::QuadTo(..) | PathEl::CurveTo(..) => {
                flush(&mut sub, out);
            }
        }
    }
    flush(&mut sub, out);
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
    fn draw_path(&mut self, path: &BezPath, props: DrawProps<'a>, mode: &DrawMode) {
        self.charge();
        self.out.paths += 1;
        if self.styled {
            rules(path, props.transform, mode, &mut self.out.rules);
        }
    }
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        self.charge();
        let invisible = matches!(mode, DrawMode::Invisible);
        let vertical = run.writing_mode() == WritingMode::Vertical;
        let mcid = self.marked.iter().rev().find_map(|m| *m);
        // The run's font: its dictionary's name and descriptor, and its program's weight.
        let (font, weight) = if self.styled { self.font_of(run) } else { (0, 0) };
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
    let mut dev = Collect { out: PageContent::default(), calls: 0, styled, marked: Vec::new(), fonts: Vec::new(), seen: Vec::new() };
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
