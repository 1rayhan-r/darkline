//! Redaction (experimental): remove what is under areas of a page, not just cover it.
//!
//! - Text: content streams are rewritten glyph by glyph. A glyph whose centre falls in an area
//!   is taken out of its string and replaced by the equivalent positioning, so the text around
//!   it stays where it was and the removed characters are gone from the file. Text inside form
//!   XObjects is handled on a private copy of the form.
//! - Images: pixels under an area are painted over in the image data itself (callers pass the
//!   decoded pixels; see [`RedactImage`]); inline images touching an area are removed.
//! - Vector graphics (drawings, signatures, text turned to outlines): what a path draws under an
//!   area is cut out of it (`redact_paths`), the rest of the path kept as it looked.
//! - Annotations touching an area are removed.
//! - A filled box is drawn over each area.
//!
//! Only the affected pages' content, fonts and images are read. Saving always rewrites the file
//! (an appended update would leave the old content in it). Callers should verify the result by
//! extracting text again (the CLI does).

use super::content::{Operation, encode, parse};
use super::images::fmt;
use super::stamp::{add_content, new_stream};
use super::{EditDoc, PageGeom, rect_of};
use crate::pdf::{Data, Dict, Obj, Ref, StreamObj};
use kurbo::{Affine, Point};
use reader_core::{Error, ErrorKind, Result};
use std::collections::HashMap;

/// Decoded pixels of an image drawn on a redacted page, and where it is drawn (page space).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct RedactImage {
    pub image: Ref,
    pub width: u32,
    pub height: u32,
    /// 1 gray, 2 gray+alpha, 3 RGB, 4 RGBA.
    pub channels: u8,
    #[serde(with = "crate::util::b64")]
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
    /// Paths (drawings, outlined text) cut to the outside of the areas.
    #[serde(default)]
    pub paths_redacted: usize,
    /// Soft masks (an image's shape) painted over the same areas, or dropped when unreadable.
    #[serde(default)]
    pub masks_redacted: usize,
    /// Text in fonts whose glyph widths couldn't be read: whole strings touching an area were removed.
    pub strings_removed_whole: usize,
}

pub(crate) struct FontInfo {
    pub(crate) two_byte: bool,
    pub(crate) widths: HashMap<u32, f64>,
    pub(crate) default: f64,
    pub(crate) scale: f64,
    pub(crate) ascent: f64,
    pub(crate) descent: f64,
    pub(crate) known: bool,
}

