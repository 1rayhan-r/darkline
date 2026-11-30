//! Editing text where it stands, within PDF's limits. A page's text is glyph runs (one text
//! showing operator each: codes in a font, at positions), not paragraphs; there's no reflow.
//! [`runs`] reads each run's text through its font as the renderer does (`hayro-font`: the
//! font's `ToUnicode`, encoding and glyph names). [`edit`] changes one run: the glyphs before and
//! after the change stay exactly as they were (codes and kerning), the changed part is set in
//! the run's own font where its embedded program has the glyphs (a subset often lacks some),
//! then in another subset of the same face the document embeds ([`super::faces`]: the Arm
//! manual's LiberationSerif is eight subsets), and otherwise in the standard font that matches it
//! best (Times, Helvetica or Courier, in its weight and slant), which the result says, so the app
//! can say so.

use super::content::{Operation, encode, parse};
use super::redact::{FontInfo, font_info};
use super::stamp::{add_resource, new_stream, win_ansi};
use super::{EditDoc, PageGeom};
use crate::pdf::{Dict, Obj, Ref};
use crate::util::invalid;
use hayro_font::{FontCache, FontGlyph, FontQuery, GlyphId};
use kurbo::{Affine, Point};
use reader_core::{Error, ErrorKind, Result};
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub use super::faces::{Search, generation as fonts_generation, prepare as prepare_fonts, ready as fonts_ready, set_font_cache_dir};

/// A run of text: one text showing operator.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// Its place among the page's text showing operators (what [`edit`] takes).
    pub index: usize,
    pub text: String,
    /// Page space.
    pub rect: [f64; 4],
    /// The font size, in page space points.
    pub size: f64,
    /// The font's name (without a subset's tag).
    pub font: String,
    /// Why it can't be edited, when it can't.
    pub blocked: Option<String>,
}

/// What a run's font can set: the characters its embedded program has (or, for a font that
/// isn't embedded, the standard encoding's), and the standard font that stands in for the rest.
#[derive(Clone, Debug, PartialEq)]
pub struct Coverage {
    pub font: String,
    pub chars: HashSet<char>,
    pub embedded: bool,
    pub substitute: &'static str,
}

/// How an edit was set: the standard font used for characters the run's font lacks, if any.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Setting {
    pub substitute: Option<&'static str>,
    pub missing: Vec<char>,
}

/// A TJ adjustment at least this far right (thousandths of an em) is a word space: TeX and
/// others space words that way, with no space glyph.
const WORD: f64 = -180.0;

#[derive(Clone, Debug)]
enum Kind {
    Code(Vec<u8>),
    Gap(f64),
}

/// One character (or ligature) of a run, with the kerning before it.
#[derive(Clone, Debug)]
struct Piece {
    ch: String,
    kind: Kind,
    pre: f64,
    /// Where it starts on the page (x, page space).
    x: f64,
}

struct Show {
    op: usize,
    font: Vec<u8>,
    size: f64,
    pieces: Vec<Piece>,
    trailing: f64,
    rect: [f64; 4],
    page_size: f64,
    blocked: Option<String>,
    /// Each glyph drawn: its program's code and the matrix taking its outline (1000 units to
    /// the em) to page space.
    glyphs: Vec<(u32, Affine)>,
    /// Where it ends (x, page space), and the fill colour it's drawn in.
    end: f64,
    color: [f32; 3],
}

/// A run's font: its widths, its program (when it loads), and the map back from characters.
pub(super) struct Face<'a> {
    info: FontInfo,
    /// Its face, as its sibling subsets share it ([`face_key`]), and its object.
    key: String,
    own: Option<Ref>,
    /// The codes its ToUnicode map gives characters for (two-byte fonts).
    mapped: Vec<u32>,
    font: Option<hayro_font::Font<'a>>,
    name: String,
    embedded: bool,
    type3: bool,
    flags: i64,
    italic: bool,
    inverse: OnceCell<HashMap<char, Vec<u8>>>,
}

fn resolver() -> hayro_font::FontResolverFn {
    Arc::new(|q: &FontQuery| match q {
        FontQuery::Standard(s) => Some(s.get_font_data()),
        FontQuery::Fallback(_) => None,
    })
}

fn cmaps() -> hayro_font::CMapResolverFn {
    Arc::new(hayro_font::hayro_cmap::load_embedded)
}

/// WinAnsi codes and their characters, for fonts whose program doesn't load.
fn win_ansi_table() -> HashMap<u32, char> {
    let extra = "€‚ƒ„…†‡ˆ‰Š‹ŒŽ‘’“”•–—˜™š›œžŸ";
    (0x20u32..0x7f).chain(0xa0..=0xff).filter_map(char::from_u32).chain(extra.chars()).filter_map(|c| win_ansi(&c.to_string()).ok().filter(|b| b.len() == 1).map(|b| (b[0] as u32, c))).collect()
}

