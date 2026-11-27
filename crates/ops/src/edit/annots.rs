//! Markup annotations: highlight, underline and strike-through on text, notes, freehand ink,
//! rectangles and arrows. They're written as standard PDF annotations with an appearance stream,
//! so every reader draws them as they look here, and read back, changed and removed. Page space
//! throughout (points from the displayed page's top-left, y down), as everywhere in the editor.

use super::{EditDoc, PageGeom, rect_of, rect_obj, real};
use crate::pdf::{Data, Dict, Obj, Ref, StreamObj};
use crate::util::{decode_text, encode_text, invalid};
use kurbo::{Affine, Point};
use reader_core::Result;
use std::fmt::Write;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Shape {
    /// Text marks: one page-space rectangle per line of marked text.
    Highlight(Vec<[f64; 4]>),
    Underline(Vec<[f64; 4]>),
    StrikeOut(Vec<[f64; 4]>),
    /// A note's icon, by its top-left corner (the note's text is the markup's `contents`).
    Note([f64; 2]),
    /// Freehand strokes.
    Ink(Vec<Vec<[f64; 2]>>),
    /// A rectangle's outline.
    Square([f64; 4]),
    /// An arrow from its tail to its head.
    Arrow([f64; 2], [f64; 2]),
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Markup {
    pub shape: Shape,
    /// RGB, 0..1.
    pub color: [f64; 3],
    /// 0..1: highlights are usually translucent, the rest opaque.
    pub opacity: f64,
    /// Line width in points, for ink, rectangles and arrows (text marks take theirs from the
    /// text's height).
    pub width: f64,
    pub contents: Option<String>,
}

/// An annotation on a page, as the editor sees it.
#[derive(Clone, Debug)]
pub struct PageAnnot {
    pub annot: Ref,
    pub subtype: String,
    /// Its rectangle, in page space.
    pub rect: [f64; 4],
    /// What it is, for the kinds the editor makes (any other kind can only be removed).
    pub markup: Option<Markup>,
}

/// A note icon's side, in points.
pub const NOTE: f64 = 20.0;

/// A unique name (`/NM`) and the current time as a PDF date, for a new annotation's operation.
/// They live in the operation, so undo and redo rebuild the same objects.
pub fn stamp() -> (String, String) {
    let mut b = [0u8; 8];
    let _ = getrandom::fill(&mut b);
    (format!("reader-{}", b.iter().map(|x| format!("{x:02x}")).collect::<String>()), super::pages::now_pdf_date())
}

fn subtype(s: &Shape) -> &'static [u8] {
    match s {
        Shape::Highlight(_) => b"Highlight",
        Shape::Underline(_) => b"Underline",
        Shape::StrikeOut(_) => b"StrikeOut",
        Shape::Note(_) => b"Text",
        Shape::Ink(_) => b"Ink",
        Shape::Square(_) => b"Square",
        Shape::Arrow(..) => b"Line",
    }
}

fn head_len(w: f64) -> f64 {
    (w * 4.0).max(8.0)
}

/// The page-space area a markup draws in.
pub fn bounds(m: &Markup) -> [f64; 4] {
    let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    let mut add = |p: [f64; 2]| {
        b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
    };
    let pad = match &m.shape {
        Shape::Highlight(rs) | Shape::Underline(rs) | Shape::StrikeOut(rs) => {
            rs.iter().for_each(|r| {
                add([r[0], r[1]]);
                add([r[2], r[3]]);
            });
            1.0
        }
        Shape::Note(at) => {
            add(*at);
            add([at[0] + NOTE, at[1] + NOTE]);
            0.0
        }
        Shape::Ink(strokes) => {
            strokes.iter().flatten().for_each(|p| add(*p));
            m.width / 2.0 + 1.0
        }
        // Exactly half the line: the outline's middle is the shape (read back that way).
        Shape::Square(r) => {
            add([r[0], r[1]]);
            add([r[2], r[3]]);
            m.width / 2.0
        }
        Shape::Arrow(a, h) => {
            add(*a);
            add(*h);
            head_len(m.width) + m.width
        }
    };
    [b[0] - pad, b[1] - pad, b[2] + pad, b[3] + pad]
}

fn empty(s: &Shape) -> bool {
    match s {
        Shape::Highlight(r) | Shape::Underline(r) | Shape::StrikeOut(r) => r.is_empty(),
        Shape::Ink(s) => s.iter().all(|s| s.is_empty()),
        _ => false,
    }
}

