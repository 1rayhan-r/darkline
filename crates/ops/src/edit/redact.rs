//! Redaction (experimental): remove what is under areas of a page, not just cover it.
//!
//! - Text: content streams are rewritten glyph by glyph. A glyph whose centre falls in an area
//!   is taken out of its string and replaced by the equivalent positioning, so the text around
//!   it stays where it was and the removed characters are gone from the file. Text inside form
//!   XObjects is handled on a private copy of the form.
//! - Images: pixels under an area are painted over in the image data itself (callers pass the
//!   decoded pixels; see [`RedactImage`]); inline images touching an area are removed.
//! - Annotations touching an area are removed.
//! - A filled box is drawn over each area.
//!
//! Vector graphics under an area are covered, not removed. Callers should verify the result by
//! extracting text again (the CLI does).

use super::stamp::add_content;
use super::{PageGeom, dict_get, num, page_ids, resolve};
use super::images::fmt;
use kurbo::{Affine, Point};
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, StringFormat};
use reader_core::{Error, ErrorKind, Result};
use std::collections::HashMap;

/// Decoded pixels of an image drawn on a redacted page, and where it is drawn (page space).
pub struct RedactImage {
    pub id: ObjectId,
    pub width: u32,
    pub height: u32,
    /// 1 gray, 2 gray+alpha, 3 RGB, 4 RGBA.
    pub channels: u8,
    pub data: Vec<u8>,
    /// The image's top-left, top-right, bottom-right, bottom-left pixel corners on the page.
    pub quad: [[f64; 2]; 4],
}

#[derive(Debug, Default, Clone, serde::Serialize, schemars::JsonSchema)]
pub struct RedactReport {
    pub glyphs_removed: usize,
    pub images_redacted: usize,
    pub inline_images_removed: usize,
    pub annotations_removed: usize,
    pub forms_rewritten: usize,
    /// Text in fonts whose glyph widths couldn't be read: whole strings touching an area were removed.
    pub strings_removed_whole: usize,
}

struct FontInfo {
    two_byte: bool,
    widths: HashMap<u32, f64>,
    default: f64,
    /// Glyph space to text space (1/1000 for most fonts; Type 3 fonts set their own).
    scale: f64,
    ascent: f64,
    descent: f64,
    known: bool,
}