/// A font's name without a subset's tag (`ABCDEF+`).
fn base_name(dict: &Dict) -> String {
    let base = String::from_utf8_lossy(dict.name(b"BaseFont").unwrap_or(b"")).into_owned();
    match base.split_once('+') {
        Some((tag, rest)) if tag.len() == 6 && tag.chars().all(|c| c.is_ascii_uppercase()) => rest.to_string(),
        _ => base,
    }
}

/// The codes a ToUnicode map gives characters for: its `bfchar` and `bfrange` sources, at most
/// 65,536 of them.
fn cmap_codes(cmap: &[u8]) -> Vec<u32> {
    const MAX: usize = 1 << 16;
    let mut out = Vec::new();
    // In a bfchar entry (source, target) or a bfrange one (low, high, target): the items read.
    let (mut per, mut items, mut depth) = (0, Vec::<Option<u32>>::new(), 0usize);
    let mut i = 0;
    while i < cmap.len() && out.len() < MAX {
        let b = cmap[i];
        let item = match b {
            b'<' => {
                let end = cmap[i + 1..].iter().position(|x| *x == b'>').map_or(cmap.len(), |p| i + 1 + p);
                let hex: String = cmap[i + 1..end].iter().filter(|x| !x.is_ascii_whitespace()).map(|x| *x as char).collect();
                i = end + 1;
                (depth == 0).then(|| u32::from_str_radix(&hex, 16).ok())
            }
            b'[' => {
                depth += 1;
                i += 1;
                None
            }
            b']' => {
                depth = depth.saturating_sub(1);
                i += 1;
                (depth == 0).then_some(None)
            }
            b'%' => {
                i += cmap[i..].iter().position(|x| *x == b'\n').unwrap_or(cmap.len() - i);
                None
            }
            b'/' | b'a'..=b'z' | b'A'..=b'Z' => {
                let end = cmap[i + 1..].iter().position(|x| !x.is_ascii_alphanumeric()).map_or(cmap.len(), |p| i + 1 + p);
                let word = &cmap[i..end];
                i = end;
                match word {
                    b"beginbfchar" => (per, items) = (2, Vec::new()),
                    b"beginbfrange" => (per, items) = (3, Vec::new()),
                    b"endbfchar" | b"endbfrange" => per = 0,
                    _ => {}
                }
                (word[0] == b'/' && depth == 0).then_some(None)
            }
            _ => {
                i += 1;
                None
            }
        };
        let Some(item) = item.filter(|_| per > 0) else { continue };
        items.push(item);
        if items.len() < per {
            continue;
        }
        match (per, items[0], items.get(1).copied().flatten()) {
            (2, Some(c), _) => out.push(c),
            (3, Some(lo), Some(hi)) if lo <= hi => out.extend((lo..=hi).take(MAX - out.len())),
            _ => {}
        }
        items.clear();
    }
    out
}

/// What sibling subsets of a face share: its name, its subtype and whether its codes are two
/// bytes (each subset's own codes and widths are its own).
pub(super) fn face_key(dict: &Dict) -> String {
    let subtype = String::from_utf8_lossy(dict.name(b"Subtype").unwrap_or(b"")).into_owned();
    format!("{}\u{0}{subtype}", base_name(dict))
}