/// The corners of a page-space rectangle, top-left, top-right, bottom-left, bottom-right (the
/// order writers use for QuadPoints).
fn corners(r: &[f64; 4]) -> [[f64; 2]; 4] {
    [[r[0], r[1]], [r[2], r[1]], [r[0], r[3]], [r[2], r[3]]]
}

/// What draws the markup, in user space (`u` maps page space to it), with `/G0` its opacity.
fn appearance(m: &Markup, u: &dyn Fn([f64; 2]) -> [f64; 2]) -> String {
    let mut s = String::from("/G0 gs\n");
    let [r, g, b] = m.color;
    let p = |s: &mut String, q: [f64; 2], op: &str| {
        let q = u(q);
        let _ = writeln!(s, "{:.2} {:.2} {op}", q[0], q[1]);
    };
    let path = |s: &mut String, pts: &[[f64; 2]], close: bool| {
        for (i, q) in pts.iter().enumerate() {
            p(s, *q, if i == 0 { "m" } else { "l" });
        }
        if close {
            s.push_str("h\n");
        }
    };
    match &m.shape {
        Shape::Highlight(rs) => {
            let _ = writeln!(s, "{r:.3} {g:.3} {b:.3} rg");
            for rect in rs {
                let [tl, tr, bl, br] = corners(rect);
                path(&mut s, &[tl, tr, br, bl], true);
            }
            s.push_str("f\n");
        }
        Shape::Underline(rs) | Shape::StrikeOut(rs) => {
            let _ = writeln!(s, "{r:.3} {g:.3} {b:.3} RG");
            for rect in rs {
                let h = rect[3] - rect[1];
                let y = if matches!(m.shape, Shape::Underline(_)) { rect[3] - h * 0.08 } else { (rect[1] + rect[3]) / 2.0 };
                let _ = writeln!(s, "{:.2} w", (h / 14.0).max(0.75));
                path(&mut s, &[[rect[0], y], [rect[2], y]], false);
                s.push_str("S\n");
            }
        }
        Shape::Note(at) => {
            // A page with a folded corner and three lines of text.
            let [x, y] = *at;
            let n = NOTE;
            let _ = writeln!(s, "{r:.3} {g:.3} {b:.3} rg 0.2 0.2 0.2 RG 0.6 w 1 j");
            path(&mut s, &[[x + 2.0, y + 1.0], [x + n - 6.0, y + 1.0], [x + n - 2.0, y + 5.0], [x + n - 2.0, y + n - 1.0], [x + 2.0, y + n - 1.0]], true);
            s.push_str("B\n");
            for k in 0..3 {
                let ly = y + 7.0 + 3.5 * k as f64;
                path(&mut s, &[[x + 5.0, ly], [x + n - 5.0, ly]], false);
            }
            s.push_str("S\n");
        }
        Shape::Ink(strokes) => {
            let _ = writeln!(s, "{r:.3} {g:.3} {b:.3} RG {:.2} w 1 J 1 j", m.width);
            for st in strokes.iter().filter(|st| !st.is_empty()) {
                // A single point is a dot: a zero-length round-capped segment.
                let pts: Vec<[f64; 2]> = if st.len() == 1 { vec![st[0], st[0]] } else { st.clone() };
                path(&mut s, &pts, false);
            }
            s.push_str("S\n");
        }
        Shape::Square(rect) => {
            let _ = writeln!(s, "{r:.3} {g:.3} {b:.3} RG {:.2} w 0 j", m.width);
            let [tl, tr, bl, br] = corners(rect);
            path(&mut s, &[tl, tr, br, bl], true);
            s.push_str("S\n");
        }
        Shape::Arrow(a, h) => {
            let _ = writeln!(s, "{r:.3} {g:.3} {b:.3} RG {:.2} w 1 J 1 j", m.width);
            path(&mut s, &[*a, *h], false);
            let (dx, dy) = (a[0] - h[0], a[1] - h[1]);
            let len = (dx * dx + dy * dy).sqrt().max(1e-6);
            let (ux, uy) = (dx / len, dy / len);
            let l = head_len(m.width);
            let (c, sn) = (30f64.to_radians().cos(), 30f64.to_radians().sin());
            let w1 = [h[0] + l * (ux * c - uy * sn), h[1] + l * (ux * sn + uy * c)];
            let w2 = [h[0] + l * (ux * c + uy * sn), h[1] + l * (-ux * sn + uy * c)];
            path(&mut s, &[w1, *h, w2], false);
            s.push_str("S\n");
        }
    }
    s
}