pub(crate) fn font_info(d: &EditDoc, font: &Dict) -> FontInfo {
    let subtype = font.name(b"Subtype").unwrap_or(b"").to_vec();
    let mut f = FontInfo { two_byte: false, widths: HashMap::new(), default: 500.0, scale: 0.001, ascent: 0.8, descent: -0.2, known: true };
    let desc = |x: &Dict| d.dget(x, b"FontDescriptor").and_then(|o| o.as_dict().cloned());
    let metrics = |f: &mut FontInfo, fd: Option<Dict>| {
        if let Some(fd) = fd {
            if let Some(a) = d.dget(&fd, b"Ascent").and_then(|o| o.as_f64()).filter(|a| *a > 0.0) {
                f.ascent = a / 1000.0;
            }
            if let Some(x) = d.dget(&fd, b"Descent").and_then(|o| o.as_f64()).filter(|x| *x < 0.0) {
                f.descent = x / 1000.0;
            }
            if let Some(m) = d.dget(&fd, b"MissingWidth").and_then(|o| o.as_f64()) {
                f.default = m;
            }
        }
    };
    if subtype == b"Type0" {
        f.two_byte = true;
        let Some(df) = d.dget(font, b"DescendantFonts").and_then(|a| a.as_array().and_then(|a| a.first().cloned())).map(|x| d.resolve(&x)).and_then(|x| x.as_dict().cloned()) else {
            f.known = false;
            return f;
        };
        // Codes are two bytes for Identity and the predefined two-byte CMaps; other encodings
        // aren't parsed, so their text is removed by whole strings.
        let enc = font.name(b"Encoding").unwrap_or(b"");
        if !(enc.starts_with(b"Identity") || enc.ends_with(b"-UCS2-H") || enc.ends_with(b"-UCS2-V") || enc.ends_with(b"UTF16-H") || enc.ends_with(b"UTF16-V")) {
            f.known = false;
        }
        f.default = d.dget(&df, b"DW").and_then(|o| o.as_f64()).unwrap_or(1000.0);
        metrics(&mut f, desc(&df));
        if let Some(Obj::Array(w)) = d.dget(&df, b"W") {
            let w: Vec<Obj> = w.iter().map(|x| d.resolve(x)).collect();
            let mut i = 0;
            while i < w.len() {
                let Some(c) = w[i].as_f64() else { break };
                match w.get(i + 1) {
                    Some(Obj::Array(ws)) => {
                        for (k, x) in ws.iter().enumerate() {
                            if let Some(x) = d.resolve(x).as_f64() {
                                f.widths.insert(c as u32 + k as u32, x);
                            }
                        }
                        i += 2;
                    }
                    Some(e) => {
                        let (Some(e), Some(x)) = (e.as_f64(), w.get(i + 2).and_then(|x| x.as_f64())) else { break };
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
        && let Some(Obj::Array(m)) = d.dget(font, b"FontMatrix")
    {
        f.scale = m.first().and_then(|x| d.resolve(x).as_f64()).unwrap_or(0.001);
        f.ascent = 0.8 / (f.scale * 1000.0);
        f.descent = -0.2 / (f.scale * 1000.0);
    }
    metrics(&mut f, desc(font));
    let first = d.dget(font, b"FirstChar").and_then(|o| o.as_f64()).unwrap_or(0.0) as u32;
    match d.dget(font, b"Widths") {
        Some(Obj::Array(ws)) => {
            for (k, x) in ws.iter().enumerate() {
                if let Some(x) = d.resolve(x).as_f64() {
                    f.widths.insert(first + k as u32, x);
                }
            }
        }
        // Standard fonts may omit Widths: use their metrics where known, else remove whole strings.
        _ => {
            let base = font.name(b"BaseFont").unwrap_or(b"").to_vec();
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
    fonts: HashMap<(Vec<u8>, usize), FontInfo>,
    depth: usize,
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

fn affine_of(ops: &[Obj]) -> Option<Affine> {
    let v: Vec<f64> = ops.iter().filter_map(|o| o.as_f64()).collect();
    (v.len() == 6).then(|| Affine::new([v[0], v[1], v[2], v[3], v[4], v[5]]))
}

/// New operations and the form copies to register in the stream's resources (name, object).
type Rewritten = (Vec<Operation>, Vec<(Vec<u8>, Ref)>);

/// Rewrite one content stream. Returns the new operations and form copies to register in its
/// resources (name, object), or None when nothing changed.
fn rewrite(d: &mut EditDoc, ops: Vec<Operation>, res: &Dict, base: Affine, cx: &mut Ctx) -> Option<Rewritten> {
    let font_dict = d.dget(res, b"Font").and_then(|f| f.as_dict().cloned()).unwrap_or_default();
    let xobjects = d.dget(res, b"XObject").and_then(|f| f.as_dict().cloned()).unwrap_or_default();
    let font_scope = cx.depth;
    let mut gs = GState { ctm: base, font: None, size: 0.0, tc: 0.0, tw: 0.0, th: 1.0, tl: 0.0, rise: 0.0 };
    let mut stack: Vec<GState> = Vec::new();
    let (mut tm, mut tlm) = (Affine::IDENTITY, Affine::IDENTITY);
    let mut out = Vec::with_capacity(ops.len());
    let mut changed = false;
    let mut forms: Vec<(Vec<u8>, Ref)> = Vec::new();
    let mut path = super::redact_paths::PathBuild::default();
    for op in ops {
        // A path is held until what paints it, then cut to the outside of the areas.
        match op.operator.as_str() {
            "m" | "l" | "c" | "v" | "y" | "h" | "re" | "W" | "W*" => {
                path.push(op);
                continue;
            }
            "S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" | "n" if !path.is_empty() => {
                let (ops, cut) = path.finish(op, gs.ctm, cx.rects);
                if cut {
                    cx.report.paths_redacted += 1;
                    changed = true;
                }
                out.extend(ops);
                continue;
            }
            _ if !path.is_empty() => out.extend(path.take_ops()),
            _ => {}
        }
        let o = op.operands.as_slice();
        let n = |i: usize| o.get(i).and_then(|x| x.as_f64()).unwrap_or(0.0);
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
                gs.font = o.first().and_then(|x| x.as_name()).map(|x| x.to_vec());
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
                let items: Vec<Obj> = match op.operator.as_str() {
                    "TJ" => o.first().and_then(|a| a.as_array().cloned()).unwrap_or_default(),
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
                        prefix.push(Operation::new("Tw", vec![o.first().cloned().unwrap_or(Obj::Int(0))]));
                        prefix.push(Operation::new("Tc", vec![o.get(1).cloned().unwrap_or(Obj::Int(0))]));
                        prefix.push(Operation::new("T*", vec![]));
                        o.get(2).cloned().into_iter().collect()
                    }
                };
                let fname = gs.font.clone().unwrap_or_default();
                let key = (fname.clone(), font_scope);
                if !cx.fonts.contains_key(&key) {
                    let fi = d.dget(&font_dict, &fname).and_then(|f| f.as_dict().cloned()).map(|f| font_info(d, &f)).unwrap_or(FontInfo { two_byte: false, widths: HashMap::new(), default: 500.0, scale: 0.001, ascent: 0.8, descent: -0.2, known: false });
                    cx.fonts.insert(key.clone(), fi);
                }
                let f = &cx.fonts[&key];
                let trm = |tm: Affine| gs.ctm * tm * Affine::new([gs.size * gs.th, 0.0, 0.0, gs.size, 0.0, gs.rise]);
                let mut new_items: Vec<Obj> = Vec::new();
                let mut removed_here = 0;
                let mut whole = false;
                for it in &items {
                    match it {
                        Obj::Str(bytes) => {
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
                                        new_items.push(Obj::Str(std::mem::take(&mut keep)));
                                    }
                                    let adj = -(w0 * gs.size + gs.tc + space) * 1000.0 / gs.size;
                                    match new_items.last_mut() {
                                        Some(Obj::Real(v)) => *v += adj,
                                        _ => new_items.push(Obj::Real(adj)),
                                    }
                                    removed_here += 1;
                                } else {
                                    keep.extend_from_slice(code_bytes);
                                }
                                tm *= Affine::translate((tx, 0.0));
                            }
                            if !keep.is_empty() {
                                new_items.push(Obj::Str(keep));
                            }
                        }
                        other => {
                            if let Some(v) = other.as_f64() {
                                tm *= Affine::translate((-v / 1000.0 * gs.size * gs.th, 0.0));
                                match new_items.last_mut() {
                                    Some(Obj::Real(x)) => *x += v,
                                    _ => new_items.push(Obj::Real(v)),
                                }
                            }
                        }
                    }
                }
                if whole {
                    cx.report.strings_removed_whole += 1;
                    changed = true;
                    out.extend(prefix);
                    continue;
                }
                if removed_here > 0 {
                    cx.report.glyphs_removed += removed_here;
                    changed = true;
                    out.extend(prefix);
                    out.push(Operation::new("TJ", vec![Obj::Array(new_items)]));
                    continue;
                }
            }
            "BI" => {
                if bbox_hits(cx.rects, gs.ctm, [0.0, 0.0, 1.0, 1.0]) {
                    cx.report.inline_images_removed += 1;
                    changed = true;
                    continue;
                }
            }
            "Do" if cx.depth < 12 => {
                let name = o.first().and_then(|x| x.as_name()).map(|x| x.to_vec()).unwrap_or_default();
                if let Some(Obj::Stream(s)) = d.dget(&xobjects, &name)
                    && s.dict.name(b"Subtype") == Some(b"Form")
                {
                    let m = s.dict.get(b"Matrix").and_then(|x| x.as_array()).and_then(|a| affine_of(a)).unwrap_or(Affine::IDENTITY);
                    let bbox = s.dict.get(b"BBox").and_then(|b| rect_of(d, b)).unwrap_or([-1e9, -1e9, 1e9, 1e9]);
                    let ctm = gs.ctm * m;
                    if bbox_hits(cx.rects, ctm, bbox)
                        && let Some(content) = d.stream_decoded(&s)
                    {
                        let mut fres = d.dget(&s.dict, b"Resources").and_then(|r| r.as_dict().cloned()).unwrap_or_else(|| res.clone());
                        cx.depth += 1;
                        let r = rewrite(d, parse(&content), &fres, ctm, cx);
                        cx.depth -= 1;
                        if let Some((new_ops, sub)) = r {
                            // A private copy: the form may be drawn elsewhere too.
                            if !sub.is_empty() {
                                let mut xo = d.dget(&fres, b"XObject").and_then(|x| x.as_dict().cloned()).unwrap_or_default();
                                for (k, v) in sub {
                                    xo.set(k, v);
                                }
                                fres.set("XObject", Obj::Dict(xo));
                            }
                            let mut nd = s.dict.clone();
                            nd.remove(b"DecodeParms");
                            nd.set("Filter", Obj::name(b"FlateDecode"));
                            nd.set("Resources", Obj::Dict(fres));
                            let id = d.add(Obj::Stream(Box::new(StreamObj { dict: nd, data: Data::Bytes(crate::pdf::write::deflate(&encode(&new_ops), 6)) })));
                            let new_name = format!("RdrX{}", id.num).into_bytes();
                            forms.push((new_name.clone(), id));
                            cx.report.forms_rewritten += 1;
                            changed = true;
                            out.push(Operation::new("Do", vec![Obj::Name(new_name)]));
                            continue;
                        }
                    }
                }
            }
            _ => {}
        }
        out.push(op);
    }
    out.extend(path.take_ops());
    changed.then_some((out, forms))
}

/// `img`'s pixels with those under `areas` (page space) set to `value` in each colour channel (the
/// alpha of gray+alpha and RGBA data left), or None when none are.
fn paint_image(img: &RedactImage, areas: &[[f64; 4]], value: u8) -> Option<Vec<u8>> {
    let [tl, tr, _, bl] = img.quad;
    let to_page = Affine::new([(tr[0] - tl[0]) / img.width as f64, (tr[1] - tl[1]) / img.width as f64, (bl[0] - tl[0]) / img.height as f64, (bl[1] - tl[1]) / img.height as f64, tl[0], tl[1]]);
    if to_page.determinant().abs() < 1e-12 {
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
                for c in 0..ch.clamp(1, 3) {
                    data[i + c] = value;
                }
                any = true;
            }
        }
    }
    any.then_some(data)
}

