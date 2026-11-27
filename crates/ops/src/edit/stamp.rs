//! Text stamps: watermarks, headers and footers, page and Bates numbers. Drawn with a standard
//! font (no embedding), placed in page space so they sit the same way on rotated pages.

use super::images::fmt;
use super::{PageGeom, dict_get, inherited, page_ids, resolve};
use crate::util::invalid;
use kurbo::Affine;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use reader_core::{Error, ErrorKind, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StampFont {
    Helvetica,
    HelveticaBold,
    Courier,
    CourierBold,
}

impl StampFont {
    fn base(self) -> &'static [u8] {
        match self {
            StampFont::Helvetica => b"Helvetica",
            StampFont::HelveticaBold => b"Helvetica-Bold",
            StampFont::Courier => b"Courier",
            StampFont::CourierBold => b"Courier-Bold",
        }
    }
    /// Advance width of a WinAnsi code, in 1/1000 em.
    fn width(self, c: u8) -> f64 {
        const HELV: [u16; 95] = [
            278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667,
            667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500,
            556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
        ];
        const HELV_BOLD: [u16; 95] = [
            278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611, 975, 722,
            722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556,
            611, 556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584,
        ];
        match self {
            StampFont::Courier | StampFont::CourierBold => 600.0,
            f => {
                let t = if f == StampFont::Helvetica { &HELV } else { &HELV_BOLD };
                if (32..127).contains(&c) { t[(c - 32) as usize] as f64 } else { 556.0 }
            }
        }
    }
}

/// Advance width (1/1000 em) of a WinAnsi code in one of the standard fonts the stamp tables
/// cover, by base font name; None for the others.
pub(crate) fn standard_width(base: &[u8], code: u8) -> Option<f64> {
    let b = String::from_utf8_lossy(base);
    let b = b.split('+').next_back().unwrap_or("");
    let font = match b {
        "Helvetica" | "Helvetica-Oblique" | "Arial" | "ArialMT" | "Arial-ItalicMT" => StampFont::Helvetica,
        "Helvetica-Bold" | "Helvetica-BoldOblique" | "Arial-BoldMT" | "Arial,Bold" => StampFont::HelveticaBold,
        x if x.starts_with("Courier") => StampFont::Courier,
        _ => return None,
    };
    Some(font.width(code))
}

/// Where on the page a stamp sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Anchor {
    pub fn parse(s: &str) -> Option<Anchor> {
        Some(match s.to_ascii_lowercase().replace(['_', ' '], "-").as_str() {
            "top-left" => Anchor::TopLeft,
            "top" | "top-center" => Anchor::Top,
            "top-right" => Anchor::TopRight,
            "left" => Anchor::Left,
            "center" | "centre" | "middle" => Anchor::Center,
            "right" => Anchor::Right,
            "bottom-left" => Anchor::BottomLeft,
            "bottom" | "bottom-center" => Anchor::Bottom,
            "bottom-right" => Anchor::BottomRight,
            _ => return None,
        })
    }
    /// Horizontal and vertical alignment: 0 start, 1 middle, 2 end.
    fn align(self) -> (u8, u8) {
        match self {
            Anchor::TopLeft => (0, 0),
            Anchor::Top => (1, 0),
            Anchor::TopRight => (2, 0),
            Anchor::Left => (0, 1),
            Anchor::Center => (1, 1),
            Anchor::Right => (2, 1),
            Anchor::BottomLeft => (0, 2),
            Anchor::Bottom => (1, 2),
            Anchor::BottomRight => (2, 2),
        }
    }
}

#[derive(Clone, Debug)]
pub struct StampSpec {
    pub font: StampFont,
    pub size: f64,
    /// RGB, 0..1.
    pub color: [f64; 3],
    pub opacity: f64,
    /// Degrees, counter-clockwise as seen on the page.
    pub rotate: f64,
    pub anchor: Anchor,
    /// Distance from the page edge, points.
    pub margin: f64,
    /// Extra offset in page space (x right, y down).
    pub offset: (f64, f64),
    /// Draw beneath the page content instead of over it.
    pub under: bool,
}