fn color_of(d: &EditDoc, a: &Dict) -> Option<[f64; 3]> {
    let v: Vec<f64> = d.dget(a, b"C")?.as_array()?.iter().filter_map(|x| d.resolve(x).as_f64()).collect();
    match v.as_slice() {
        [g] => Some([*g; 3]),
        [r, g, b] => Some([*r, *g, *b]),
        [c, m, y, k] => Some([(1.0 - c) * (1.0 - k), (1.0 - m) * (1.0 - k), (1.0 - y) * (1.0 - k)]),
        _ => None,
    }
}

fn numbers(d: &EditDoc, o: &Obj) -> Vec<f64> {
    d.resolve(o).as_array().map(|a| a.iter().filter_map(|x| d.resolve(x).as_f64()).collect()).unwrap_or_default()
}

/// The markup an annotation is, for the kinds the editor makes.
fn markup_of(d: &EditDoc, g: &PageGeom, a: &Dict) -> Option<Markup> {
    let t = g.to_page();
    let pg = |x: f64, y: f64| {
        let q = t * Point::new(x, y);
        [q.x, q.y]
    };
    let quads = || -> Vec<[f64; 4]> {
        numbers(d, a.get(b"QuadPoints").unwrap_or(&Obj::Null))
            .as_chunks::<8>()
            .0
            .iter()
            .map(|c| {
                let ps = [pg(c[0], c[1]), pg(c[2], c[3]), pg(c[4], c[5]), pg(c[6], c[7])];
                let xs = ps.map(|p| p[0]);
                let ys = ps.map(|p| p[1]);
                [xs.into_iter().fold(f64::INFINITY, f64::min), ys.into_iter().fold(f64::INFINITY, f64::min), xs.into_iter().fold(f64::NEG_INFINITY, f64::max), ys.into_iter().fold(f64::NEG_INFINITY, f64::max)]
            })
            .collect()
    };
    let width = d.dget(a, b"BS").and_then(|bs| bs.as_dict().and_then(|b| d.dget(b, b"W")).and_then(|w| w.as_f64())).unwrap_or(1.0);
    let rect = rect_of(d, a.get(b"Rect")?).map(|r| g_rect(g, r))?;
    let shape = match a.name(b"Subtype")? {
        b"Highlight" => Shape::Highlight(quads()),
        b"Underline" => Shape::Underline(quads()),
        b"StrikeOut" => Shape::StrikeOut(quads()),
        b"Text" => Shape::Note([rect[0], rect[1]]),
        b"Ink" => Shape::Ink(
            d.dget(a, b"InkList")?.as_array()?.iter().map(|st| numbers(d, st).as_chunks::<2>().0.iter().map(|c| pg(c[0], c[1])).collect()).collect(),
        ),
        b"Square" => {
            let h = width / 2.0;
            Shape::Square([rect[0] + h, rect[1] + h, rect[2] - h, rect[3] - h])
        }
        b"Line" => {
            let ends = d.dget(a, b"LE").and_then(|le| le.as_array().cloned()).unwrap_or_default();
            if !ends.get(1).and_then(|e| d.resolve(e).as_name().map(|n| n.ends_with(b"Arrow"))).unwrap_or(false) {
                return None;
            }
            let l = numbers(d, a.get(b"L")?);
            if l.len() < 4 {
                return None;
            }
            Shape::Arrow(pg(l[0], l[1]), pg(l[2], l[3]))
        }
        _ => return None,
    };
    let text_mark = matches!(shape, Shape::Highlight(_) | Shape::Underline(_) | Shape::StrikeOut(_));
    let opacity = d.dget(a, b"CA").and_then(|o| o.as_f64()).unwrap_or(1.0);
    let contents = match d.dget(a, b"Contents") {
        Some(Obj::Str(s)) => Some(decode_text(&s)).filter(|s| !s.is_empty()),
        _ => None,
    };
    let default = if text_mark { [1.0, 0.85, 0.0] } else { [0.0; 3] };
    Some(Markup { shape, color: color_of(d, a).unwrap_or(default), opacity, width, contents })
}

/// A user-space rectangle in page space.
pub(crate) fn page_rect(g: &PageGeom, r: [f64; 4]) -> [f64; 4] {
    g_rect(g, r)
}

