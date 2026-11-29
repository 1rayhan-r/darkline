//! Text the standard fonts can't set (Japanese, Greek, Arabic and the rest): set in a font of the
//! system's that has it (`reader_core::fonts`), shaped (HarfRust: Arabic's joined forms, marks
//! placed), in reading order (unicode-bidi: right to left where it reads so), and embedded as a
//! subset (subsetter) in a Type0 font: Identity-H, the subset's glyph ids as CIDs, and a
//! ToUnicode map so it reads back as typed. What the standard fonts can set stays theirs, drawn as
//! it always was.

use super::stamp::pdf_string;
use crate::pdf::{Data, Dict, EditDoc, Obj, Ref, StreamObj};
use skrifa::MetadataProvider;
use skrifa::raw::TableProvider;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use std::sync::Arc;

/// A face text is set in: a font's bytes and its index in them.
pub(crate) struct Face {
    data: Arc<dyn AsRef<[u8]> + Send + Sync>,
    index: u32,
    pub upem: f64,
    shaping: harfrust::ShaperData,
}

impl Face {
    /// A face with outlines (TrueType or CFF), embeddable when `embed` (its licence allows it, and
    /// not as bitmaps only).
    pub fn new(data: Arc<dyn AsRef<[u8]> + Send + Sync>, index: u32, embed: bool) -> Option<Face> {
        let f = skrifa::FontRef::from_index((*data).as_ref(), index).ok()?;
        let outlined = f.table_data(skrifa::Tag::new(b"glyf")).is_some() || f.table_data(skrifa::Tag::new(b"CFF ")).is_some();
        let fs_type = f.os2().map(|o| o.fs_type()).unwrap_or(0);
        if !outlined || embed && (fs_type & 0x000f == 0x0002 || fs_type & 0x0200 != 0) {
            return None;
        }
        let upem = f.head().ok()?.units_per_em().max(16) as f64;
        let shaping = harfrust::ShaperData::new(&harfrust::FontRef::from_index((*data).as_ref(), index).ok()?);
        Some(Face { data, index, upem, shaping })
    }

    pub fn bytes(&self) -> &[u8] {
        (*self.data).as_ref()
    }

    pub fn font(&self) -> Option<skrifa::FontRef<'_>> {
        skrifa::FontRef::from_index(self.bytes(), self.index).ok()
    }

    pub fn has(&self, c: char) -> bool {
        self.font().is_some_and(|f| f.charmap().map(c).is_some())
    }

    fn same(&self, data: &Arc<dyn AsRef<[u8]> + Send + Sync>, index: u32) -> bool {
        std::ptr::eq(self.bytes().as_ptr(), (**data).as_ref().as_ptr()) && self.index == index
    }
}

/// The faces a piece of text is set in, as it needs them: `find` gives the one for a character.
#[derive(Default)]
pub(crate) struct Faces {
    pub list: Vec<Face>,
    embed: bool,
    lang: Option<&'static str>,
}

impl Faces {
    /// For `text` (its language guessed from it: kana is Japanese, hangul Korean, which choose
    /// the Han characters' design); `embed`: only faces that may be embedded.
    pub fn new(text: &str, embed: bool) -> Faces {
        let lang = if text.chars().any(|c| matches!(c, '\u{3040}'..='\u{30ff}' | '\u{31f0}'..='\u{31ff}')) {
            Some("ja")
        } else if text.chars().any(|c| matches!(c, '\u{ac00}'..='\u{d7af}' | '\u{1100}'..='\u{11ff}' | '\u{3130}'..='\u{318f}')) {
            Some("ko")
        } else {
            None
        };
        Faces { list: Vec::new(), embed, lang }
    }

    /// A face for `c`: one already in use that has it, else the system's for its script.
    pub fn find(&mut self, c: char) -> Option<usize> {
        if let Some(i) = self.list.iter().position(|f| f.has(c)) {
            return Some(i);
        }
        let (data, index) = reader_core::fonts::covering(c, script_of(c), self.lang)?;
        if let Some(i) = self.list.iter().position(|f| f.same(&data, index)) {
            return Some(i);
        }
        self.list.push(Face::new(data, index, self.embed)?);
        Some(self.list.len() - 1)
    }
}

/// The script `c` is written in, as ISO 15924 (`Zyyy` for punctuation and the like).
fn script_of(c: char) -> [u8; 4] {
    let mut b = harfrust::UnicodeBuffer::new();
    b.push_str(c.encode_utf8(&mut [0; 4]));
    b.guess_segment_properties();
    b.script().tag().to_be_bytes()
}