impl<'a> Face<'a> {
    pub(super) fn load(d: &'a EditDoc, cache: &FontCache<'a>, entry: &Obj) -> Face<'a> {
        let dict = d.resolve(entry).as_dict().cloned().unwrap_or_default();
        let info = font_info(d, &dict);
        let name = base_name(&dict);
        let key = face_key(&dict);
        let mapped = match d.dget(&dict, b"ToUnicode") {
            Some(Obj::Stream(s)) if info.two_byte => d.stream_decoded(&s).map(|b| cmap_codes(&b)).unwrap_or_default(),
            _ => Vec::new(),
        };
        let fd = d
            .dget(&dict, b"FontDescriptor")
            .or_else(|| d.dget(&dict, b"DescendantFonts").and_then(|a| a.as_array().and_then(|a| a.first().cloned())).map(|x| d.resolve(&x)).and_then(|x| x.as_dict().and_then(|x| d.dget(x, b"FontDescriptor"))))
            .and_then(|x| x.as_dict().cloned())
            .unwrap_or_default();
        let embedded = [b"FontFile".as_slice(), b"FontFile2", b"FontFile3"].iter().any(|k| fd.has(k));
        let flags = d.dget(&fd, b"Flags").and_then(|x| x.as_f64()).unwrap_or(0.0) as i64;
        let italic = d.dget(&fd, b"ItalicAngle").and_then(|x| x.as_f64()).is_some_and(|a| a.abs() > 0.5) || flags & 64 != 0;
        let font = entry
            .as_ref()
            .filter(|r| (r.src as usize) < d.source_count())
            .and_then(|r| d.source(r.src as usize).hayro_dict(r.num, r.gn))
            .and_then(|hd| cache.font(&hd, &resolver(), &cmaps()));
        let type3 = dict.name(b"Subtype") == Some(b"Type3");
        Face { info, key, own: entry.as_ref(), mapped, font, name, embedded, type3, flags, italic, inverse: OnceCell::new() }
    }

    /// The text code `code` stands for.
    fn decode(&self, code: u32) -> Option<String> {
        match &self.font {
            Some(f) => match f.glyph(f.map_code(code), code) {
                FontGlyph::Outline(g) => g.as_unicode().map(|b| match b {
                    hayro_font::hayro_cmap::BfString::Char(c) => c.to_string(),
                    hayro_font::hayro_cmap::BfString::String(s) => s,
                }),
                FontGlyph::Type3(_) => None,
            },
            None if !self.info.two_byte && !self.embedded => win_ansi_table().get(&code).map(|c| c.to_string()),
            None => None,
        }
    }

    /// Whether the font's program draws `code` (a subset's missing glyphs map to nothing, or
    /// to an empty outline, or have no width).
    fn draws(&self, code: u32, ch: char) -> bool {
        if self.info.widths.get(&code).is_some_and(|w| *w <= 0.0) && !ch.is_whitespace() {
            return false;
        }
        match &self.font {
            Some(f) => {
                let gid = f.map_code(code);
                if gid == GlyphId::NOTDEF {
                    return false;
                }
                match f.glyph(gid, code) {
                    FontGlyph::Outline(g) => ch.is_whitespace() || !g.outline().elements().is_empty(),
                    FontGlyph::Type3(_) => false,
                }
            }
            None => !self.embedded,
        }
    }

    fn bytes(&self, code: u32) -> Vec<u8> {
        if self.info.two_byte { vec![(code >> 8) as u8, code as u8] } else { vec![code as u8] }
    }

    /// Each character the font can set, and its code (the first code found for it).
    pub(super) fn inverse(&self) -> &HashMap<char, Vec<u8>> {
        self.inverse.get_or_init(|| {
            // A two-byte font's codes: those with widths, and those its ToUnicode maps (a glyph
            // of the default width isn't in the widths: the Arm manual's LiberationSerif sets
            // its digits and half its lowercase at its default 500).
            let codes: Vec<u32> = if self.info.two_byte {
                let mut c: Vec<u32> = self.info.widths.keys().copied().chain(self.mapped.iter().copied()).filter(|c| *c <= 0xffff).collect();
                c.sort_unstable();
                c.dedup();
                c
            } else {
                (0..=255).collect()
            };
            let mut m = HashMap::new();
            for code in codes {
                let Some(s) = self.decode(code) else { continue };
                let mut chars = s.chars();
                let (Some(ch), None) = (chars.next(), chars.next()) else { continue };
                if !m.contains_key(&ch) && self.draws(code, ch) {
                    m.insert(ch, self.bytes(code));
                }
            }
            m
        })
    }

    /// The standard font that best matches this one.
    fn substitute(&self) -> &'static str {
        let n = self.name.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
        let mono = self.flags & 1 != 0 || has(&["courier", "mono", "cmtt", "sftt", "consol", "menlo", "code"]);
        let serif = self.flags & 2 != 0 || has(&["times", "roman", "serif", "cmr", "nimbusrom", "georgia", "garamond", "minion", "cambria", "palatino", "caslon", "baskerville", "sfrm", "lmroman", "libertine", "book"]);
        let bold = self.flags & (1 << 18) != 0 || has(&["bold", "black", "heavy", "semibold", "demi", "medi", "cmbx", "sfbx"]);
        let italic = self.italic || has(&["italic", "oblique", "ital", "cmti", "cmsl", "sfti", "sfsl"]);
        let sans = has(&["sans", "helvetica", "arial", "grotesk", "gothic"]);
        match (mono, serif && !sans, bold, italic) {
            (true, _, false, false) => "Courier",
            (true, _, true, false) => "Courier-Bold",
            (true, _, false, true) => "Courier-Oblique",
            (true, _, true, true) => "Courier-BoldOblique",
            (false, true, false, false) => "Times-Roman",
            (false, true, true, false) => "Times-Bold",
            (false, true, false, true) => "Times-Italic",
            (false, true, true, true) => "Times-BoldItalic",
            (false, false, false, false) => "Helvetica",
            (false, false, true, false) => "Helvetica-Bold",
            (false, false, false, true) => "Helvetica-Oblique",
            (false, false, true, true) => "Helvetica-BoldOblique",
        }
    }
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
    fill: [f32; 3],
}

/// A fill colour from gray, RGB or CMYK components.
fn device_color(v: &[f64]) -> Option<[f32; 3]> {
    let c = |x: f64| x.clamp(0.0, 1.0) as f32;
    match v {
        [g] => Some([c(*g); 3]),
        [r, g, b] => Some([c(*r), c(*g), c(*b)]),
        [cy, m, y, k] => Some([c((1.0 - cy) * (1.0 - k)), c((1.0 - m) * (1.0 - k)), c((1.0 - y) * (1.0 - k))]),
        _ => None,
    }
}

