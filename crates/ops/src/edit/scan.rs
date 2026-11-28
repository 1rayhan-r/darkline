//! Scanned pages into a document, and the invisible text layer that makes them searchable.
//!
//! A scanned page is one image, already encoded by the scan pipeline as a PDF holds it (JPEG,
//! lossless JBIG2 or CCITT G4), on a page its size at its resolution, turned upright by the page's
//! `/Rotate` ([`Op::InsertScans`](super::Op::InsertScans)). Its recognised words go over it as
//! invisible text ([`Op::AddTextLayer`](super::Op::AddTextLayer)), so text, selection and search
//! find them in any reader, as OCR software has done since Acrobat Capture.

use crate::pdf::{Data, Dict, EditDoc, Obj, Ref, StreamObj};
use crate::util::invalid;
use reader_core::Result;
use std::collections::BTreeMap;
use std::fmt::Write;

/// How a scanned page's image is encoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ScanEncoding {
    /// `DCTDecode`.
    Jpeg,
    /// `JBIG2Decode`: one page's generic region, no globals.
    Jbig2,
    /// `CCITTFaxDecode`, Group 4 (`K -1`), 0 black.
    G4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ScanColour {
    Grey,
    Rgb,
    /// One bit a pixel (JBIG2 and G4).
    Bilevel,
}

/// A scanned page.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ScanPage {
    pub encoding: ScanEncoding,
    pub colour: ScanColour,
    pub width: u32,
    pub height: u32,
    /// Its resolution, dots per inch: the page is the image's size at it.
    pub dpi: f32,
    /// The page's `/Rotate` (0, 90, 180, 270), to show it upright.
    pub rotate: u16,
    /// The encoded image (in memory, or a slice of a file kept on disk).
    pub data: Data,
}

/// A recognised word for a text layer, in page space (points from the displayed top-left): its
/// box's corners from the top-left of its first letter, clockwise.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LayerWord {
    pub text: String,
    pub quad: [[f64; 2]; 4],
}

/// A new document of scanned pages.
pub fn scans_to_pdf(pages: &[ScanPage]) -> Result<EditDoc> {
    if pages.is_empty() {
        return Err(invalid("no scanned pages"));
    }
    super::images::new_document(pages.len(), |d, i, parent| page(d, &pages[i], parent))
}

pub(crate) fn insert(d: &mut EditDoc, at: usize, pages: &[ScanPage]) -> Result<()> {
    if pages.is_empty() {
        return Err(invalid("no scanned pages"));
    }
    super::images::insert_pages(d, at, pages.len(), |d, i, parent| page(d, &pages[i], parent))
}

fn page(d: &mut EditDoc, p: &ScanPage, parent: Ref) -> Result<Ref> {
    if p.width == 0 || p.height == 0 || p.dpi.is_nan() || p.dpi < 1.0 || !p.rotate.is_multiple_of(90) {
        return Err(invalid("a scanned page needs a size, a resolution and a quarter turn"));
    }
    let mut im = Dict::new();
    im.set("Type", Obj::name(b"XObject"));
    im.set("Subtype", Obj::name(b"Image"));
    im.set("Width", Obj::Int(p.width as i64));
    im.set("Height", Obj::Int(p.height as i64));
    im.set("ColorSpace", Obj::name(if p.colour == ScanColour::Rgb { b"DeviceRGB" } else { b"DeviceGray" }));
    im.set("BitsPerComponent", Obj::Int(if p.colour == ScanColour::Bilevel { 1 } else { 8 }));
    match p.encoding {
        ScanEncoding::Jpeg => im.set("Filter", Obj::name(b"DCTDecode")),
        ScanEncoding::Jbig2 => im.set("Filter", Obj::name(b"JBIG2Decode")),
        ScanEncoding::G4 => {
            im.set("Filter", Obj::name(b"CCITTFaxDecode"));
            let mut parms = Dict::new();
            parms.set("K", Obj::Int(-1));
            parms.set("Columns", Obj::Int(p.width as i64));
            parms.set("Rows", Obj::Int(p.height as i64));
            im.set("DecodeParms", Obj::Dict(parms));
        }
    }
    let image = d.add(Obj::Stream(Box::new(StreamObj { dict: im, data: p.data.clone() })));
    let (w, h) = (p.width as f64 * 72.0 / p.dpi as f64, p.height as f64 * 72.0 / p.dpi as f64);
    let fmt = super::images::fmt;
    let contents = super::stamp::new_stream(d, format!("q {} 0 0 {} 0 0 cm /Im0 Do Q\n", fmt(w), fmt(h)).as_bytes());
    let mut xo = Dict::new();
    xo.set("Im0", image);
    let mut res = Dict::new();
    res.set("XObject", Obj::Dict(xo));
    let mut page = Dict::new();
    page.set("Type", Obj::name(b"Page"));
    page.set("Parent", parent);
    let media = super::rect_obj([0.0, 0.0, w, h]);
    page.set("MediaBox", media.clone());
    page.set("CropBox", media);
    page.set("Rotate", Obj::Int(p.rotate as i64 % 360));
    page.set("Resources", Obj::Dict(res));
    page.set("Contents", contents);
    Ok(d.add(Obj::Dict(page)))
}

