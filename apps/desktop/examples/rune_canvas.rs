//! Rune's own vector shapes as a PDF page renderer: what of a page they can express, and what a
//! page costs. A page's display list becomes one `rune::canvas` (fills as `Area`s, triangulated
//! once; strokes as polylines); everything Rune has no primitive for is counted and left out.
//!
//!   cargo run --release -p reader-desktop --example rune_canvas -- FILE [PAGE] \
//!       [--snap out.png --settle | --script pinch.json --frames N --fps 120] --size 1180x860 --scale 2
//!
//! Prints conversion time and coverage on stderr; Rune's headless runner prints frame times.

use reader_core::display::vello_cpu::kurbo::{Affine, BezPath, Cap, PathEl, Rect, Stroke};
use reader_core::display::vello_cpu::peniko::{BlendMode, Compose, Fill, Mix};
use reader_core::display::vello_cpu::{PaintType, Tint};
use reader_core::display::{ListOptions, Sink};
use reader_core::Document;
use rune::{Area, AppSpec, Color, Cx, El, FillRule, LineCap, Live, MagnifyEvent, Path, Shape, canvas, el};
use std::collections::BTreeMap;
use std::time::Instant;

/// Records into a Rune shape in page points.
struct Conv {
    shape: Shape,
    /// List device space to page points.
    to_pt: Affine,
    t: Affine,
    fill: Fill,
    color: Option<Color>,
    stroke: Stroke,
    blend: BlendMode,
    depth_clip: usize,
    missing: BTreeMap<&'static str, usize>,
    fills: usize,
    strokes: usize,
    segments: usize,
}

impl Conv {
    fn miss(&mut self, what: &'static str) {
        *self.missing.entry(what).or_default() += 1;
    }
    fn path(&mut self, p: &BezPath) -> Path {
        let t = self.to_pt * self.t;
        let mut out = Path::new();
        let pt = |p: reader_core::display::vello_cpu::kurbo::Point| {
            let q = t * p;
            [q.x as f32, q.y as f32]
        };
        for el in p.elements() {
            out = match *el {
                PathEl::MoveTo(a) => out.move_to(pt(a)),
                PathEl::LineTo(a) => out.line_to(pt(a)),
                PathEl::QuadTo(c, a) => out.quad_to(pt(c), pt(a)),
                PathEl::CurveTo(c1, c2, a) => out.cubic_to(pt(c1), pt(c2), pt(a)),
                PathEl::ClosePath => out.close(),
            };
            self.segments += 1;
        }
        out
    }
    fn check_blend(&mut self) {
        if self.blend.mix != Mix::Normal || self.blend.compose != Compose::SrcOver {
            self.miss("blend mode on a draw");
        }
    }
}

fn color(c: reader_core::display::vello_cpu::peniko::color::AlphaColor<reader_core::display::vello_cpu::peniko::color::Srgb>) -> Color {
    let [r, g, b, a] = c.components;
    Color { r, g, b, a }
}