/// Text as WinAnsi bytes (what the standard fonts can show).
fn win_ansi(s: &str) -> Result<Vec<u8>> {
    s.chars()
        .map(|c| match c as u32 {
            0x20..=0x7E | 0xA0..=0xFF => Ok(c as u8),
            0x20AC => Ok(0x80),
            0x2022 => Ok(0x95),
            0x2013 => Ok(0x96),
            0x2014 => Ok(0x97),
            0x2018 => Ok(0x91),
            0x2019 => Ok(0x92),
            0x201C => Ok(0x93),
            0x201D => Ok(0x94),
            0x2026 => Ok(0x85),
            0x2122 => Ok(0x99),
            _ => Err(invalid(format!("`{c}` can't be drawn with the standard fonts; stamps support Latin-1 text"))),
        })
        .collect()
}

fn pdf_string(b: &[u8]) -> String {
    let mut s = String::from("(");
    for &c in b {
        match c {
            b'(' | b')' | b'\\' => {
                s.push('\\');
                s.push(c as char);
            }
            0x20..=0x7E => s.push(c as char),
            _ => s.push_str(&format!("\\{c:03o}")),
        }
    }
    s.push(')');
    s
}

fn bad(e: impl std::fmt::Display) -> Error {
    Error::new(ErrorKind::InvalidPdf, e.to_string())
}

/// The page's resource dictionary as an object it owns or shares by reference, created from
/// the inherited one when the page has none of its own.
fn resources_mut(doc: &mut Document, page: ObjectId) -> Result<&mut Dictionary> {
    let own = doc.get_dictionary(page).map_err(bad)?.get(b"Resources").ok().cloned();
    let target = match own {
        Some(Object::Reference(id)) => Some(id),
        Some(Object::Dictionary(_)) => None,
        _ => {
            let inh = inherited(doc, page, b"Resources").map(|o| resolve(doc, o).clone()).and_then(|o| o.as_dict().ok().cloned()).unwrap_or_default();
            doc.get_dictionary_mut(page).map_err(bad)?.set("Resources", Object::Dictionary(inh));
            None
        }
    };
    match target {
        Some(id) => doc.get_dictionary_mut(id).map_err(bad),
        None => doc.get_dictionary_mut(page).map_err(bad)?.get_mut(b"Resources").map_err(bad)?.as_dict_mut().map_err(bad),
    }
}

/// Add `value` under a fresh name in the resource category `cat` (`Font`, `ExtGState`).
fn add_resource(doc: &mut Document, page: ObjectId, cat: &[u8], prefix: &str, value: ObjectId) -> Result<String> {
    // The category may be a shared, referenced dictionary.
    let cat_ref = resources_mut(doc, page)?.get(cat).ok().and_then(|o| o.as_reference().ok());
    let existing: Vec<Vec<u8>> = match cat_ref {
        Some(id) => doc.get_dictionary(id).map(|d| d.iter().map(|(k, _)| k.clone()).collect()).unwrap_or_default(),
        None => resources_mut(doc, page)?.get(cat).ok().and_then(|o| o.as_dict().ok()).map(|d| d.iter().map(|(k, _)| k.clone()).collect()).unwrap_or_default(),
    };
    let mut n = 0;
    let name = loop {
        let cand = format!("{prefix}{n}");
        if !existing.iter().any(|k| k == cand.as_bytes()) {
            break cand;
        }
        n += 1;
    };
    match cat_ref {
        Some(id) => doc.get_dictionary_mut(id).map_err(bad)?.set(name.as_bytes().to_vec(), Object::Reference(value)),
        None => {
            let res = resources_mut(doc, page)?;
            if !matches!(res.get(cat), Ok(Object::Dictionary(_))) {
                res.set(cat.to_vec(), Object::Dictionary(Dictionary::new()));
            }
            res.get_mut(cat).map_err(bad)?.as_dict_mut().map_err(bad)?.set(name.as_bytes().to_vec(), Object::Reference(value));
        }
    }
    Ok(name)
}

/// Add content around and after (or before, `under`) a page's own.
pub(crate) fn add_content(doc: &mut Document, page: ObjectId, content: Vec<u8>, under: bool) -> Result<()> {
    let existing: Vec<Object> = {
        let d = doc.get_dictionary(page).map_err(bad)?;
        match d.get(b"Contents").ok().map(|o| (o.clone(), resolve(doc, o).clone())) {
            Some((Object::Reference(r), Object::Stream(_))) => vec![Object::Reference(r)],
            Some((_, Object::Array(a))) => a,
            Some((s @ Object::Stream(_), _)) => vec![Object::Reference(doc.add_object(s))],
            _ => vec![],
        }
    };
    let mk = |doc: &mut Document, data: Vec<u8>| {
        let mut s = Stream::new(Dictionary::new(), data);
        let _ = s.compress();
        Object::Reference(doc.add_object(s))
    };
    let mut list = Vec::new();
    if under {
        list.push(mk(doc, content));
        list.extend(existing);
    } else {
        list.push(mk(doc, b"q\n".to_vec()));
        list.extend(existing);
        let mut tail = b"\nQ\n".to_vec();
        tail.extend(content);
        list.push(mk(doc, tail));
    }
    doc.get_dictionary_mut(page).map_err(bad)?.set("Contents", Object::Array(list));
    Ok(())
}