/// A copy of soft mask `sm` (of image `img`) opaque under `areas`: 8-bit gray, at its own size.
fn paint_mask(d: &mut EditDoc, sm: &Obj, img: &RedactImage, areas: &[[f64; 4]]) -> Option<Ref> {
    let Obj::Stream(s) = d.resolve(sm) else { return None };
    let (w, h) = (s.dict.get(b"Width").and_then(|x| x.as_f64())? as u32, s.dict.get(b"Height").and_then(|x| x.as_f64())? as u32);
    if s.dict.get(b"BitsPerComponent").and_then(|x| x.as_f64()) != Some(8.0) || w == 0 || h == 0 {
        return None;
    }
    let data = d.stream_decoded(&s).filter(|x| x.len() == w as usize * h as usize)?;
    // Placed where the image is, at the mask's own resolution.
    let mask = RedactImage { image: img.image, width: w, height: h, channels: 1, data, quad: img.quad };
    let painted = paint_image(&mask, areas, 255).unwrap_or(mask.data);
    let mut nd = Dict::new();
    nd.set("Type", Obj::name(b"XObject"));
    nd.set("Subtype", Obj::name(b"Image"));
    nd.set("Width", Obj::Int(w as i64));
    nd.set("Height", Obj::Int(h as i64));
    nd.set("ColorSpace", Obj::name(b"DeviceGray"));
    nd.set("BitsPerComponent", Obj::Int(8));
    nd.set("Filter", Obj::name(b"FlateDecode"));
    if let Some(m) = s.dict.get(b"Matte") {
        nd.set("Matte", m.clone());
    }
    Some(d.add(Obj::Stream(Box::new(StreamObj { dict: nd, data: Data::Bytes(crate::pdf::write::deflate(&painted, 6)) }))))
}