/// Glyphs advance half an em; each word is stretched (`Tz`) to its box.
const ADVANCE: f64 = 500.0;

/// Add `words` to page `page` (0-based) as invisible text (render mode 3) in fonts whose glyphs
/// draw nothing (Type 3, each up to 255 characters, mapped to Unicode by a ToUnicode CMap), each
/// word on its box: the baseline a fifth of the way up, the size its height, stretched to its
/// width. Text extraction, selection and search then find the words where the scan shows them.
pub(crate) fn add_text_layer(d: &mut EditDoc, page: usize, words: &[LayerWord]) -> Result<()> {
    let words: Vec<&LayerWord> = words.iter().filter(|w| !w.text.trim().is_empty()).collect();
    if words.is_empty() {
        return Ok(());
    }
    let id = d.page(page)?;
    let g = super::PageGeom::of(d, id);
    let inv = g.to_page().inverse();
    // Codes: each font holds 255 characters.
    let mut codes: BTreeMap<char, (usize, u8)> = BTreeMap::new();
    let mut fonts: Vec<Vec<char>> = Vec::new();
    for w in &words {
        for c in w.text.chars() {
            if let std::collections::btree_map::Entry::Vacant(e) = codes.entry(c) {
                if fonts.last().is_none_or(|f| f.len() == 255) {
                    fonts.push(Vec::new());
                }
                let f = fonts.len() - 1;
                fonts[f].push(c);
                e.insert((f, fonts[f].len() as u8));
            }
        }
    }
    let mut pd = d.get_dict(id).ok_or_else(|| invalid("page object missing"))?;
    let glyph = super::stamp::new_stream(d, b"500 0 d0\n");
    let mut names = Vec::new();
    for chars in &fonts {
        let font = glyphless_font(d, chars, glyph);
        names.push(super::stamp::add_resource(d, id, &mut pd, b"Font", "RdrOcr", font));
    }
    let mut s = String::from("BT 3 Tr\n");
    for w in words {
        let p = w.quad.map(|[x, y]| inv * kurbo::Point::new(x, y));
        // Along the bottom edge (bottom-left to bottom-right), and up to the top.
        let (bl, br, tl) = (p[3], p[2], p[0]);
        let (along, up) = (br - bl, tl - bl);
        let (width, height) = (along.hypot(), up.hypot());
        if !(width > 0.01 && height > 0.01) {
            continue;
        }
        let n = w.text.chars().count() as f64;
        let tz = 100.0 * width / (n * ADVANCE / 1000.0 * height);
        let (cos, sin) = (along.x / width, along.y / width);
        let origin = bl + up * 0.2;
        let _ = writeln!(s, "{} {} {} {} {} {} Tm {} Tz", r(cos), r(sin), r(-sin), r(cos), r(origin.x), r(origin.y), r(tz));
        // One run a font (a word whose letters span fonts switches between them).
        let mut run: Option<(usize, String)> = None;
        for c in w.text.chars() {
            let (f, code) = codes[&c];
            match &mut run {
                Some((rf, hex)) if *rf == f => {
                    let _ = write!(hex, "{code:02X}");
                }
                _ => {
                    if let Some((rf, hex)) = run.take() {
                        let _ = writeln!(s, "/{} {} Tf <{hex}> Tj", names[rf], r(height));
                    }
                    run = Some((f, format!("{code:02X}")));
                }
            }
        }
        if let Some((rf, hex)) = run {
            let _ = writeln!(s, "/{} {} Tf <{hex}> Tj", names[rf], r(height));
        }
    }
    s.push_str("ET\n");
    super::stamp::add_content(d, &mut pd, s.as_bytes(), false);
    d.set(id, Obj::Dict(pd));
    Ok(())
}