fn g_rect(g: &PageGeom, r: [f64; 4]) -> [f64; 4] {
    let t: Affine = g.to_page();
    let ps = [(r[0], r[1]), (r[2], r[1]), (r[0], r[3]), (r[2], r[3])].map(|(x, y)| t * Point::new(x, y));
    let xs = ps.map(|p| p.x);
    let ys = ps.map(|p| p.y);
    [xs.into_iter().fold(f64::INFINITY, f64::min), ys.into_iter().fold(f64::INFINITY, f64::min), xs.into_iter().fold(f64::NEG_INFINITY, f64::max), ys.into_iter().fold(f64::NEG_INFINITY, f64::max)]
}

/// The page's annotation list, and the array object holding it when it is one.
fn annots(d: &EditDoc, page: Ref) -> (Option<Ref>, Vec<Obj>) {
    let Some(pd) = d.get_dict(page) else { return (None, vec![]) };
    match pd.get(b"Annots") {
        Some(Obj::Ref(r)) => (Some(*r), d.get(*r).and_then(|o| o.as_array().cloned()).unwrap_or_default()),
        Some(Obj::Array(a)) => (None, a.clone()),
        _ => (None, vec![]),
    }
}

fn set_annots(d: &mut EditDoc, page: Ref, holder: Option<Ref>, list: Vec<Obj>) -> Result<()> {
    match holder {
        Some(r) => d.set(r, Obj::Array(list)),
        None => {
            let mut pd = d.get_dict(page).ok_or_else(|| invalid("page object missing"))?;
            if list.is_empty() {
                pd.remove(b"Annots");
            } else {
                pd.set("Annots", Obj::Array(list));
            }
            d.set(page, Obj::Dict(pd));
        }
    }
    Ok(())
}

/// The page's annotations (those that are objects of their own; popups left out).
pub fn list(d: &EditDoc, page: usize) -> Result<Vec<PageAnnot>> {
    let pr = d.page(page)?;
    let g = PageGeom::of(d, pr);
    let mut out = Vec::new();
    for o in annots(d, pr).1 {
        let Obj::Ref(r) = o else { continue };
        let Some(a) = d.get_dict(r) else { continue };
        let st = a.name(b"Subtype").map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_default();
        if st == "Popup" {
            continue;
        }
        let Some(rect) = a.get(b"Rect").and_then(|x| rect_of(d, x)) else { continue };
        out.push(PageAnnot { annot: r, subtype: st, rect: g_rect(&g, rect), markup: markup_of(d, &g, &a) });
    }
    Ok(out)
}

/// The annotation dictionary for `m` on page `page` (starting from `base`, so an edit keeps the
/// author, name, popup and the rest), and its appearance stream.
fn build(d: &EditDoc, page: Ref, m: &Markup, mut base: Dict, date: &str) -> Result<(Dict, Obj)> {
    if empty(&m.shape) {
        return Err(invalid("nothing to mark"));
    }
    let g = PageGeom::of(d, page);
    let inv = g.to_page().inverse();
    let u = |p: [f64; 2]| {
        let q = inv * Point::new(p[0], p[1]);
        [q.x, q.y]
    };
    let rect = g.user_rect(bounds(m));
    for k in [b"QuadPoints".as_slice(), b"InkList", b"L", b"LE", b"AP", b"Name", b"BS", b"RD", b"IC", b"AS", b"Border"] {
        base.remove(k);
    }
    base.set("Type", Obj::name(b"Annot"));
    base.set("Subtype", Obj::name(subtype(&m.shape)));
    base.set("Rect", rect_obj(rect));
    base.set("C", Obj::Array(m.color.iter().map(|c| real(c.clamp(0.0, 1.0))).collect()));
    base.set("CA", real(m.opacity.clamp(0.0, 1.0)));
    base.set("F", Obj::Int(4));
    base.set("P", page);
    base.set("M", Obj::Str(date.as_bytes().to_vec()));
    match &m.contents {
        Some(c) if !c.is_empty() => base.set("Contents", Obj::Str(encode_text(c))),
        _ => {
            base.remove(b"Contents");
        }
    }
    let mut bs = Dict::new();
    bs.set("W", real(m.width));
    match &m.shape {
        Shape::Highlight(rs) | Shape::Underline(rs) | Shape::StrikeOut(rs) => {
            let q: Vec<Obj> = rs.iter().flat_map(|r| corners(r).into_iter().flat_map(&u).map(real).collect::<Vec<_>>()).collect();
            base.set("QuadPoints", Obj::Array(q));
        }
        Shape::Note(_) => base.set("Name", Obj::name(b"Note")),
        Shape::Ink(strokes) => {
            base.set("InkList", Obj::Array(strokes.iter().map(|st| Obj::Array(st.iter().flat_map(|p| u(*p)).map(real).collect())).collect()));
            base.set("BS", Obj::Dict(bs));
        }
        Shape::Square(_) => base.set("BS", Obj::Dict(bs)),
        Shape::Arrow(a, h) => {
            base.set("L", Obj::Array(u(*a).into_iter().chain(u(*h)).map(real).collect()));
            base.set("LE", Obj::Array(vec![Obj::name(b"None"), Obj::name(b"OpenArrow")]));
            base.set("BS", Obj::Dict(bs));
        }
    }
    let content = appearance(m, &u).into_bytes();
    let mut gs = Dict::new();
    gs.set("CA", real(m.opacity.clamp(0.0, 1.0)));
    gs.set("ca", real(m.opacity.clamp(0.0, 1.0)));
    if matches!(m.shape, Shape::Highlight(_)) {
        gs.set("BM", Obj::name(b"Multiply"));
    }
    let mut ext = Dict::new();
    ext.set("G0", Obj::Dict(gs));
    let mut res = Dict::new();
    res.set("ExtGState", Obj::Dict(ext));
    let mut f = Dict::new();
    f.set("Type", Obj::name(b"XObject"));
    f.set("Subtype", Obj::name(b"Form"));
    f.set("BBox", rect_obj(rect));
    f.set("Resources", Obj::Dict(res));
    let data = if content.len() > 1024 {
        f.set("Filter", Obj::name(b"FlateDecode"));
        crate::pdf::write::deflate(&content, 6)
    } else {
        content
    };
    Ok((base, Obj::Stream(Box::new(StreamObj { dict: f, data: Data::Bytes(data) }))))
}