impl Sink for Conv {
    fn set_transform(&mut self, t: Affine) {
        self.t = t;
    }
    fn set_fill_rule(&mut self, f: Fill) {
        self.fill = f;
    }
    fn set_paint(&mut self, p: &PaintType) {
        self.color = match p {
            PaintType::Solid(c) => Some(color(*c)),
            PaintType::Gradient(g) => {
                self.miss("gradient paint on a path (drawn with its first stop's colour)");
                g.stops.first().map(|s| color(s.color.to_alpha_color()))
            }
            PaintType::Image(_) => {
                self.miss("image paint (left out)");
                None
            }
        };
    }
    fn set_paint_transform(&mut self, _t: Affine) {}
    fn set_stroke(&mut self, s: &Stroke) {
        self.stroke = s.clone();
    }
    fn set_blend_mode(&mut self, b: BlendMode) {
        self.blend = b;
    }
    fn set_tint(&mut self, t: Option<Tint>) {
        if t.is_some() {
            self.miss("tinted image (glyph bitmap or stencil)");
        }
    }
    fn set_aliasing_threshold(&mut self, _a: Option<u8>) {}
    fn reset_state(&mut self) {
        self.t = Affine::IDENTITY;
        self.color = Some(Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 });
        self.blend = BlendMode::default();
    }
    fn fill_path(&mut self, p: &BezPath) {
        self.check_blend();
        let Some(c) = self.color else { return };
        let path = self.path(p);
        let rule = if self.fill == Fill::EvenOdd { FillRule::EvenOdd } else { FillRule::NonZero };
        let area = Area::new(&path, rule);
        self.shape = std::mem::take(&mut self.shape).fill_area(&area, c);
        self.fills += 1;
    }
    fn stroke_path(&mut self, p: &BezPath) {
        self.check_blend();
        let Some(c) = self.color else { return };
        let s = self.stroke.clone();
        if !s.dash_pattern.is_empty() {
            self.miss("dashed stroke (drawn solid)");
        }
        if s.start_cap == Cap::Square {
            self.miss("square cap (drawn butt)");
        }
        if !matches!(s.join, reader_core::display::vello_cpu::kurbo::Join::Round) && s.start_cap != Cap::Round {
            self.miss("miter/bevel join (joints left open)");
        }
        let [a, b, cc, d, _, _] = (self.to_pt * self.t).as_coeffs();
        let width = (s.width * (a * d - b * cc).abs().sqrt()) as f32;
        let cap = if s.start_cap == Cap::Round { LineCap::Round } else { LineCap::Butt };
        let path = self.path(p);
        self.shape = std::mem::take(&mut self.shape).stroke_path(&path, width.max(0.05), cap, c);
        self.strokes += 1;
    }
    fn fill_rect(&mut self, r: &Rect) {
        let mut p = BezPath::new();
        p.move_to((r.x0, r.y0));
        p.line_to((r.x1, r.y0));
        p.line_to((r.x1, r.y1));
        p.line_to((r.x0, r.y1));
        p.close_path();
        self.fill_path(&p);
    }
    fn push_clip_path(&mut self, _p: &BezPath) {
        self.miss("clip path (ignored)");
        self.depth_clip += 1;
    }
    fn push_clip_rect(&mut self, _r: &Rect) {
        self.miss("clip rect inside a shape (ignored)");
        self.depth_clip += 1;
    }
    fn pop_clip(&mut self) {
        self.depth_clip -= 1;
    }
    fn push_layer(&mut self, _clip: Option<&BezPath>, blend: Option<BlendMode>, opacity: Option<f32>) {
        if blend.is_some_and(|b| b.mix != Mix::Normal) {
            self.miss("blend-mode group (drawn normal)");
        }
        if opacity.is_some_and(|o| o < 1.0) {
            self.miss("group opacity (ignored)");
        }
        self.miss("transparency group / layer");
    }
    fn pop_layer(&mut self) {}
}

struct State {
    shape: Shape,
    size: (f32, f32),
    zoom: Live<f32>,
}

fn view(s: &State, _cx: &mut Cx<State>) -> El {
    el().w_full().h_full().fill(Color { r: 0.9, g: 0.9, b: 0.91, a: 1.0 }).clip_soft(0.0)
        .on_magnify(|s: &mut State, e: MagnifyEvent, tx: &mut rune::Tx| {
            s.zoom.set((s.zoom.get() * (1.0 + e.delta)).clamp(0.1, 64.0));
            tx.live_only();
            true
        })
        .child(
            el().absolute(0.0, 0.0).origin(0.0, 0.0).live_scale(&s.zoom)
                .child(canvas(s.shape.clone()).size(s.size.0, s.size.1).fill(Color::WHITE)),
        )
}

fn main() {
    let args: Vec<String> = rune::extra_args().iter().cloned().collect();
    let file = args.iter().find(|a| a.ends_with(".pdf")).expect("a PDF");
    let page: usize = args.iter().find_map(|a| a.parse::<usize>().ok()).unwrap_or(1) - 1;
    let doc = Document::open(file).expect("open");
    let size = doc.page_size(page).unwrap();
    let scale = 2.0;
    let t = Instant::now();
    let list = doc.display_list(page, scale, ListOptions::default()).expect("a display list");
    let record_ms = t.elapsed().as_secs_f64() * 1e3;
    let t = Instant::now();
    let mut conv = Conv {
        shape: Shape::new(),
        to_pt: Affine::scale(1.0 / scale as f64),
        t: Affine::IDENTITY,
        fill: Fill::NonZero,
        color: Some(Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 }),
        stroke: Stroke::default(),
        blend: BlendMode::default(),
        depth_clip: 0,
        missing: BTreeMap::new(),
        fills: 0,
        strokes: 0,
        segments: 0,
    };
    list.replay(&mut conv, None);
    let convert_ms = t.elapsed().as_secs_f64() * 1e3;
    eprintln!(
        "rune_canvas: {file} p{}: list {record_ms:.0} ms, to Rune shape (flatten + triangulate) {convert_ms:.0} ms; {} ops in the list, {} fills, {} strokes, {} path elements",
        page + 1, list.ops(), conv.fills, conv.strokes, conv.segments
    );
    for (what, n) in &conv.missing {
        eprintln!("rune_canvas:   not expressible: {what}: {n}");
    }
    let fit = 1180.0 / size.w.max(1.0);
    let state = State { shape: conv.shape, size: (size.w, size.h), zoom: Live::new(fit) };
    *STATE.lock().unwrap() = Some(state);
    rune::App::new(AppSpec::new("rune-canvas", (1180.0, 860.0), init, view)).run();
}

static STATE: std::sync::Mutex<Option<State>> = std::sync::Mutex::new(None);

fn init() -> State {
    STATE.lock().unwrap().take().unwrap()
}