/// Stamp `items` (0-based page, text) with `spec`. Returns each stamp's page-space box.
pub fn stamp(doc: &mut Document, items: &[(usize, String)], spec: &StampSpec) -> Result<Vec<[f64; 4]>> {
    if !(spec.size > 0.0 && spec.size < 2000.0) {
        return Err(invalid("the font size must be between 0 and 2000 points"));
    }
    let ids = page_ids(doc);
    let mut font = Dictionary::new();
    font.set("Type", Object::Name(b"Font".to_vec()));
    font.set("Subtype", Object::Name(b"Type1".to_vec()));
    font.set("BaseFont", Object::Name(spec.font.base().to_vec()));
    font.set("Encoding", Object::Name(b"WinAnsiEncoding".to_vec()));
    let font_id = doc.add_object(font);
    let gs_id = (spec.opacity < 1.0).then(|| {
        let mut gs = Dictionary::new();
        gs.set("Type", Object::Name(b"ExtGState".to_vec()));
        gs.set("ca", Object::Real(spec.opacity.clamp(0.0, 1.0) as f32));
        gs.set("CA", Object::Real(spec.opacity.clamp(0.0, 1.0) as f32));
        doc.add_object(gs)
    });
    let mut boxes = Vec::new();
    for (p, text) in items {
        let id = *ids.get(*p).ok_or_else(|| Error::page(*p, ids.len()))?;
        let bytes = win_ansi(text)?;
        let g = PageGeom::of(doc, id);
        let (pw, ph) = g.size();
        let size = spec.size;
        let w = bytes.iter().map(|&c| spec.font.width(c)).sum::<f64>() * size / 1000.0;
        let (cap, desc) = match spec.font {
            StampFont::Courier | StampFont::CourierBold => (0.57 * size, 0.157 * size),
            _ => (0.718 * size, 0.207 * size),
        };
        let (ha, va) = spec.anchor.align();
        let m = spec.margin;
        let ax = [m, pw / 2.0, pw - m][ha as usize] + spec.offset.0;
        let ay = [m, ph / 2.0, ph - m][va as usize] + spec.offset.1;
        let dx = [0.0, -w / 2.0, -w][ha as usize];
        let dy = [cap, cap / 2.0, -desc][va as usize];
        let rot = Affine::rotate(-spec.rotate.to_radians());
        let local = Affine::translate((ax, ay)) * rot * Affine::translate((dx, dy));
        let on_page = local * Affine::new([size, 0.0, 0.0, -size, 0.0, 0.0]);
        let user = g.to_page().inverse() * on_page;
        let c = user.as_coeffs();
        // The stamp's box in page space, for the report.
        let corners = [(0.0, desc), (w, desc), (w, -cap), (0.0, -cap)].map(|(x, y)| local * kurbo::Point::new(x, y));
        boxes.push([
            corners.iter().map(|p| p.x).fold(f64::INFINITY, f64::min),
            corners.iter().map(|p| p.y).fold(f64::INFINITY, f64::min),
            corners.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max),
            corners.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max),
        ]);
        let fname = add_resource(doc, id, b"Font", "RdrF", font_id)?;
        let gs = match gs_id {
            Some(g) => format!("/{} gs ", add_resource(doc, id, b"ExtGState", "RdrGS", g)?),
            None => String::new(),
        };
        let [r, gg, b] = spec.color;
        let content = format!(
            "q {gs}{} {} {} rg BT /{fname} 1 Tf {} {} {} {} {} {} Tm {} Tj ET Q\n",
            fmt(r),
            fmt(gg),
            fmt(b),
            fmt(c[0]),
            fmt(c[1]),
            fmt(c[2]),
            fmt(c[3]),
            fmt(c[4]),
            fmt(c[5]),
            pdf_string(&bytes)
        );
        add_content(doc, id, content.into_bytes(), spec.under)?;
    }
    let _ = dict_get;
    Ok(boxes)
}