fn font_info(doc: &Document, font: &Dictionary) -> FontInfo {
    let subtype = font.get(b"Subtype").and_then(|s| s.as_name()).unwrap_or(b"");
    let mut f = FontInfo { two_byte: false, widths: HashMap::new(), default: 500.0, scale: 0.001, ascent: 0.8, descent: -0.2, known: true };
    let desc = |d: &Dictionary| dict_get(doc, d, b"FontDescriptor").and_then(|x| x.as_dict().ok()).cloned();
    let metrics = |f: &mut FontInfo, fd: Option<Dictionary>| {
        if let Some(fd) = fd {
            if let Some(a) = dict_get(doc, &fd, b"Ascent").and_then(num).filter(|a| *a > 0.0) {
                f.ascent = a / 1000.0;
            }
            if let Some(d) = dict_get(doc, &fd, b"Descent").and_then(num).filter(|d| *d < 0.0) {
                f.descent = d / 1000.0;
            }
            if let Some(m) = dict_get(doc, &fd, b"MissingWidth").and_then(num) {
                f.default = m;
            }
        }
    };
    if subtype == b"Type0" {
        f.two_byte = true;
        let Some(df) = dict_get(doc, font, b"DescendantFonts").and_then(|a| a.as_array().ok()).and_then(|a| a.first()).map(|d| resolve(doc, d)).and_then(|d| d.as_dict().ok()).cloned() else {
            f.known = false;
            return f;
        };
        // Codes are two bytes for Identity and the predefined two-byte CMaps; other encodings
        // aren't parsed, so their text is removed by whole strings.
        let enc = font.get(b"Encoding").and_then(|e| e.as_name()).unwrap_or(b"");
        if !(enc.starts_with(b"Identity") || enc.ends_with(b"-UCS2-H") || enc.ends_with(b"-UCS2-V") || enc.ends_with(b"UTF16-H") || enc.ends_with(b"UTF16-V")) {
            f.known = false;
        }
        f.default = dict_get(doc, &df, b"DW").and_then(num).unwrap_or(1000.0);
        metrics(&mut f, desc(&df));
        if let Some(Object::Array(w)) = dict_get(doc, &df, b"W") {
            let w: Vec<Object> = w.iter().map(|x| resolve(doc, x).clone()).collect();
            let mut i = 0;
            while i < w.len() {
                let Some(c) = num(&w[i]) else { break };
                match w.get(i + 1) {
                    Some(Object::Array(ws)) => {
                        for (k, x) in ws.iter().enumerate() {
                            if let Some(x) = num(resolve(doc, x)) {
                                f.widths.insert(c as u32 + k as u32, x);
                            }
                        }
                        i += 2;
                    }
                    Some(e) => {
                        let (Some(e), Some(x)) = (num(e), w.get(i + 2).and_then(num)) else { break };
                        for code in c as u32..=(e as u32).min(c as u32 + 65535) {
                            f.widths.insert(code, x);
                        }
                        i += 3;
                    }
                    None => break,
                }
            }
        }
        return f;
    }
    if subtype == b"Type3"
        && let Some(Object::Array(m)) = dict_get(doc, font, b"FontMatrix")
    {
        f.scale = m.first().and_then(|x| num(resolve(doc, x))).unwrap_or(0.001);
        f.ascent = 0.8 / (f.scale * 1000.0);
        f.descent = -0.2 / (f.scale * 1000.0);
    }
    metrics(&mut f, desc(font));
    let first = dict_get(doc, font, b"FirstChar").and_then(num).unwrap_or(0.0) as u32;
    match dict_get(doc, font, b"Widths") {
        Some(Object::Array(ws)) => {
            for (k, x) in ws.iter().enumerate() {
                if let Some(x) = num(resolve(doc, x)) {
                    f.widths.insert(first + k as u32, x);
                }
            }
        }
        // Standard fonts may omit Widths: use their metrics where known, else remove whole
        // strings (a guess at widths could leave characters behind).
        _ => {
            let base = font.get(b"BaseFont").and_then(|b| b.as_name()).unwrap_or(b"").to_vec();
            if super::stamp::standard_width(&base, b'a').is_some() {
                for c in 0..=255u8 {
                    f.widths.insert(c as u32, super::stamp::standard_width(&base, c).unwrap_or(556.0));
                }
            } else {
                f.known = false;
            }
        }
    }
    f
}

#[derive(Clone)]
struct GState {
    ctm: Affine,
    font: Option<Vec<u8>>,
    size: f64,
    tc: f64,
    tw: f64,
    th: f64,
    tl: f64,
    rise: f64,
}

struct Ctx<'a> {
    rects: &'a [[f64; 4]],
    report: &'a mut RedactReport,
    fonts: HashMap<Vec<u8>, FontInfo>,
}

fn hit(rects: &[[f64; 4]], p: Point) -> bool {
    rects.iter().any(|r| p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3])
}

fn bbox_hits(rects: &[[f64; 4]], t: Affine, b: [f64; 4]) -> bool {
    let pts = [(b[0], b[1]), (b[2], b[1]), (b[2], b[3]), (b[0], b[3])].map(|(x, y)| t * Point::new(x, y));
    let (x0, x1) = (pts.iter().map(|p| p.x).fold(f64::INFINITY, f64::min), pts.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max));
    let (y0, y1) = (pts.iter().map(|p| p.y).fold(f64::INFINITY, f64::min), pts.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max));
    rects.iter().any(|r| x0 <= r[2] && x1 >= r[0] && y0 <= r[3] && y1 >= r[1])
}

fn affine_of(ops: &[Object]) -> Option<Affine> {
    let v: Vec<f64> = ops.iter().filter_map(num).collect();
    (v.len() == 6).then(|| Affine::new([v[0], v[1], v[2], v[3], v[4], v[5]]))
}