fn affine_of(ops: &[Obj]) -> Option<Affine> {
    let v: Vec<f64> = ops.iter().filter_map(|o| o.as_f64()).collect();
    (v.len() == 6).then(|| Affine::new([v[0], v[1], v[2], v[3], v[4], v[5]]))
}

/// A page's content, parsed, with its text runs.
struct Walk {
    ops: Vec<Operation>,
    shows: Vec<Show>,
    fonts: Dict,
    pid: Ref,
}

fn walk<'a>(d: &'a EditDoc, page: usize, cache: &FontCache<'a>, faces: &mut HashMap<Vec<u8>, Face<'a>>) -> Result<Walk> {
    let pid = d.page(page)?;
    let g = PageGeom::of(d, pid);
    let to_page = g.to_page();
    let pd = d.get_dict(pid).ok_or_else(|| Error::new(ErrorKind::InvalidPdf, "page object missing"))?;
    let mut content = Vec::new();
    let parts: Vec<Obj> = match pd.get(b"Contents").map(|c| d.resolve(c)) {
        Some(Obj::Array(a)) => a,
        Some(s @ Obj::Stream(_)) => vec![s],
        _ => vec![],
    };
    for part in parts {
        if let Obj::Stream(s) = d.resolve(&part) {
            content.extend(d.stream_decoded(&s).ok_or_else(|| Error::new(ErrorKind::Unsupported, format!("page {}: a content stream doesn't decode", page + 1)))?);
            content.push(b'\n');
        }
    }
    let res = d.inherited(pid, b"Resources").map(|o| d.resolve(&o)).and_then(|o| o.as_dict().cloned()).unwrap_or_default();
    let fonts = d.dget(&res, b"Font").and_then(|f| f.as_dict().cloned()).unwrap_or_default();
    let ops = parse(&content);
    let mut gs = GState { ctm: Affine::IDENTITY, font: None, size: 0.0, tc: 0.0, tw: 0.0, th: 1.0, tl: 0.0, rise: 0.0, fill: [0.0; 3] };
    let mut stack: Vec<GState> = Vec::new();
    let (mut tm, mut tlm) = (Affine::IDENTITY, Affine::IDENTITY);
    let mut shows = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        let o = op.operands.as_slice();
        let n = |k: usize| o.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0);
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
            "BT" => (tm, tlm) = (Affine::IDENTITY, Affine::IDENTITY),
            "Tf" => {
                gs.font = o.first().and_then(|x| x.as_name()).map(|x| x.to_vec());
                gs.size = n(1);
            }
            "g" | "rg" | "k" | "sc" | "scn" => {
                let v: Vec<f64> = o.iter().filter_map(|x| x.as_f64()).collect();
                if let Some(c) = device_color(&v) {
                    gs.fill = c;
                }
            }
            "Tc" => gs.tc = n(0),
            "Tw" => gs.tw = n(0),
            "Tz" => gs.th = n(0) / 100.0,
            "TL" => gs.tl = n(0),
            "Ts" => gs.rise = n(0),
            "Td" | "TD" => {
                if op.operator == "TD" {
                    gs.tl = -n(1);
                }
                tlm *= Affine::translate((n(0), n(1)));
                tm = tlm;
            }
            "Tm" => {
                if let Some(m) = affine_of(o) {
                    (tm, tlm) = (m, m);
                }
            }
            "T*" => {
                tlm *= Affine::translate((0.0, -gs.tl));
                tm = tlm;
            }
            "Tj" | "TJ" | "'" | "\"" => {
                let items: Vec<Obj> = match op.operator.as_str() {
                    "TJ" => o.first().and_then(|a| a.as_array().cloned()).unwrap_or_default(),
                    "Tj" => o.first().cloned().into_iter().collect(),
                    "'" => {
                        tlm *= Affine::translate((0.0, -gs.tl));
                        tm = tlm;
                        o.first().cloned().into_iter().collect()
                    }
                    _ => {
                        (gs.tw, gs.tc) = (n(0), n(1));
                        tlm *= Affine::translate((0.0, -gs.tl));
                        tm = tlm;
                        o.get(2).cloned().into_iter().collect()
                    }
                };
                let fname = gs.font.clone().unwrap_or_default();
                if !faces.contains_key(&fname) {
                    let face = match fonts.get(&fname) {
                        Some(entry) => Face::load(d, cache, entry),
                        None => Face::load(d, cache, &Obj::Null),
                    };
                    faces.insert(fname.clone(), face);
                }
                let f = &faces[&fname];
                let trm = |tm: Affine| gs.ctm * tm * Affine::new([gs.size * gs.th, 0.0, 0.0, gs.size, 0.0, gs.rise]);
                let m = (to_page * trm(tm)).as_coeffs();
                let mut blocked = None;
                if f.type3 {
                    blocked = Some("Text in a Type 3 font (drawn glyph by glyph) can't be edited.".to_string());
                } else if !f.info.known {
                    blocked = Some("This text's font uses an encoding the editor can't read.".into());
                } else if gs.size == 0.0 || m[1].abs() > 1e-3 * m[0].abs() || m[2].abs() > 1e-3 * m[3].abs() || m[0] <= 0.0 || m[3] >= 0.0 {
                    blocked = Some("Turned or slanted text can't be edited yet.".into());
                }
                let (mut pieces, mut pre, mut glyphs) = (Vec::new(), 0.0, Vec::new());
                let x_at = |tm: Affine| (to_page * trm(tm) * Point::ZERO).x;
                let mut bb = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
                let mut grow = |t: Affine, w: f64| {
                    for (x, y) in [(0.0, f.info.descent), (w, f.info.descent), (0.0, f.info.ascent), (w, f.info.ascent)] {
                        let p = to_page * t * Point::new(x, y);
                        bb = [bb[0].min(p.x), bb[1].min(p.y), bb[2].max(p.x), bb[3].max(p.y)];
                    }
                };
                for it in &items {
                    match it {
                        Obj::Str(bytes) => {
                            let step = if f.info.two_byte { 2 } else { 1 };
                            for cb in bytes.chunks(step) {
                                let code = cb.iter().fold(0u32, |a, &b| a << 8 | b as u32);
                                let w0 = f.info.widths.get(&code).copied().unwrap_or(f.info.default) * f.info.scale;
                                grow(trm(tm), w0);
                                let x = x_at(tm);
                                glyphs.push((code, to_page * trm(tm) * Affine::scale(0.001)));
                                let space = if step == 1 && code == 32 { gs.tw } else { 0.0 };
                                tm *= Affine::translate(((w0 * gs.size + gs.tc + space) * gs.th, 0.0));
                                let ch = f.decode(code).unwrap_or_else(|| {
                                    if blocked.is_none() {
                                        blocked = Some("This text's font doesn't say which characters its glyphs are, so it can't be read to edit.".into());
                                    }
                                    "\u{FFFD}".into()
                                });
                                pieces.push(Piece { ch, kind: Kind::Code(cb.to_vec()), pre: std::mem::take(&mut pre), x });
                            }
                        }
                        other => {
                            let Some(v) = other.as_f64() else { continue };
                            let x = x_at(tm);
                            tm *= Affine::translate((-v / 1000.0 * gs.size * gs.th, 0.0));
                            if v + pre <= WORD && !pieces.is_empty() {
                                pieces.push(Piece { ch: " ".into(), kind: Kind::Gap(v + pre), pre: 0.0, x });
                                pre = 0.0;
                            } else {
                                pre += v;
                            }
                        }
                    }
                }
                let page_size = (m[2] * m[2] + m[3] * m[3]).sqrt();
                if bb[0] > bb[2] {
                    bb = [0.0; 4];
                }
                let end = x_at(tm);
                shows.push(Show { op: i, font: fname, size: gs.size, pieces, trailing: pre, rect: bb, page_size, blocked, glyphs, end, color: gs.fill });
            }
            _ => {}
        }
    }
    Ok(Walk { ops, shows, fonts, pid })
}