/// A shaped glyph, in its face's units: its glyph id, advance, offset, and the text it stands for
/// (its cluster's, on the cluster's first glyph; empty on the rest).
#[derive(Clone, Debug)]
pub(crate) struct Glyph {
    pub gid: u16,
    pub adv: f64,
    pub dx: f64,
    pub dy: f64,
    pub text: String,
}

/// A line's parts, left to right as they're drawn.
#[derive(Debug)]
pub(crate) enum Piece {
    /// Characters the standard font sets (in drawing order).
    Base(String),
    /// Glyphs of face `.0`.
    Set(usize, Vec<Glyph>),
}

/// `text` (one line) as drawn, left to right: each character in the face `slot` says (none: the
/// standard font), a face's runs shaped together, right to left where the text reads so.
pub(crate) fn lay(text: &str, faces: &[Face], slot: &dyn Fn(char) -> Option<usize>) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    let info = unicode_bidi::BidiInfo::new(text, None);
    for para in &info.paragraphs {
        let (levels, runs) = info.visual_runs(para, para.range.clone());
        for run in runs {
            let rtl = levels[run.start].is_rtl();
            // The run's stretches of one slot, in reading order, then as drawn.
            let mut parts: Vec<(Option<usize>, std::ops::Range<usize>)> = Vec::new();
            for (i, c) in text[run.clone()].char_indices() {
                let (at, s) = (run.start + i, slot(c));
                match parts.last_mut() {
                    Some((p, r)) if *p == s => r.end = at + c.len_utf8(),
                    _ => parts.push((s, at..at + c.len_utf8())),
                }
            }
            if rtl {
                parts.reverse();
            }
            for (s, r) in parts {
                match s {
                    None => {
                        let t: String = if rtl { text[r].chars().rev().collect() } else { text[r].to_string() };
                        match out.last_mut() {
                            Some(Piece::Base(b)) => b.push_str(&t),
                            _ => out.push(Piece::Base(t)),
                        }
                    }
                    Some(f) => out.push(Piece::Set(f, shape(&faces[f], &text[r], rtl))),
                }
            }
        }
    }
    out
}

/// `s` shaped in `face`, its glyphs as drawn (left to right).
fn shape(face: &Face, s: &str, rtl: bool) -> Vec<Glyph> {
    let Ok(font) = harfrust::FontRef::from_index(face.bytes(), face.index) else { return Vec::new() };
    let shaper = face.shaping.shaper(&font).build();
    let mut b = harfrust::UnicodeBuffer::new();
    b.push_str(s);
    b.set_direction(if rtl { harfrust::Direction::RightToLeft } else { harfrust::Direction::LeftToRight });
    b.guess_segment_properties();
    let out = shaper.shape(b, harfrust::ShapeOptions::new());
    let mut starts: Vec<usize> = out.glyph_infos().iter().map(|g| g.cluster as usize).collect();
    starts.sort_unstable();
    starts.dedup();
    let mut seen = std::collections::HashSet::new();
    out.glyph_infos()
        .iter()
        .zip(out.glyph_positions())
        .map(|(g, p)| {
            let c = g.cluster as usize;
            let end = starts.iter().find(|&&x| x > c).copied().unwrap_or(s.len());
            let text = if seen.insert(c) { s.get(c..end).unwrap_or("").to_string() } else { String::new() };
            Glyph { gid: g.glyph_id as u16, adv: p.x_advance as f64, dx: p.x_offset as f64, dy: p.y_offset as f64, text }
        })
        .collect()
}

// ---- In PDF ----

/// What a line of a PDF appearance shows: codes of the standard font, and glyphs of a fallback
/// face (their ids the subset's), with its width in thousandths of an em.
pub(crate) struct Line {
    runs: Vec<Run>,
    pub width: f64,
}

enum Run {
    Base(Vec<u8>),
    Set(usize, Vec<Glyph>),
}

/// A face's glyphs a PDF appearance uses: their subset's ids, widths (thousandths of an em) and
/// text.
#[derive(Default)]
struct Used {
    remap: subsetter::GlyphRemapper,
    widths: BTreeMap<u16, f64>,
    text: BTreeMap<u16, String>,
}