/// Rewrite one content stream. Returns the new operations, or None when nothing changed.
fn rewrite(doc: &mut Document, ops: Vec<Operation>, resources: Option<Dictionary>, base: Affine, cx: &mut Ctx) -> Option<Vec<Operation>> {
    let res = resources.unwrap_or_default();
    let font_dict = dict_get(doc, &res, b"Font").and_then(|f| f.as_dict().ok()).cloned().unwrap_or_default();
    let xobjects = dict_get(doc, &res, b"XObject").and_then(|f| f.as_dict().ok()).cloned().unwrap_or_default();
    let xobj_dict_id = res.get(b"XObject").ok().and_then(|o| o.as_reference().ok());
    let mut gs = GState { ctm: base, font: None, size: 0.0, tc: 0.0, tw: 0.0, th: 1.0, tl: 0.0, rise: 0.0 };
    let mut stack: Vec<GState> = Vec::new();
    let (mut tm, mut tlm) = (Affine::IDENTITY, Affine::IDENTITY);
    let mut out = Vec::with_capacity(ops.len());
    let mut changed = false;
    let mut new_xobjects: Vec<(Vec<u8>, ObjectId)> = Vec::new();
    for op in ops {
        let o = op.operands.as_slice();
        let n = |i: usize| o.get(i).and_then(num).unwrap_or(0.0);
        match op.operator.as_str() {
            "q" => stack.push(gs.clone()),
            "Q" => {
                if let Some(s) = stack.pop() {
                    gs = s;
                }
            }
            "cm" => {
                if let Some(m) = affine_of(o) {
                    gs.ctm *= m;
                }
            }
            "BT" => {
                tm = Affine::IDENTITY;
                tlm = Affine::IDENTITY;
            }
            "Tf" => {
                gs.font = o.first().and_then(|x| x.as_name().ok()).map(|x| x.to_vec());
                gs.size = n(1);
            }
            "Tc" => gs.tc = n(0),
            "Tw" => gs.tw = n(0),
            "Tz" => gs.th = n(0) / 100.0,
            "TL" => gs.tl = n(0),
            "Ts" => gs.rise = n(0),
            "Td" => {
                tlm *= Affine::translate((n(0), n(1)));
                tm = tlm;
            }
            "TD" => {
                gs.tl = -n(1);
                tlm *= Affine::translate((n(0), n(1)));
                tm = tlm;
            }
            "Tm" => {
                if let Some(m) = affine_of(o) {
                    tm = m;
                    tlm = m;
                }
            }
            "T*" => {
                tlm *= Affine::translate((0.0, -gs.tl));
                tm = tlm;
            }
            "Tj" | "TJ" | "'" | "\"" => {
                let mut prefix = Vec::new();
                let items: Vec<Object> = match op.operator.as_str() {
                    "TJ" => o.first().and_then(|a| a.as_array().ok()).cloned().unwrap_or_default(),
                    "Tj" => o.first().cloned().into_iter().collect(),
                    "'" => {
                        tlm *= Affine::translate((0.0, -gs.tl));
                        tm = tlm;
                        prefix.push(Operation::new("T*", vec![]));
                        o.first().cloned().into_iter().collect()
                    }
                    _ => {
                        gs.tw = n(0);
                        gs.tc = n(1);
                        tlm *= Affine::translate((0.0, -gs.tl));
                        tm = tlm;
                        prefix.push(Operation::new("Tw", vec![o[0].clone()]));
                        prefix.push(Operation::new("Tc", vec![o[1].clone()]));
                        prefix.push(Operation::new("T*", vec![]));
                        o.get(2).cloned().into_iter().collect()
                    }
                };
                let fname = gs.font.clone().unwrap_or_default();
                if !cx.fonts.contains_key(&fname) {
                    let fi = dict_get(doc, &font_dict, &fname).and_then(|f| f.as_dict().ok()).map(|f| font_info(doc, f)).unwrap_or(FontInfo { two_byte: false, widths: HashMap::new(), default: 500.0, scale: 0.001, ascent: 0.8, descent: -0.2, known: false });
                    cx.fonts.insert(fname.clone(), fi);
                }
                let f = &cx.fonts[&fname];
                let trm = |tm: Affine| gs.ctm * tm * Affine::new([gs.size * gs.th, 0.0, 0.0, gs.size, 0.0, gs.rise]);
                let mut new_items: Vec<Object> = Vec::new();
                let mut removed_here = 0;
                let mut whole = false;
                for it in &items {
                    match it {
                        Object::String(bytes, fmt_) => {
                            let step = if f.two_byte { 2 } else { 1 };
                            let mut keep: Vec<u8> = Vec::new();
                            for code_bytes in bytes.chunks(step) {
                                let code = code_bytes.iter().fold(0u32, |a, &b| a << 8 | b as u32);
                                let w0 = f.widths.get(&code).copied().unwrap_or(f.default) * f.scale;
                                let center = trm(tm) * Point::new(w0 / 2.0, (f.ascent + f.descent) / 2.0);
                                let space = if step == 1 && code == 32 { gs.tw } else { 0.0 };
                                let tx = (w0 * gs.size + gs.tc + space) * gs.th;
                                let inside = hit(cx.rects, center);
                                if inside && !f.known {
                                    whole = true;
                                }
                                if inside && f.known && gs.size != 0.0 {
                                    if !keep.is_empty() {
                                        new_items.push(Object::String(std::mem::take(&mut keep), *fmt_));
                                    }
                                    let adj = -(w0 * gs.size + gs.tc + space) * 1000.0 / gs.size;
                                    match new_items.last_mut() {
                                        Some(Object::Real(v)) => *v += adj as f32,
                                        _ => new_items.push(Object::Real(adj as f32)),
                                    }
                                    removed_here += 1;
                                } else {
                                    keep.extend_from_slice(code_bytes);
                                }
                                tm *= Affine::translate((tx, 0.0));
                            }
                            if !keep.is_empty() {
                                new_items.push(Object::String(keep, *fmt_));
                            }
                        }
                        other => {
                            if let Some(v) = num(other) {
                                tm *= Affine::translate((-v / 1000.0 * gs.size * gs.th, 0.0));
                                match new_items.last_mut() {
                                    Some(Object::Real(x)) => *x += v as f32,
                                    _ => new_items.push(Object::Real(v as f32)),
                                }
                            }
                        }
                    }
                }
                if whole {
                    // Widths unknown: drop the whole string, keep the text position moving
                    // only as far as the following operators set it.
                    cx.report.strings_removed_whole += 1;
                    changed = true;
                    out.extend(prefix);
                    continue;
                }
                if removed_here > 0 {
                    cx.report.glyphs_removed += removed_here;
                    changed = true;
                    out.extend(prefix);
                    out.push(Operation::new("TJ", vec![Object::Array(new_items)]));
                    continue;
                }
            }
            "BI" => {
                // An inline image fills the unit square of the CTM.
                if bbox_hits(cx.rects, gs.ctm, [0.0, 0.0, 1.0, 1.0]) {
                    cx.report.inline_images_removed += 1;
                    changed = true;
                    continue;
                }
            }
            "Do" => {
                let name = o.first().and_then(|x| x.as_name().ok()).map(|x| x.to_vec()).unwrap_or_default();
                let xo_ref = xobjects.get(&name).ok().and_then(|x| x.as_reference().ok());
                let stream = dict_get(doc, &xobjects, &name).and_then(|x| x.as_stream().ok()).cloned();
                if let Some(s) = stream
                    && s.dict.get(b"Subtype").and_then(|t| t.as_name()).is_ok_and(|t| t == b"Form")
                {
                    let m = s.dict.get(b"Matrix").ok().and_then(|x| x.as_array().ok()).and_then(|a| affine_of(a)).unwrap_or(Affine::IDENTITY);
                    let bbox = s.dict.get(b"BBox").ok().and_then(|b| super::rect_of(doc, b)).unwrap_or([-1e9, -1e9, 1e9, 1e9]);
                    let ctm = gs.ctm * m;
                    if bbox_hits(cx.rects, ctm, bbox) && xo_ref.is_some() {
                        let content = s.decompressed_content().unwrap_or_else(|_| s.content.clone());
                        if let Ok(c) = Content::decode(&content) {
                            let fres = dict_get(doc, &s.dict, b"Resources").and_then(|r| r.as_dict().ok()).cloned();
                            if let Some(new_ops) = rewrite(doc, c.operations, fres, ctm, cx) {
                                // A private copy: the form may be drawn elsewhere too.
                                let mut d = s.dict.clone();
                                d.remove(b"Filter");
                                d.remove(b"DecodeParms");
                                let mut ns = Stream::new(d, Content { operations: new_ops }.encode().unwrap_or_default());
                                let _ = ns.compress();
                                let id = doc.add_object(ns);
                                let new_name = format!("RdrX{}", id.0).into_bytes();
                                new_xobjects.push((new_name.clone(), id));
                                cx.report.forms_rewritten += 1;
                                changed = true;
                                out.push(Operation::new("Do", vec![Object::Name(new_name)]));
                                continue;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        out.push(op);
    }
    // Register the private form copies in this stream's resources.
    if !new_xobjects.is_empty() {
        let target: Option<&mut Dictionary> = match xobj_dict_id {
            Some(id) => doc.get_dictionary_mut(id).ok(),
            None => None,
        };
        match target {
            Some(d) => {
                for (n, id) in &new_xobjects {
                    d.set(n.clone(), Object::Reference(*id));
                }
            }
            None => PENDING.with(|p| p.borrow_mut().extend(new_xobjects)),
        }
    }
    changed.then_some(out)
}

thread_local! {
    /// Form copies to add to a resource dictionary that is held inline (filled by `rewrite`,
    /// drained by the caller that owns that dictionary).
    static PENDING: std::cell::RefCell<Vec<(Vec<u8>, ObjectId)>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn paint_image(img: &RedactImage, areas: &[[f64; 4]]) -> Option<Vec<u8>> {
    // Page space to image pixels: the affine through three corners.
    let [tl, tr, _, bl] = img.quad;
    let to_page = Affine::new([(tr[0] - tl[0]) / img.width as f64, (tr[1] - tl[1]) / img.width as f64, (bl[0] - tl[0]) / img.height as f64, (bl[1] - tl[1]) / img.height as f64, tl[0], tl[1]]);
    let det = to_page.determinant();
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = to_page.inverse();
    let mut data = img.data.clone();
    let ch = img.channels as usize;
    let mut any = false;
    for r in areas {
        let pts = [(r[0], r[1]), (r[2], r[1]), (r[2], r[3]), (r[0], r[3])].map(|(x, y)| inv * Point::new(x, y));
        let x0 = pts.iter().map(|p| p.x).fold(f64::INFINITY, f64::min).floor().max(0.0) as u32;
        let x1 = pts.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max).ceil().min(img.width as f64) as u32;
        let y0 = pts.iter().map(|p| p.y).fold(f64::INFINITY, f64::min).floor().max(0.0) as u32;
        let y1 = pts.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max).ceil().min(img.height as f64) as u32;
        for y in y0..y1 {
            for x in x0..x1 {
                let i = ((y * img.width + x) as usize) * ch;
                for c in 0..ch.min(3).max(1) {
                    data[i + c] = 0;
                }
                any = true;
            }
        }
    }
    any.then_some(data)
}

/// Redact `areas` (0-based page, page-space rectangles) with a `fill` colour box over each.
pub fn redact(doc: &mut Document, areas: &[(usize, Vec<[f64; 4]>)], images: &[RedactImage], fill: Option<[f64; 3]>) -> Result<RedactReport> {
    let ids = page_ids(doc);
    let mut report = RedactReport::default();
    for (p, rects) in areas {
        if rects.is_empty() {
            continue;
        }
        let pid = *ids.get(*p).ok_or_else(|| Error::page(*p, ids.len()))?;
        let g = PageGeom::of(doc, pid);
        let user: Vec<[f64; 4]> = rects.iter().map(|r| g.user_rect(*r)).collect();
        let content = doc.get_page_content(pid);
        let ops = Content::decode(&content).map_err(|e| Error::new(ErrorKind::Unsupported, format!("page {}: the content stream doesn't parse ({e}); nothing was redacted", p + 1)))?.operations;
        let res = super::inherited(doc, pid, b"Resources").map(|o| resolve(doc, o).clone()).and_then(|o| o.as_dict().ok().cloned());
        let mut cx = Ctx { rects: &user, report: &mut report, fonts: HashMap::new() };
        let new_ops = rewrite(doc, ops, res, Affine::IDENTITY, &mut cx);
        if let Some(ops) = new_ops {
            let bytes = Content { operations: ops }.encode().map_err(|e| Error::new(ErrorKind::Unsupported, e.to_string()))?;
            let mut s = Stream::new(Dictionary::new(), bytes);
            let _ = s.compress();
            let cid = doc.add_object(s);
            doc.get_dictionary_mut(pid).map_err(|e| Error::new(ErrorKind::InvalidPdf, e.to_string()))?.set("Contents", Object::Reference(cid));
        }
        // Form copies referenced from an inline XObject dictionary go into the page's own resources.
        let pending: Vec<(Vec<u8>, ObjectId)> = PENDING.with(|p| p.borrow_mut().drain(..).collect());
        if !pending.is_empty() {
            let inh = super::inherited(doc, pid, b"Resources").map(|o| resolve(doc, o).clone()).and_then(|o| o.as_dict().ok().cloned()).unwrap_or_default();
            let mut res = inh;
            let mut xo = dict_get(doc, &res, b"XObject").and_then(|x| x.as_dict().ok()).cloned().unwrap_or_default();
            for (n, id) in pending {
                xo.set(n, Object::Reference(id));
            }
            res.set("XObject", Object::Dictionary(xo));
            doc.get_dictionary_mut(pid).map_err(|e| Error::new(ErrorKind::InvalidPdf, e.to_string()))?.set("Resources", Object::Dictionary(res));
        }
        // Annotations touching an area go.
        let annots = doc.get_dictionary(pid).ok().and_then(|d| dict_get(doc, d, b"Annots")).and_then(|a| a.as_array().ok()).cloned();
        if let Some(list) = annots {
            let t = g.to_page();
            let keep: Vec<Object> = list
                .into_iter()
                .filter(|a| {
                    let Some(r) = resolve(doc, a).as_dict().ok().and_then(|d| d.get(b"Rect").ok()).and_then(|r| super::rect_of(doc, r)) else { return true };
                    let pr = [(r[0], r[1]), (r[2], r[3])].map(|(x, y)| t * Point::new(x, y));
                    let b = [pr[0].x.min(pr[1].x), pr[0].y.min(pr[1].y), pr[0].x.max(pr[1].x), pr[0].y.max(pr[1].y)];
                    let touches = rects.iter().any(|q| b[0] <= q[2] && b[2] >= q[0] && b[1] <= q[3] && b[3] >= q[1]);
                    if touches {
                        report.annotations_removed += 1;
                    }
                    !touches
                })
                .collect();
            doc.get_dictionary_mut(pid).map_err(|e| Error::new(ErrorKind::InvalidPdf, e.to_string()))?.set("Annots", Object::Array(keep));
        }
        if let Some([r, gg, b]) = fill {
            let mut s = format!("q {} {} {} rg\n", fmt(r), fmt(gg), fmt(b));
            for u in &user {
                s.push_str(&format!("{} {} {} {} re\n", fmt(u[0]), fmt(u[1]), fmt(u[2] - u[0]), fmt(u[3] - u[1])));
            }
            s.push_str("f Q\n");
            add_content(doc, pid, s.into_bytes(), false)?;
        }
    }
    // Image pixels.
    for img in images {
        let areas: Vec<[f64; 4]> = areas.iter().flat_map(|(_, r)| r.iter().copied()).collect();
        let Some(data) = paint_image(img, &areas) else { continue };
        let Ok(Object::Stream(old)) = doc.get_object(img.id) else { continue };
        let old = old.dict.clone();
        let (cs, ch): (&[u8], usize) = if img.channels <= 2 { (b"DeviceGray", 1) } else { (b"DeviceRGB", 3) };
        let pixels: Vec<u8> = data.chunks_exact(img.channels as usize).flat_map(|px| px[..ch].to_vec()).collect();
        let mut d = Dictionary::new();
        d.set("Type", Object::Name(b"XObject".to_vec()));
        d.set("Subtype", Object::Name(b"Image".to_vec()));
        d.set("Width", Object::Integer(img.width as i64));
        d.set("Height", Object::Integer(img.height as i64));
        d.set("ColorSpace", Object::Name(cs.to_vec()));
        d.set("BitsPerComponent", Object::Integer(8));
        for k in [b"SMask".as_slice(), b"Interpolate", b"OC"] {
            if let Ok(v) = old.get(k) {
                d.set(k, v.clone());
            }
        }
        let mut s = Stream::new(d, pixels);
        let _ = s.compress();
        doc.objects.insert(img.id, Object::Stream(s));
        report.images_redacted += 1;
    }
    let _ = StringFormat::Literal;
    Ok(report)
}