/// Redact `areas` (0-based page, page-space rectangles) with a `fill` colour box over each.
pub fn redact(d: &mut EditDoc, areas: &[(usize, Vec<[f64; 4]>)], images: &[RedactImage], fill: Option<[f64; 3]>) -> Result<RedactReport> {
    let mut report = RedactReport::default();
    for (p, rects) in areas {
        if rects.is_empty() {
            continue;
        }
        let pid = d.page(*p)?;
        let g = PageGeom::of(d, pid);
        let user: Vec<[f64; 4]> = rects.iter().map(|r| g.user_rect(*r)).collect();
        let mut pd = d.get_dict(pid).ok_or_else(|| Error::new(ErrorKind::InvalidPdf, "page object missing"))?;
        // The page's content, all of its streams decoded and joined.
        let mut content = Vec::new();
        let parts: Vec<Obj> = match pd.get(b"Contents").map(|c| d.resolve(c)) {
            Some(Obj::Array(a)) => a,
            Some(s @ Obj::Stream(_)) => vec![s],
            _ => vec![],
        };
        for part in parts {
            if let Obj::Stream(s) = d.resolve(&part) {
                content.extend(d.stream_decoded(&s).ok_or_else(|| Error::new(ErrorKind::Unsupported, format!("page {}: a content stream doesn't decode; nothing was redacted", p + 1)))?);
                content.push(b'\n');
            }
        }
        let res = d.inherited(pid, b"Resources").map(|o| d.resolve(&o)).and_then(|o| o.as_dict().cloned()).unwrap_or_default();
        let mut cx = Ctx { rects: &user, report: &mut report, fonts: HashMap::new(), depth: 0 };
        if let Some((ops, forms)) = rewrite(d, parse(&content), &res, Affine::IDENTITY, &mut cx) {
            let cid = new_stream(d, &encode(&ops));
            pd.set("Contents", cid);
            for (name, id) in forms {
                let n = super::stamp::add_resource(d, pid, &mut pd, b"XObject", &String::from_utf8_lossy(&name), id);
                // add_resource appends a counter to keep names unique: point the operator at it.
                if n.as_bytes() != name.as_slice() {
                    let ops2: Vec<Operation> = parse(&d.stream_decoded(&match d.get(cid) {
                        Some(Obj::Stream(s)) => *s,
                        _ => continue,
                    }).unwrap_or_default())
                    .into_iter()
                    .map(|mut o| {
                        if o.operator == "Do" && o.operands.first().and_then(|x| x.as_name()) == Some(name.as_slice()) {
                            o.operands = vec![Obj::Name(n.as_bytes().to_vec())];
                        }
                        o
                    })
                    .collect();
                    let data = crate::pdf::write::deflate(&encode(&ops2), 6);
                    if let Some(Obj::Stream(mut s)) = d.get(cid) {
                        s.data = Data::Bytes(data);
                        d.set(cid, Obj::Stream(s));
                    }
                }
            }
        }
        // Annotations touching an area go.
        if let Some(Obj::Array(list)) = pd.get(b"Annots").map(|a| d.resolve(a)) {
            let t = g.to_page();
            let keep: Vec<Obj> = list
                .into_iter()
                .filter(|a| {
                    let Some(r) = d.resolve(a).as_dict().and_then(|x| x.get(b"Rect").cloned()).and_then(|r| rect_of(d, &r)) else { return true };
                    let pr = [(r[0], r[1]), (r[2], r[3])].map(|(x, y)| t * Point::new(x, y));
                    let b = [pr[0].x.min(pr[1].x), pr[0].y.min(pr[1].y), pr[0].x.max(pr[1].x), pr[0].y.max(pr[1].y)];
                    let touches = rects.iter().any(|q| b[0] <= q[2] && b[2] >= q[0] && b[1] <= q[3] && b[3] >= q[1]);
                    if touches {
                        report.annotations_removed += 1;
                    }
                    !touches
                })
                .collect();
            pd.set("Annots", Obj::Array(keep));
        }
        if let Some([r, gg, b]) = fill {
            let mut s = format!("q {} {} {} rg\n", fmt(r), fmt(gg), fmt(b));
            for u in &user {
                s.push_str(&format!("{} {} {} {} re\n", fmt(u[0]), fmt(u[1]), fmt(u[2] - u[0]), fmt(u[3] - u[1])));
            }
            s.push_str("f Q\n");
            add_content(d, &mut pd, s.as_bytes(), false);
        }
        // The page's thumbnail is a picture of it as it was.
        pd.remove(b"Thumb");
        d.set(pid, Obj::Dict(pd));
    }
    // Image pixels (the image is changed wherever it is used).
    let all: Vec<[f64; 4]> = areas.iter().flat_map(|(_, r)| r.iter().copied()).collect();
    for img in images {
        let Some(data) = paint_image(img, &all, 0) else { continue };
        let old = d.get_dict(img.image).unwrap_or_default();
        let (cs, ch): (&[u8], usize) = if img.channels <= 2 { (b"DeviceGray", 1) } else { (b"DeviceRGB", 3) };
        let pixels: Vec<u8> = data.chunks_exact(img.channels as usize).flat_map(|px| px[..ch].to_vec()).collect();
        let mut nd = Dict::new();
        nd.set("Type", Obj::name(b"XObject"));
        nd.set("Subtype", Obj::name(b"Image"));
        nd.set("Width", Obj::Int(img.width as i64));
        nd.set("Height", Obj::Int(img.height as i64));
        nd.set("ColorSpace", Obj::name(cs));
        nd.set("BitsPerComponent", Obj::Int(8));
        nd.set("Filter", Obj::name(b"FlateDecode"));
        for k in [b"Interpolate".as_slice(), b"OC"] {
            if let Some(v) = old.get(k) {
                nd.set(k, v.clone());
            }
        }
        // The soft mask is the image's shape (a signature, a logo, text on a transparent ground):
        // painted opaque under the same areas, or dropped when it can't be read. An explicit mask
        // (an image) is dropped; a colour-key mask (numbers) shows nothing and stays.
        if let Some(sm) = old.get(b"SMask") {
            if let Some(r) = paint_mask(d, sm, img, &all) {
                nd.set("SMask", r);
            }
            report.masks_redacted += 1;
        }
        match old.get(b"Mask") {
            Some(Obj::Array(a)) => nd.set("Mask", Obj::Array(a.clone())),
            Some(_) => report.masks_redacted += 1,
            None => {}
        }
        d.set(img.image, Obj::Stream(Box::new(StreamObj { dict: nd, data: Data::Bytes(crate::pdf::write::deflate(&pixels, 6)) })));
        report.images_redacted += 1;
    }
    Ok(report)
}