/// Lines of an appearance in a standard font (`encode` gives its code for a character, `width` a
/// code's width in thousandths of an em), with what it lacks in fallback faces.
pub(crate) struct Setter<'a> {
    encode: &'a dyn Fn(char) -> Option<u8>,
    width: &'a dyn Fn(u8) -> f64,
    /// The code drawn for a character no font has (forms draw `?`); none: it's refused.
    missing: Option<u8>,
    faces: Faces,
    used: Vec<Used>,
    picks: HashMap<char, Option<Option<usize>>>,
    words: HashMap<String, f64>,
}

impl<'a> Setter<'a> {
    pub fn new(text: &str, encode: &'a dyn Fn(char) -> Option<u8>, width: &'a dyn Fn(u8) -> f64, missing: Option<u8>) -> Setter<'a> {
        Setter { encode, width, missing, faces: Faces::new(text, true), used: Vec::new(), picks: HashMap::new(), words: HashMap::new() }
    }

    /// Where `c` is set: the standard font (none), a face, or nowhere (outer none).
    fn pick(&mut self, c: char) -> Option<Option<usize>> {
        if let Some(p) = self.picks.get(&c) {
            return *p;
        }
        let p = if (self.encode)(c).is_some() {
            Some(None)
        } else if let Some(i) = self.faces.find(c) {
            Some(Some(i))
        } else {
            self.missing.map(|_| None)
        };
        self.picks.insert(c, p);
        p
    }

    /// `text` as a line; the error is a character no font has (when there's no `missing` code).
    pub fn line(&mut self, text: &str) -> Result<Line, char> {
        for c in text.chars() {
            if self.pick(c).is_none() {
                return Err(c);
            }
        }
        while self.used.len() < self.faces.list.len() {
            self.used.push(Used::default());
        }
        let picks = &self.picks;
        let pieces = lay(text, &self.faces.list, &|c| picks.get(&c).copied().flatten().flatten());
        let mut runs = Vec::new();
        let mut width = 0.0;
        for p in pieces {
            match p {
                Piece::Base(s) => {
                    let codes: Vec<u8> = s.chars().map(|c| (self.encode)(c).or(self.missing).unwrap_or(b'?')).collect();
                    width += codes.iter().map(|&c| (self.width)(c)).sum::<f64>();
                    runs.push(Run::Base(codes));
                }
                Piece::Set(f, glyphs) => {
                    let (face, used) = (&self.faces.list[f], &mut self.used[f]);
                    let k = 1000.0 / face.upem;
                    let metrics = face.font().map(|font| font.glyph_metrics(skrifa::instance::Size::unscaled(), skrifa::instance::LocationRef::default()));
                    let glyphs: Vec<Glyph> = glyphs
                        .into_iter()
                        .map(|g| {
                            let new = used.remap.remap(g.gid);
                            used.widths.entry(new).or_insert_with(|| metrics.as_ref().and_then(|m| m.advance_width(skrifa::GlyphId::new(g.gid as u32))).unwrap_or(g.adv as f32) as f64 * k);
                            if !g.text.is_empty() {
                                used.text.entry(new).or_insert_with(|| g.text.clone());
                            }
                            width += g.adv * k;
                            Glyph { gid: new, adv: g.adv * k, dx: g.dx * k, dy: g.dy * k, text: g.text }
                        })
                        .collect();
                    runs.push(Run::Set(f, glyphs));
                }
            }
        }
        if runs.is_empty() {
            runs.push(Run::Base(Vec::new()));
        }
        Ok(Line { runs, width })
    }

    /// A word's width in thousandths of an em (for wrapping; remembered).
    pub fn measure(&mut self, word: &str) -> Result<f64, char> {
        if let Some(w) = self.words.get(word) {
            return Ok(*w);
        }
        let w = self.line(word)?.width;
        self.words.insert(word.to_string(), w);
        Ok(w)
    }

    /// The operators showing `line` at `size` from the current point, the standard font's
    /// resource `base` the text state's font before and after: `(..) Tj` for text it sets alone,
    /// as it always was.
    pub fn show(&self, line: &Line, base: &str, size: f64) -> String {
        let mut s = String::new();
        let mut in_base = true;
        for (i, r) in line.runs.iter().enumerate() {
            if i > 0 {
                s.push(' ');
            }
            match r {
                Run::Base(codes) => {
                    if !in_base {
                        let _ = write!(s, "/{base} {size:.2} Tf ");
                        in_base = true;
                    }
                    let _ = write!(s, "{} Tj", pdf_string(codes));
                }
                Run::Set(f, glyphs) => {
                    let _ = write!(s, "/{} {size:.2} Tf ", name(*f));
                    in_base = false;
                    s.push_str(&glyph_ops(glyphs, &self.used[*f].widths, size));
                }
            }
        }
        if !in_base {
            let _ = write!(s, " /{base} {size:.2} Tf");
        }
        s
    }

    /// The fallback faces' fonts, as resources (name, font), added to `d`.
    pub fn fonts(&self, d: &mut EditDoc) -> Vec<(Vec<u8>, Ref)> {
        let mut out = Vec::new();
        for (i, (face, used)) in self.faces.list.iter().zip(&self.used).enumerate() {
            if used.widths.is_empty() {
                continue;
            }
            if let Some(r) = type0(d, face, used) {
                out.push((name(i).into_bytes(), r));
            }
        }
        out
    }
}

