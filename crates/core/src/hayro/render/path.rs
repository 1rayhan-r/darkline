use super::{Renderer, convert_fill_rule};
use hayro_interpret::{DrawMode, DrawProps, FillRule, StrokeProps};
use kurbo::{Affine, BezPath, Point, Rect, Shape};
use std::f64::consts::SQRT_2;

const MIN_DASH_PERIOD: f32 = 0.1;
/// Strokes with more dashes than this along their whole length are dashed where visible only.
const MAX_DASHES: f64 = 100_000.0;

/// The dashes of `path` (under `stroke`'s pattern and offset) in the stretches crossing `view`,
/// each stretch dashed from the phase it has along the whole path; curves flattened within
/// `tolerance`.
fn visible_dashes(path: &BezPath, stroke: &kurbo::Stroke, view: Rect, tolerance: f64) -> BezPath {
    let mut pieces: Vec<(f64, BezPath)> = Vec::new();
    let (mut start, mut last, mut along) = (Point::ZERO, Point::ZERO, 0.0);
    let mut open = false;
    let segment = |a: Point, b: Point, along: &mut f64, pieces: &mut Vec<(f64, BezPath)>, open: &mut bool| {
        let len = a.distance(b);
        if let Some((t0, t1)) = clip_line(a, b, view) {
            let (p0, p1) = (a.lerp(b, t0), a.lerp(b, t1));
            if *open && t0 == 0.0 {
                pieces.last_mut().expect("open piece").1.line_to(p1);
            } else {
                let mut piece = BezPath::new();
                piece.move_to(p0);
                piece.line_to(p1);
                pieces.push((*along + t0 * len, piece));
            }
            *open = t1 == 1.0;
        } else {
            *open = false;
        }
        *along += len;
    };
    kurbo::flatten(path.iter(), tolerance, |el| match el {
        kurbo::PathEl::MoveTo(p) => {
            (start, last, open) = (p, p, false);
        }
        kurbo::PathEl::LineTo(p) => {
            segment(last, p, &mut along, &mut pieces, &mut open);
            last = p;
        }
        kurbo::PathEl::ClosePath => {
            segment(last, start, &mut along, &mut pieces, &mut open);
            last = start;
        }
        _ => {}
    });
    let period: f64 = stroke.dash_pattern.iter().map(|d| d.abs()).sum();
    let mut out = BezPath::new();
    for (at, piece) in pieces {
        let phase = (stroke.dash_offset + at).rem_euclid(period);
        out.extend(kurbo::dash(piece.into_iter(), phase, &stroke.dash_pattern));
    }
    out
}

/// The part of the line from `a` to `b` inside `r`, as parameters (Liang–Barsky).
fn clip_line(a: Point, b: Point, r: Rect) -> Option<(f64, f64)> {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [(-dx, a.x - r.x0), (dx, r.x1 - a.x), (-dy, a.y - r.y0), (dy, r.y1 - a.y)] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0.0 { t0 = t0.max(t) } else { t1 = t1.min(t) }
        }
    }
    (t0 < t1).then_some((t0, t1))
}

