//! Print a page's display list operations (debugging the GPU replay).
//!   cargo run --release -p reader-render-gpu --example dump_list -- FILE [PAGE] [SCALE]

use reader_core::Document;
use reader_core::display::vello_cpu::kurbo::{Affine, BezPath, Rect, Stroke};
use reader_core::display::vello_cpu::peniko::{BlendMode, Fill};
use reader_core::display::vello_cpu::{PaintType, Tint};
use reader_core::display::{ListOptions, Sink};

struct Dump(usize);

impl Dump {
    fn p(&self, s: String) {
        println!("{}{s}", "  ".repeat(self.0));
    }
}

impl Sink for Dump {
    fn set_transform(&mut self, t: Affine) { self.p(format!("transform {:?}", t.as_coeffs())) }
    fn set_fill_rule(&mut self, f: Fill) { self.p(format!("fill rule {f:?}")) }
    fn set_paint(&mut self, p: &PaintType) {
        let s = match p { PaintType::Solid(c) => format!("solid {:?}", c.to_rgba8()), PaintType::Gradient(g) => format!("gradient {:?}", g.kind), PaintType::Image(i) => format!("image {:?}", i.sampler) };
        self.p(format!("paint {s}"))
    }
    fn set_paint_transform(&mut self, t: Affine) { self.p(format!("paint transform {:?}", t.as_coeffs())) }
    fn set_stroke(&mut self, s: &Stroke) { self.p(format!("stroke width {}", s.width)) }
    fn set_blend_mode(&mut self, b: BlendMode) { self.p(format!("blend {b:?}")) }
    fn set_tint(&mut self, t: Option<Tint>) { self.p(format!("tint {t:?}")) }
    fn set_aliasing_threshold(&mut self, a: Option<u8>) { self.p(format!("aliasing {a:?}")) }
    fn reset_state(&mut self) { self.p("reset".into()) }
    fn fill_path(&mut self, p: &BezPath) { self.p(format!("fill path ({} els)", p.elements().len())) }
    fn stroke_path(&mut self, p: &BezPath) { self.p(format!("stroke path ({} els)", p.elements().len())) }
    fn fill_rect(&mut self, r: &Rect) { self.p(format!("fill rect {r:?}")) }
    fn push_clip_path(&mut self, p: &BezPath) { self.p(format!("push clip path ({} els)", p.elements().len())); self.0 += 1 }
    fn push_clip_rect(&mut self, r: &Rect) { self.p(format!("push clip rect {r:?}")); self.0 += 1 }
    fn pop_clip(&mut self) { self.0 -= 1; self.p("pop clip".into()) }
    fn push_layer(&mut self, clip: Option<&BezPath>, blend: Option<BlendMode>, opacity: Option<f32>) {
        self.p(format!("push layer clip {} blend {blend:?} opacity {opacity:?}", clip.is_some()));
        self.0 += 1
    }
    fn pop_layer(&mut self) { self.0 -= 1; self.p("pop layer".into()) }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let doc = Document::open(&a[1]).expect("open");
    let page = a.get(2).and_then(|s| s.parse::<usize>().ok()).unwrap_or(1) - 1;
    let scale = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    match doc.display_list(page, scale, ListOptions::default()) {
        Some(list) => list.replay(&mut Dump(0), None),
        None => println!("no display list"),
    }
}