/// A fallback face's resource name.
fn name(i: usize) -> String {
    format!("RdrU{i}")
}

/// `TJ` (and `Ts` for raised marks) showing `glyphs` (thousandths of an em) at `size`: each
/// glyph where its shaping put it, though the font advances by its own width.
fn glyph_ops(glyphs: &[Glyph], widths: &BTreeMap<u16, f64>, size: f64) -> String {
    let mut out = String::new();
    let mut arr = String::new();
    let mut hex = false;
    let mut kern = 0.0;
    let flush = |out: &mut String, arr: &mut String| {
        if !arr.is_empty() {
            let _ = write!(out, "[{arr}] TJ ");
            arr.clear();
        }
    };
    for g in glyphs {
        let w = widths.get(&g.gid).copied().unwrap_or(g.adv);
        if g.dy != 0.0 {
            flush(&mut out, &mut arr);
            hex = false;
        }
        kern += g.dx;
        if kern.abs() > 0.005 {
            if hex {
                arr.push('>');
                hex = false;
            }
            let _ = write!(arr, "{:.2}", -kern);
        }
        if !hex {
            arr.push('<');
            hex = true;
        }
        let _ = write!(arr, "{:04X}", g.gid);
        if g.dy != 0.0 {
            arr.push('>');
            hex = false;
            let _ = write!(out, "{:.2} Ts ", g.dy * size / 1000.0);
            flush(&mut out, &mut arr);
            out.push_str("0 Ts ");
        }
        kern = g.adv - g.dx - w;
    }
    if hex {
        arr.push('>');
    }
    if kern.abs() > 0.005 {
        let _ = write!(arr, "{:.2}", -kern);
    }
    flush(&mut out, &mut arr);
    out.truncate(out.trim_end().len());
    out
}

fn stream(d: &mut EditDoc, mut dict: Dict, data: Vec<u8>) -> Ref {
    dict.set("Filter", Obj::name(b"FlateDecode"));
    d.add(Obj::Stream(Box::new(StreamObj { dict, data: Data::Bytes(crate::pdf::write::deflate(&data, 6)) })))
}