impl Renderer<'_> {
    pub(super) fn set_stroke_properties(&mut self, stroke_props: &StrokeProps, is_text: bool) {
        let threshold = if is_text { 0.25 } else { 1.0 };

        // Best-effort attempt to ensure a line width of at least 1.0, as required by the PDF
        // specification. If we are stroking text, we reduce the threshold as it will otherwise
        // lead to very bold-looking text at low resolutions.
        let min_factor = max_factor(self.ctx.transform());
        let mut line_width = stroke_props.line_width.max(0.01 / min_factor);
        let transformed_width = line_width * min_factor;

        // Only enforce line width if not inside of pattern or type 3 glyph.
        if transformed_width < threshold && !self.inside_pattern && !self.in_type3_glyph {
            line_width /= transformed_width;
            line_width *= threshold;
        }

        // At a device width of at most one pixel, round caps and joins are indistinguishable
        // from square caps and bevel joins, which are much cheaper to construct.
        let is_thin = transformed_width <= 1.0;
        let cap = match stroke_props.line_cap {
            kurbo::Cap::Round if is_thin => kurbo::Cap::Square,
            cap => cap,
        };
        let join = match stroke_props.line_join {
            kurbo::Join::Round if is_thin => kurbo::Join::Bevel,
            join => join,
        };

        let dash_period: f32 = stroke_props.dash_array.iter().map(|n| n.abs()).sum();
        let dash_pattern = if dash_period * min_factor >= MIN_DASH_PERIOD {
            stroke_props.dash_array.iter().map(|n| *n as f64).collect()
        } else {
            kurbo::Dashes::new()
        };

        let stroke = kurbo::Stroke {
            width: line_width as f64,
            join,
            miter_limit: stroke_props.miter_limit as f64,
            start_cap: cap,
            end_cap: cap,
            dash_pattern,
            dash_offset: stroke_props.dash_offset as f64,
        };

        self.ctx.set_stroke(stroke);
    }

    pub(super) fn stroke_path(
        &mut self,
        path: &BezPath,
        props: DrawProps<'_>,
        stroke_props: &StrokeProps,
        is_text: bool,
    ) {
        self.apply_draw_props(&props);
        self.set_stroke_properties(stroke_props, is_text);

        let stroke = self.ctx.stroke();
        let extent = stroke.width / 2.0 * stroke.miter_limit.max(SQRT_2);
        let bbox = path.control_box().inflate(extent, extent);
        if self.misses_target(props.transform.transform_rect_bbox(bbox)) {
            return;
        }

        // A dash pattern with more dashes along the path than the limit is dashed only where the
        // path crosses the target, each stretch from its own phase, and stroked solid.
        let dashed;
        let mut path = path;
        if !self.ctx.stroke().dash_pattern.is_empty()
            && let Some(visible) = self.bounded_dashes(path, props.transform, extent)
        {
            dashed = visible;
            path = &dashed;
        }

        let clip_path = self.set_paint(&props.paint, || path.bounding_box(), true);
        if let Some(clip_path) = clip_path.as_ref() {
            self.push_clip_path_inner(clip_path, FillRule::NonZero);
        }
        if let Some(outline) = single_segment_outline(path, self.ctx.stroke()) {
            self.ctx.set_fill_rule(convert_fill_rule(FillRule::NonZero));
            self.ctx.fill_path(&outline);
        } else {
            self.ctx.stroke_path(path);
        }
        if clip_path.is_some() {
            self.ctx.pop_clip();
        }
    }

    pub(super) fn fill_path(&mut self, path: &BezPath, props: DrawProps<'_>, fill_rule: FillRule) {
        self.ctx.set_fill_rule(convert_fill_rule(fill_rule));
        self.apply_draw_props(&props);

        let clip_path = self.set_paint(&props.paint, || path.bounding_box(), false);
        if let Some(clip_path) = clip_path.as_ref() {
            self.push_clip_path_inner(clip_path, fill_rule);
        }

        self.ctx.fill_path(path);

        if clip_path.is_some() {
            self.ctx.pop_clip();
        }
    }

    pub(super) fn draw_path<'a>(
        &mut self,
        path: &BezPath,
        props: DrawProps<'a>,
        draw_mode: &DrawMode,
    ) {
        match draw_mode {
            DrawMode::Fill(f) => {
                Self::fill_path(self, path, props, *f);
            }
            DrawMode::Stroke(s) => {
                Self::stroke_path(self, path, props, s, false);
            }
            DrawMode::FillAndStroke(f, s) => {
                Self::fill_path(self, path, props.clone(), *f);
                Self::stroke_path(self, path, props, s, false);
            }
            DrawMode::Invisible => {}
        }
    }

    pub(super) fn draw_rect<'a>(
        &mut self,
        rect: &Rect,
        props: DrawProps<'a>,
        draw_mode: &DrawMode,
    ) {
        match draw_mode {
            DrawMode::Fill(fill_rule) => {
                self.ctx.set_fill_rule(convert_fill_rule(*fill_rule));
                self.apply_draw_props(&props);

                let clip_path = self.set_paint(&props.paint, || *rect, false);
                if let Some(clip_path) = clip_path.as_ref() {
                    self.push_clip_path_inner(clip_path, *fill_rule);
                }

                self.ctx.fill_rect(rect);

                if clip_path.is_some() {
                    self.ctx.pop_clip();
                }
            }
            DrawMode::Stroke(s) => {
                let path = rect.to_path(0.1);
                Self::stroke_path(self, &path, props, s, false);
            }
            DrawMode::FillAndStroke(fill_rule, stroke_props) => {
                self.draw_rect(rect, props.clone(), &DrawMode::Fill(*fill_rule));
                let path = rect.to_path(0.1);
                Self::stroke_path(self, &path, props, stroke_props, false);
            }
            DrawMode::Invisible => {}
        }
    }

    /// The visible dashes of a stroke with more than `MAX_DASHES` along it, with the stroke set
    /// solid to draw them; none for a stroke within the limit.
    #[inline(never)]
    fn bounded_dashes(&mut self, path: &BezPath, transform: Affine, extent: f64) -> Option<BezPath> {
        let stroke = self.ctx.stroke();
        let period: f64 = stroke.dash_pattern.iter().map(|d| d.abs()).sum();
        // The control polygon's length: at least the path's, and cheap.
        let length: f64 = path
            .segments()
            .map(|s| match s {
                kurbo::PathSeg::Line(l) => l.p0.distance(l.p1),
                kurbo::PathSeg::Quad(q) => q.p0.distance(q.p1) + q.p1.distance(q.p2),
                kurbo::PathSeg::Cubic(c) => c.p0.distance(c.p1) + c.p1.distance(c.p2) + c.p2.distance(c.p3),
            })
            .sum();
        if !(period > 0.0 && length / period > MAX_DASHES) {
            return None;
        }
        let inv = Some(transform.inverse()).filter(|i| i.determinant().is_finite() && i.determinant() != 0.0)?;
        let target = Rect::new(0.0, 0.0, self.ctx.width() as f64, self.ctx.height() as f64);
        let view = inv.transform_rect_bbox(target).inflate(extent, extent);
        let tolerance = 0.25 * inv.as_coeffs()[..4].iter().map(|c| c.abs()).fold(0.0, f64::max).max(1e-9);
        let visible = visible_dashes(path, stroke, view, tolerance);
        let mut solid = stroke.clone();
        solid.dash_pattern = kurbo::Dashes::new();
        self.ctx.set_stroke(solid);
        Some(visible)
    }
}