/// The page's text runs, in content order.
pub fn runs(d: &EditDoc, page: usize) -> Result<Vec<Run>> {
    let cache = FontCache::new();
    let mut faces = HashMap::new();
    let w = walk(d, page, &cache, &mut faces)?;
    Ok(w.shows
        .iter()
        .enumerate()
        .map(|(index, s)| Run { index, text: s.pieces.iter().map(|p| p.ch.as_str()).collect(), rect: s.rect, size: s.page_size, font: faces[&s.font].name.clone(), blocked: s.blocked.clone() })
        .collect())
}

/// What run `index` of page `page` can be set in.
pub fn coverage(d: &EditDoc, page: usize, index: usize) -> Result<Coverage> {
    coverage_for(d, page, index, "", Search::Indexed)
}

/// [`coverage`], with those characters of `text` the run's font lacks that another subset of its
/// face in the document sets ([`super::faces`], looked for as far as `search` goes) counted in:
/// what setting the run to `text` uses the standard font for is what's left out.
pub fn coverage_for(d: &EditDoc, page: usize, index: usize, text: &str, search: Search) -> Result<Coverage> {
    let cache = FontCache::new();
    let mut faces = HashMap::new();
    let w = walk(d, page, &cache, &mut faces)?;
    let s = w.shows.get(index).ok_or_else(|| invalid("there's no such text on the page"))?;
    let f = &faces[&s.font];
    let mut chars: HashSet<char> = f.inverse().keys().copied().collect();
    // Spaces are always possible: as the space glyph, or as a word space between glyphs.
    chars.insert(' ');
    let mut lack: Vec<char> = text.chars().filter(|c| !chars.contains(c)).collect();
    lack.sort_unstable();
    lack.dedup();
    if f.embedded && !lack.is_empty() {
        chars.extend(super::faces::siblings(d, page, &f.key, f.own, &lack, search).into_keys());
    }
    Ok(Coverage { font: f.name.clone(), chars, embedded: f.embedded, substitute: f.substitute() })
}