fn with_appearance(d: &mut EditDoc, mut a: Dict, ap: Obj) -> Dict {
    let r = d.add(ap);
    let mut apd = Dict::new();
    apd.set("N", r);
    a.set("AP", Obj::Dict(apd));
    a
}

/// Add annotation `r` to the end of page `pr`'s list.
pub(crate) fn append(d: &mut EditDoc, pr: Ref, r: Ref) -> Result<()> {
    let (holder, mut list) = annots(d, pr);
    list.push(Obj::Ref(r));
    set_annots(d, pr, holder, list)
}

/// Add a markup annotation to page `page` (0-based). Returns it.
pub fn add(d: &mut EditDoc, page: usize, m: &Markup, id: &str, date: &str) -> Result<Ref> {
    let pr = d.page(page)?;
    let mut base = Dict::new();
    base.set("NM", Obj::Str(encode_text(id)));
    base.set("CreationDate", Obj::Str(date.as_bytes().to_vec()));
    let (a, ap) = build(d, pr, m, base, date)?;
    let a = with_appearance(d, a, ap);
    let r = d.add(Obj::Dict(a));
    let (holder, mut list) = annots(d, pr);
    list.push(Obj::Ref(r));
    set_annots(d, pr, holder, list)?;
    Ok(r)
}

/// Change annotation `annot` on page `page` to `m`.
pub fn edit(d: &mut EditDoc, page: usize, annot: Ref, m: &Markup, date: &str) -> Result<()> {
    let pr = d.page(page)?;
    if !annots(d, pr).1.contains(&Obj::Ref(annot)) {
        return Err(invalid(format!("that annotation isn't on page {}", page + 1)));
    }
    let old = d.get_dict(annot).ok_or_else(|| invalid("annotation object missing"))?;
    let (a, ap) = build(d, pr, m, old, date)?;
    let a = with_appearance(d, a, ap);
    d.set(annot, Obj::Dict(a));
    Ok(())
}

/// Remove annotations (and their popups) from their pages.
pub fn delete(d: &mut EditDoc, items: &[(usize, Ref)]) -> Result<()> {
    for &(page, annot) in items {
        let pr = d.page(page)?;
        let popup = d.get_dict(annot).and_then(|a| a.get(b"Popup").and_then(|p| p.as_ref()));
        let (holder, mut list) = annots(d, pr);
        let before = list.len();
        list.retain(|o| o.as_ref().is_none_or(|r| r != annot && Some(r) != popup));
        if list.len() == before {
            return Err(invalid(format!("that annotation isn't on page {}", page + 1)));
        }
        set_annots(d, pr, holder, list)?;
    }
    Ok(())
}