pub(crate) fn max_factor(transform: &Affine) -> f32 {
    let scale_skew_transform = {
        let c = transform.as_coeffs();
        Affine::new([c[0], c[1], c[2], c[3], 0.0, 0.0])
    };

    let x_advance = scale_skew_transform * Point::new(1.0, 0.0);
    let y_advance = scale_skew_transform * Point::new(0.0, 1.0);

    x_advance
        .to_vec2()
        .length()
        .max(y_advance.to_vec2().length()) as f32
}

fn single_segment_outline(path: &BezPath, stroke: &kurbo::Stroke) -> Option<BezPath> {
    use kurbo::{Cap, PathEl};

    if !stroke.dash_pattern.is_empty() || stroke.start_cap != stroke.end_cap {
        return None;
    }

    let (p0, p1) = match path.elements() {
        [PathEl::MoveTo(p0), PathEl::LineTo(p1)] => (*p0, *p1),
        _ => return None,
    };

    let d = p1 - p0;
    let len = d.hypot();
    if len <= 0.0 || !len.is_finite() {
        return None;
    }

    let half = 0.5 * stroke.width;
    let dir = d / len;
    let n = kurbo::Vec2::new(-dir.y, dir.x) * half;
    let (a, b) = match stroke.start_cap {
        Cap::Butt => (p0, p1),
        Cap::Square => (p0 - dir * half, p1 + dir * half),
        Cap::Round => return None,
    };

    Some(BezPath::from_vec(vec![
        PathEl::MoveTo(a + n),
        PathEl::LineTo(b + n),
        PathEl::LineTo(b - n),
        PathEl::LineTo(a - n),
        PathEl::ClosePath,
    ]))
}

#[cfg(test)]
mod tests {
    use crate::{CancelToken, Document, RenderRequest};

    /// A one-page PDF (200 × 200) with `content`.
    fn page(content: &str) -> Vec<u8> {
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R >>".to_string(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        ];
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = vec![];
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f\r\n", objs.len() + 1).as_bytes());
        for o in offsets {
            out.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF", objs.len() + 1).as_bytes());
        out
    }

    #[test]
    fn a_line_of_millions_of_dashes_is_dashed_where_it_shows() {
        // 19 million dashes, almost all off the page; and the same line ending just past it.
        let render = |c: &str| Document::from_bytes(page(c), None).unwrap().render(&RenderRequest::page(0, 2.0), &CancelToken::new()).unwrap();
        let t = std::time::Instant::now();
        let long = render("0 G 1 w [3 1] 1.5 d 100 150 m 100 -75697008 l S");
        // Dashing all of it takes seconds (and, at the file's own scale, gigabytes).
        assert!(t.elapsed().as_millis() < 1500 && !long.truncated, "{:?}", t.elapsed());
        let short = render("0 G 1 w [3 1] 1.5 d 100 150 m 100 -10 l S");
        assert!(long.data == short.data, "the visible dashes are where they'd be");
        assert!(long.data.chunks_exact(4).any(|p| p[0] < 128));
    }

    #[test]
    fn a_dash_pattern_finer_than_a_pixel_strokes_solid() {
        // A 10,000 pt line dashed every 0.002 pt: five million dashes, or one solid line.
        let content = "0 0 0 RG 2 w [0.001 0.001] 0 d 0 50 m 10000 50 l S";
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R >>".to_string(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        ];
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = vec![];
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f\r\n", objs.len() + 1).as_bytes());
        for o in offsets {
            out.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF", objs.len() + 1).as_bytes());
        let doc = Document::from_bytes(out, None).unwrap();
        let bm = doc.render(&RenderRequest::page(0, 1.0), &CancelToken::new()).unwrap();
        assert!(!bm.truncated);
        for x in [5u32, 50, 95] {
            assert_eq!(&bm.data[((50 * bm.width + x) * 4) as usize..][..3], [0, 0, 0], "x {x}");
        }
    }
}