fn r(v: f64) -> String {
    super::images::fmt(v)
}

/// A Type 3 font of `chars` (codes 1 to 255 in order), every glyph `glyph` (it draws nothing),
/// with their Unicode in a ToUnicode CMap.
fn glyphless_font(d: &mut EditDoc, chars: &[char], glyph: Ref) -> Ref {
    let mut procs = Dict::new();
    procs.set("g", glyph);
    let mut diffs = vec![Obj::Int(1)];
    diffs.extend(chars.iter().map(|_| Obj::name(b"g")));
    let mut enc = Dict::new();
    enc.set("Type", Obj::name(b"Encoding"));
    enc.set("Differences", Obj::Array(diffs));
    let mut cmap = String::from("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n");
    for (block, cs) in chars.chunks(100).enumerate() {
        let _ = writeln!(cmap, "{} beginbfchar", cs.len());
        for (i, c) in cs.iter().enumerate() {
            let mut units = [0u16; 2];
            let hex: String = c.encode_utf16(&mut units).iter().map(|u| format!("{u:04X}")).collect();
            let _ = writeln!(cmap, "<{:02X}> <{hex}>", block * 100 + i + 1);
        }
        cmap.push_str("endbfchar\n");
    }
    cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    let to_unicode = super::stamp::new_stream(d, cmap.as_bytes());
    let mut f = Dict::new();
    f.set("Type", Obj::name(b"Font"));
    f.set("Subtype", Obj::name(b"Type3"));
    f.set("FontBBox", super::rect_obj([0.0, -200.0, ADVANCE, 800.0]));
    f.set("FontMatrix", Obj::Array([0.001, 0.0, 0.0, 0.001, 0.0, 0.0].map(Obj::Real).to_vec()));
    f.set("CharProcs", Obj::Dict(procs));
    f.set("Encoding", Obj::Dict(enc));
    f.set("FirstChar", Obj::Int(1));
    f.set("LastChar", Obj::Int(chars.len() as i64));
    f.set("Widths", Obj::Array(chars.iter().map(|_| Obj::Int(ADVANCE as i64)).collect()));
    f.set("Resources", Obj::Dict(Dict::new()));
    f.set("ToUnicode", to_unicode);
    d.add(Obj::Dict(f))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::Op;

    /// A PDF of `n` empty pages under a node under the root (two levels, as most writers make).
    fn nested(n: usize) -> Vec<u8> {
        let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + i)).collect();
        let mut objs = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            format!("<< /Type /Pages /Kids [3 0 R] /Count {n} >>"),
            format!("<< /Type /Pages /Parent 2 0 R /Kids [{}] /Count {n} >>", kids.join(" ")),
        ];
        objs.extend((0..n).map(|_| "<< /Type /Page /Parent 3 0 R /MediaBox [0 0 612 792] >>".to_string()));
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut at = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            at.push(out.len());
            out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
        for a in at {
            out.extend(format!("{a:010} 00000 n \n").bytes());
        }
        out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).bytes());
        out
    }

    /// A page tree of two levels (its pages under a node under the root): every insert counts in
    /// every node up to the root, so the next page goes in place too and undo replays cleanly.
    #[test]
    fn scans_go_into_a_nested_page_tree_one_after_another() {
        let mut d = crate::edit::open(std::sync::Arc::new(crate::Bytes::Owned(nested(3))), None, None).unwrap();
        let sp = ScanPage { encoding: ScanEncoding::Jpeg, colour: ScanColour::Grey, width: 10, height: 10, dpi: 72.0, rotate: 0, data: Data::Bytes(vec![0xFF, 0xD8, 0xFF, 0xD9]) };
        for at in [1, 2, 5] {
            assert!(d.can_insert_pages_in_place(), "before the page at {at}");
            d.apply(Op::InsertScans { at, pages: vec![sp.clone()] }).unwrap();
        }
        assert_eq!(d.page_count(), 6);
        assert!(d.page_tree_sound());
        d.undo_many(3).unwrap();
        for _ in 0..3 {
            d.redo().unwrap();
        }
        assert_eq!(d.page_count(), 6, "replayed in place");
    }
}