/// How run `index` looks set to `text`: what [`edit`] draws, glyph by glyph, worked out by making
/// the edit on a copy, so the line being typed looks as it will on the page.
#[derive(Clone, Debug, Default)]
pub struct Preview {
    /// Each glyph's outline, in page space.
    pub glyphs: Vec<kurbo::BezPath>,
    /// Where the caret goes before each character of the text, and after the last (x, page
    /// space).
    pub carets: Vec<f64>,
    /// The line's area (page space) and its fill colour.
    pub rect: [f64; 4],
    pub color: [f32; 3],
    pub setting: Setting,
}

/// A standard font as the edit registers its substitute (WinAnsi-encoded, not embedded), for a
/// run whose font is one of those new objects, which the font loader can't read from the file.
fn standard<'a>(cache: &FontCache<'a>, name: &str) -> Option<hayro_font::Font<'a>> {
    macro_rules! dict {
        ($($n:literal),*) => {
            match name {
                $($n => concat!("<</Type/Font/Subtype/Type1/BaseFont/", $n, "/Encoding/WinAnsiEncoding>> BX").as_bytes(),)*
                _ => return None,
            }
        };
    }
    let bytes: &'static [u8] = dict!("Times-Roman", "Times-Bold", "Times-Italic", "Times-BoldItalic", "Helvetica", "Helvetica-Bold", "Helvetica-Oblique", "Helvetica-BoldOblique", "Courier", "Courier-Bold", "Courier-Oblique", "Courier-BoldOblique");
    let mut ops = hayro_interpret::hayro_syntax::content::UntypedIter::new(bytes);
    let dict = match ops.next()?.operands().next()? {
        hayro_interpret::hayro_syntax::object::Object::Dict(d) => d,
        _ => return None,
    };
    cache.font(dict, &resolver(), &cmaps())
}

/// [`Preview`] glyphs for a screen drawing page space at `scale` device pixels per point: hinted
/// at their size there with the baseline on a whole pixel, as the renderer draws them (horizontal
/// text from 4 to 128 pixels to the em), so the line looks the same while it's typed.
pub fn preview(d: &EditDoc, page: usize, index: usize, text: &str, scale: f64, search: Search) -> Result<Preview> {
    let hinting = hayro_font::HintingCache::new();
    let before = runs(d, page)?.len();
    let mut copy = d.clone();
    let setting = edit_with(&mut copy, page, index, text, search)?;
    let cache = FontCache::new();
    let mut faces = HashMap::new();
    let w = walk(&copy, page, &cache, &mut faces)?;
    // The edit's runs: one, or more where a substitute font takes over and hands back.
    let shows = w.shows.get(index..=index + w.shows.len().saturating_sub(before)).unwrap_or_default();
    let mut set: Vec<(char, f64)> = Vec::new();
    let mut p = Preview { setting, rect: [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], color: shows.first().map_or([0.0; 3], |s| s.color), ..Default::default() };
    for s in shows {
        let f = &faces[&s.font];
        if let Some(font) = f.font.clone().or_else(|| standard(&cache, &f.name).filter(|_| !f.embedded)) {
            for (code, m) in &s.glyphs {
                if let FontGlyph::Outline(g) = font.glyph(font.map_code(*code), *code) {
                    let device = Affine::scale(scale) * *m;
                    let [a, b, c, dd, e, f] = device.as_coeffs();
                    let ppem = dd.abs() * 1000.0;
                    let hinted = (scale > 0.0 && b == 0.0 && (4.0..=128.0).contains(&ppem)).then(|| g.hinted_outline(ppem as f32, &hinting)).flatten();
                    p.glyphs.push(match hinted {
                        Some(h) => Affine::scale(1.0 / scale) * Affine::new([a, b, c, dd, e, f.round()]) * h,
                        None => *m * g.outline(),
                    });
                }
            }
        }
        for (k, piece) in s.pieces.iter().enumerate() {
            let next = s.pieces.get(k + 1).map_or(s.end, |n| n.x);
            let n = piece.ch.chars().count().max(1);
            set.extend(piece.ch.chars().enumerate().map(|(i, c)| (c, piece.x + (next - piece.x) * i as f64 / n as f64)));
        }
        p.rect = [p.rect[0].min(s.rect[0]), p.rect[1].min(s.rect[1]), p.rect[2].max(s.rect[2]), p.rect[3].max(s.rect[3])];
    }
    // A caret before each typed character: where its glyph starts, or (one the edit folded into
    // its neighbour, as two spaces into one word space) where the next one does.
    let end = shows.last().map_or(0.0, |s| s.end);
    let mut k = 0;
    for ch in text.chars() {
        p.carets.push(set.get(k).map_or(end, |g| g.1));
        if set.get(k).is_some_and(|g| g.0 == ch) {
            k += 1;
        }
    }
    p.carets.push(end);
    Ok(p)
}