/// The images drawn under `areas` (pages of `d` as edited, page space), decoded, for
/// [`super::Op::Redact`] to paint their pixels over. They're found in each page's own file and placed
/// through the page as it is now (turned or cropped since); an image an earlier redaction already
/// painted is taken as painted, so painting again keeps what that one removed. Inline images
/// aren't listed (the redactor removes them).
pub fn images_under(d: &EditDoc, areas: &[(usize, Vec<[f64; 4]>)]) -> Result<Vec<RedactImage>> {
    use crate::inspect::{ExtractMode, Inspector, PixelData};
    use std::collections::HashSet;
    use std::sync::Mutex;
    let picks = d.picks();
    let mut inspectors: HashMap<usize, Inspector> = HashMap::new();
    let mut out: Vec<RedactImage> = Vec::new();
    let mut seen: HashSet<Ref> = HashSet::new();
    for (p, rects) in areas {
        let Some(pick) = picks.get(*p).copied() else { return Err(Error::page(*p, picks.len())) };
        let src = d.sources[pick.source].clone();
        if let std::collections::hash_map::Entry::Vacant(e) = inspectors.entry(pick.source) {
            e.insert(Inspector::open(src.bytes.clone(), src.password())?);
        }
        let insp = &inspectors[&pick.source];
        // From the file's own page space to the page's as edited. A page inserted since opening
        // (from images) isn't in the file the inspector reads: refused rather than leave its
        // pixels unpainted.
        let page_ref = d.source_pages(pick.source)[pick.page];
        let Some(file_page) = src.page_refs().iter().position(|r| *r == page_ref) else {
            return Err(Error::new(reader_core::ErrorKind::Unsupported, format!("page {} was added since the document was opened: save it before redacting there", p + 1)));
        };
        let was = PageGeom::of(&EditDoc::open(src.clone()), page_ref);
        let mut now = PageGeom::of(d, page_ref);
        now.rotate = (now.rotate + pick.rotate).rem_euclid(360) / 90 * 90;
        let map = now.to_page() * was.to_page().inverse();
        let none = Mutex::new(HashSet::new());
        let found = insp.page_images(file_page, None, &none)?;
        let mut wanted: HashMap<String, [[f64; 2]; 4]> = HashMap::new();
        for pl in found.placements.iter().filter(|pl| !pl.image.starts_with("inline")) {
            let quad = pl.quad.map(|q| {
                let t = map * Point::new(q[0] as f64, q[1] as f64);
                [t.x, t.y]
            });
            let (xs, ys) = (quad.map(|q| q[0]), quad.map(|q| q[1]));
            let b = [xs.iter().copied().fold(f64::INFINITY, f64::min), ys.iter().copied().fold(f64::INFINITY, f64::min), xs.iter().copied().fold(f64::NEG_INFINITY, f64::max), ys.iter().copied().fold(f64::NEG_INFINITY, f64::max)];
            if rects.iter().any(|r| b[0] < r[2] && b[2] > r[0] && b[1] < r[3] && b[3] > r[1]) {
                wanted.insert(pl.image.clone(), quad);
            }
        }
        if wanted.is_empty() {
            continue;
        }
        let id_ref = |id: &str| -> Option<Ref> {
            let (n, g) = id.split_once(' ')?;
            Some(Ref { src: pick.source as u16, num: n.parse().ok()?, gn: g.parse().ok()? })
        };
        // Painted by an earlier redaction: its pixels as they are now (8-bit gray or RGB).
        let mut fresh = HashSet::new();
        for (id, quad) in &wanted {
            let Some(r) = id_ref(id) else { continue };
            if !seen.insert(r) {
                continue;
            }
            match d.st.objs.get(&r) {
                Some(Obj::Stream(s)) => {
                    let (Some(w), Some(h)) = (s.dict.get(b"Width").and_then(|x| x.as_f64()), s.dict.get(b"Height").and_then(|x| x.as_f64())) else { continue };
                    let channels = if s.dict.name(b"ColorSpace") == Some(b"DeviceGray") { 1 } else { 3 };
                    if let Some(data) = d.stream_decoded(s).filter(|x| x.len() == w as usize * h as usize * channels as usize) {
                        out.push(RedactImage { image: r, width: w as u32, height: h as u32, channels, data, quad: *quad });
                    }
                }
                _ => {
                    fresh.insert(id.clone());
                }
            }
        }
        if fresh.is_empty() {
            continue;
        }
        let skip: HashSet<String> = found.images.iter().map(|i| i.id.clone()).filter(|i| !fresh.contains(i)).collect();
        for (id, px) in insp.page_images(file_page, Some(ExtractMode::Decoded), &Mutex::new(skip))?.pixels {
            let (Some(r), Some(quad), PixelData::Raw { width, height, channels, data }) = (id_ref(&id), wanted.get(&id), px) else { continue };
            out.push(RedactImage { image: r, width, height, channels, data, quad: *quad });
        }
    }
    Ok(out)
}

/// Re-extraction: the characters of `doc` (the redacted document) whose centres fall in an area,
/// whitespace left out: how many, and the first few. Zero proves the text under the areas is gone.
pub fn leftover(doc: &reader_core::Document, areas: &[(usize, Vec<[f64; 4]>)]) -> Result<(usize, String)> {
    let (mut n, mut sample) = (0usize, String::new());
    for (p, rects) in areas {
        let tp = doc.text_page(*p)?;
        for c in tp.chars.iter().filter(|c| !c.synthetic && !c.c.is_whitespace()) {
            let m = c.quad.bbox().center();
            let (x, y) = (m.x as f64, m.y as f64);
            if rects.iter().any(|a| x >= a[0] && x <= a[2] && y >= a[1] && y <= a[3]) {
                n += 1;
                if sample.chars().count() < 40 {
                    sample.push(c.c);
                }
            }
        }
    }
    Ok((n, sample))
}