/// `face`'s subset of the glyphs `used` as a Type0 font (Identity-H, the subset's glyph ids its
/// CIDs), with its ToUnicode map.
fn type0(d: &mut EditDoc, face: &Face, used: &Used) -> Option<Ref> {
    let font = face.font()?;
    let sub = subsetter::subset(face.bytes(), face.index, &used.remap).ok()?;
    let k = 1000.0 / face.upem;
    let cff = font.table_data(skrifa::Tag::new(b"CFF ")).is_some();
    // Its name, with a subset's tag (six capitals, from the glyphs it has).
    let ps: String = font
        .localized_strings(skrifa::string::StringId::POSTSCRIPT_NAME)
        .english_or_first()
        .map(|s| s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect())
        .filter(|s: &String| !s.is_empty())
        .unwrap_or_else(|| "Fallback".into());
    let mut h = 0xcbf29ce484222325u64;
    for (g, w) in &used.widths {
        h = (h ^ (*g as u64) ^ (w.to_bits() << 16)).wrapping_mul(0x100000001b3);
    }
    let tag: String = (0..6).map(|i| (b'A' + ((h >> (i * 5)) % 26) as u8) as char).collect();
    let base = format!("{tag}+{ps}");
    let file = if cff {
        // The subset's CFF table, as FontFile3 /CIDFontType0C (subsetter makes it CID-keyed).
        let table = table(&sub, b"CFF ")?.to_vec();
        let mut fd = Dict::new();
        fd.set("Subtype", Obj::name(b"CIDFontType0C"));
        stream(d, fd, table)
    } else {
        let mut fd = Dict::new();
        fd.set("Length1", Obj::Int(sub.len() as i64));
        stream(d, fd, sub)
    };
    let m = font.metrics(skrifa::instance::Size::unscaled(), skrifa::instance::LocationRef::default());
    let bbox = m.bounds.map(|b| [b.x_min, b.y_min, b.x_max, b.y_max]).unwrap_or([0.0, m.descent, face.upem as f32, m.ascent]);
    let mut desc = Dict::new();
    desc.set("Type", Obj::name(b"FontDescriptor"));
    desc.set("FontName", Obj::name(base.as_bytes()));
    desc.set("Flags", Obj::Int(4));
    desc.set("FontBBox", Obj::Array(bbox.iter().map(|v| Obj::Int((*v as f64 * k).round() as i64)).collect()));
    desc.set("ItalicAngle", Obj::Int(m.italic_angle.round() as i64));
    desc.set("Ascent", Obj::Int((m.ascent as f64 * k).round() as i64));
    desc.set("Descent", Obj::Int((m.descent as f64 * k).round() as i64));
    desc.set("CapHeight", Obj::Int((m.cap_height.unwrap_or(m.ascent) as f64 * k).round() as i64));
    desc.set("StemV", Obj::Int(80));
    desc.set(if cff { "FontFile3" } else { "FontFile2" }, Obj::Ref(file));
    let desc = d.add(Obj::Dict(desc));
    let mut info = Dict::new();
    info.set("Registry", Obj::Str(b"Adobe".to_vec()));
    info.set("Ordering", Obj::Str(b"Identity".to_vec()));
    info.set("Supplement", Obj::Int(0));
    let mut cid = Dict::new();
    cid.set("Type", Obj::name(b"Font"));
    cid.set("Subtype", Obj::name(if cff { b"CIDFontType0".as_slice() } else { b"CIDFontType2" }));
    cid.set("BaseFont", Obj::name(base.as_bytes()));
    cid.set("CIDSystemInfo", Obj::Dict(info));
    cid.set("FontDescriptor", Obj::Ref(desc));
    if !cff {
        cid.set("CIDToGIDMap", Obj::name(b"Identity"));
    }
    let mut w = Vec::new();
    for (g, width) in &used.widths {
        w.push(Obj::Int(*g as i64));
        w.push(Obj::Array(vec![super::real(*width)]));
    }
    cid.set("W", Obj::Array(w));
    let cid = d.add(Obj::Dict(cid));
    let cmap = to_unicode(&used.text);
    let cmap = stream(d, Dict::new(), cmap.into_bytes());
    let mut t0 = Dict::new();
    t0.set("Type", Obj::name(b"Font"));
    t0.set("Subtype", Obj::name(b"Type0"));
    t0.set("BaseFont", Obj::name(base.as_bytes()));
    t0.set("Encoding", Obj::name(b"Identity-H"));
    t0.set("DescendantFonts", Obj::Array(vec![Obj::Ref(cid)]));
    t0.set("ToUnicode", Obj::Ref(cmap));
    Some(d.add(Obj::Dict(t0)))
}

/// An OpenType font's table `tag`.
fn table<'a>(font: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    let n = u16::from_be_bytes(font.get(4..6)?.try_into().ok()?) as usize;
    (0..n).find_map(|i| {
        let rec = font.get(12 + i * 16..28 + i * 16)?;
        if &rec[..4] != tag {
            return None;
        }
        let at = u32::from_be_bytes(rec[8..12].try_into().ok()?) as usize;
        let len = u32::from_be_bytes(rec[12..16].try_into().ok()?) as usize;
        font.get(at..at.checked_add(len)?)
    })
}

/// A ToUnicode CMap: each glyph's text, as UTF-16.
fn to_unicode(text: &BTreeMap<u16, String>) -> String {
    let mut s = String::from("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");
    let all: Vec<_> = text.iter().collect();
    for chunk in all.chunks(100) {
        let _ = writeln!(s, "{} beginbfchar", chunk.len());
        for (g, t) in chunk {
            let u: String = t.encode_utf16().map(|x| format!("{x:04X}")).collect();
            let _ = writeln!(s, "<{g:04X}> <{u}>");
        }
        s.push_str("endbfchar\n");
    }
    s.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    s
}