/// The placeholder a substitute font's name takes until it is registered in the page's resources;
/// a sibling subset's is this followed by its number among the edit's siblings.
const SUB: &[u8] = b"RdrTSub";
const SIB: &str = "RdrTSib";

/// What a segment of an edited run is set in.
#[derive(Clone, Copy, PartialEq)]
enum Set {
    Own,
    /// The edit's sibling subset with this number.
    Sibling(usize),
    Standard,
}

/// Set run `index` of page `page` to `text` (see the module's notes).
pub fn edit(d: &mut EditDoc, page: usize, index: usize, text: &str) -> Result<Setting> {
    edit_with(d, page, index, text, Search::Full)
}

/// [`edit`], looking for what the run's font lacks in its siblings as far as `search` goes.
fn edit_with(d: &mut EditDoc, page: usize, index: usize, text: &str, search: Search) -> Result<Setting> {
    let (mut ops, op, new_ops, sub, siblings, setting, pid, fonts) = {
        let cache = FontCache::new();
        let mut faces = HashMap::new();
        let w = walk(d, page, &cache, &mut faces)?;
        let s = w.shows.get(index).ok_or_else(|| invalid("there's no such text on the page"))?;
        if let Some(b) = &s.blocked {
            return Err(invalid(b.clone()));
        }
        let f = &faces[&s.font];
        // The pieces the edit keeps at each end.
        let (mut head, mut at) = (0, 0);
        while head < s.pieces.len() && text[at..].starts_with(s.pieces[head].ch.as_str()) {
            at += s.pieces[head].ch.len();
            head += 1;
        }
        let (mut tail, mut end) = (0, text.len());
        while tail < s.pieces.len() - head && text[at..end].ends_with(s.pieces[s.pieces.len() - 1 - tail].ch.as_str()) {
            end -= s.pieces[s.pieces.len() - 1 - tail].ch.len();
            tail += 1;
        }
        let middle = &text[at..end];
        let gaps: Vec<f64> = s.pieces.iter().filter_map(|p| if let Kind::Gap(v) = p.kind { Some(v) } else { None }).collect();
        let gap = if gaps.is_empty() { -280.0 } else { gaps.iter().sum::<f64>() / gaps.len() as f64 };
        // What the run's font lacks, from other subsets of its face where the document has them:
        // their objects (registered on the page later) and their own codes for each character.
        let mut lack: Vec<char> = middle.chars().filter(|c| *c != ' ' && !f.inverse().contains_key(c)).collect();
        lack.sort_unstable();
        lack.dedup();
        let found = if f.embedded && !f.type3 { super::faces::siblings(d, page, &f.key, f.own, &lack, search) } else { HashMap::new() };
        let mut siblings: Vec<Ref> = found.values().copied().collect();
        siblings.sort_unstable();
        siblings.dedup();
        let sibling_faces: Vec<Face> = siblings.iter().map(|r| Face::load(d, &cache, &Obj::Ref(*r))).collect();
        // Segments: (what they're set in, pieces).
        let mut segs: Vec<(Set, Vec<Piece>)> = vec![(Set::Own, s.pieces[..head].to_vec())];
        let mut setting = Setting::default();
        let mut impossible = Vec::new();
        for ch in middle.chars() {
            let cur = segs.last().map_or(Set::Own, |x| x.0);
            let sibling = |set: Set| match set {
                Set::Sibling(k) => sibling_faces[k].inverse().get(&ch).cloned(),
                _ => None,
            };
            let piece = if let (' ', Some(b)) = (ch, sibling(cur)) {
                (cur, Kind::Code(b))
            } else if ch == ' ' && cur != Set::Standard {
                match f.inverse().get(&' ') {
                    Some(b) => (Set::Own, Kind::Code(b.clone())),
                    None => (Set::Own, Kind::Gap(gap)),
                }
            } else if let Some(b) = f.inverse().get(&ch).filter(|_| ch != ' ') {
                (Set::Own, Kind::Code(b.clone()))
            } else if let Some(k) = found.get(&ch).and_then(|r| siblings.iter().position(|x| x == r)) {
                match sibling(Set::Sibling(k)) {
                    Some(b) => (Set::Sibling(k), Kind::Code(b)),
                    None => {
                        impossible.push(ch);
                        continue;
                    }
                }
            } else if let Ok(b) = win_ansi(&ch.to_string()) {
                if ch != ' ' {
                    setting.missing.push(ch);
                }
                (Set::Standard, Kind::Code(b))
            } else {
                impossible.push(ch);
                continue;
            };
            let p = Piece { ch: ch.to_string(), kind: piece.1, pre: 0.0, x: 0.0 };
            match segs.last_mut() {
                Some((sub, v)) if *sub == piece.0 => v.push(p),
                _ => segs.push((piece.0, vec![p])),
            }
        }
        if !impossible.is_empty() {
            let list: String = impossible.iter().map(|c| format!("“{c}”")).collect::<Vec<_>>().join(", ");
            return Err(invalid(format!("{list} isn't in this text's font or in the standard fonts, so it can't be set")));
        }
        let suffix = s.pieces[s.pieces.len() - tail..].to_vec();
        match segs.last_mut() {
            Some((Set::Own, v)) => v.extend(suffix),
            _ => segs.push((Set::Own, suffix)),
        }
        if segs.iter().any(|x| x.0 == Set::Standard) {
            setting.substitute = Some(f.substitute());
        }
        setting.missing.dedup();
        // The operator's own line moves (' and ") stay, as their operators.
        let op = &w.ops[s.op];
        let mut new_ops = Vec::new();
        match op.operator.as_str() {
            "'" => new_ops.push(Operation::new("T*", vec![])),
            "\"" => {
                new_ops.push(Operation::new("Tw", vec![op.operands.first().cloned().unwrap_or(Obj::Int(0))]));
                new_ops.push(Operation::new("Tc", vec![op.operands.get(1).cloned().unwrap_or(Obj::Int(0))]));
                new_ops.push(Operation::new("T*", vec![]));
            }
            _ => {}
        }
        let last = segs.len() - 1;
        for (k, (set, pieces)) in segs.iter().enumerate() {
            let mut items: Vec<Obj> = Vec::new();
            let num = |items: &mut Vec<Obj>, v: f64| {
                if v == 0.0 {
                    return;
                }
                match items.last_mut() {
                    Some(Obj::Real(x)) => *x += v,
                    _ => items.push(Obj::Real(v)),
                }
            };
            for p in pieces {
                num(&mut items, p.pre);
                match &p.kind {
                    Kind::Gap(v) => num(&mut items, *v),
                    Kind::Code(b) => match items.last_mut() {
                        Some(Obj::Str(x)) => x.extend_from_slice(b),
                        _ => items.push(Obj::Str(b.clone())),
                    },
                }
            }
            if k == last {
                num(&mut items, s.trailing);
            }
            if items.is_empty() {
                continue;
            }
            let name = match set {
                Set::Own => None,
                Set::Standard => Some(SUB.to_vec()),
                Set::Sibling(n) => Some(format!("{SIB}{n}").into_bytes()),
            };
            if let Some(n) = &name {
                new_ops.push(Operation::new("Tf", vec![Obj::Name(n.clone()), Obj::from(s.size)]));
            }
            new_ops.push(Operation::new("TJ", vec![Obj::Array(items)]));
            if name.is_some() {
                new_ops.push(Operation::new("Tf", vec![Obj::Name(s.font.clone()), Obj::from(s.size)]));
            }
        }
        (w.ops, s.op, new_ops, setting.substitute, siblings, setting, w.pid, w.fonts)
    };
    // The substitute: one already on the page from an earlier edit, or a new standard font.
    let mut pd = d.get_dict(pid).ok_or_else(|| invalid("page object missing"))?;
    let sub_name = match sub {
        None => None,
        Some(base) => {
            let have = fonts.iter().find(|(k, v)| k.starts_with(b"RdrT") && d.resolve(v).as_dict().and_then(|x| x.name(b"BaseFont")) == Some(base.as_bytes())).map(|(k, _)| k.to_vec());
            Some(match have {
                Some(k) => k,
                None => {
                    let mut fd = Dict::new();
                    fd.set("Type", Obj::name(b"Font"));
                    fd.set("Subtype", Obj::name(b"Type1"));
                    fd.set("BaseFont", Obj::name(base.as_bytes()));
                    fd.set("Encoding", Obj::name(b"WinAnsiEncoding"));
                    let r = d.add(Obj::Dict(fd));
                    add_resource(d, pid, &mut pd, b"Font", "RdrT", r).into_bytes()
                }
            })
        }
    };
    // The sibling subsets, each under its name on the page (the one it has, if it's there already).
    let sibling_names: Vec<Vec<u8>> = siblings.iter().map(|r| add_resource(d, pid, &mut pd, b"Font", "RdrF", *r).into_bytes()).collect();
    let new_ops: Vec<Operation> = new_ops
        .into_iter()
        .map(|mut o| {
            let placeholder = (o.operator == "Tf").then(|| o.operands.first().and_then(|x| x.as_name()).map(<[u8]>::to_vec)).flatten();
            match placeholder {
                Some(n) if n == SUB => o.operands[0] = Obj::Name(sub_name.clone().unwrap_or_default()),
                Some(n) if n.starts_with(SIB.as_bytes()) => {
                    let k: usize = std::str::from_utf8(&n[SIB.len()..]).ok().and_then(|x| x.parse().ok()).unwrap_or(0);
                    o.operands[0] = Obj::Name(sibling_names.get(k).cloned().unwrap_or_default());
                }
                _ => {}
            }
            o
        })
        .collect();
    ops.splice(op..=op, new_ops);
    let cid = new_stream(d, &encode(&ops));
    pd.set("Contents", cid);
    d.set(pid, Obj::Dict(pd));
    Ok(setting)
}
