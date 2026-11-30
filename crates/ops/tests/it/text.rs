//! Text edits: what a run's subset lacks, set in another subset of its face the document embeds.

use crate::common::Tmp;
use reader_ops::Bytes;
use reader_ops::edit::{EditDoc, text};
use reader_ops::pdf::{Obj, Source};
use skrifa::raw::TableProvider;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use std::sync::Arc;

const FONT: &[u8] = include_bytes!("../../../../apps/desktop/assets/DancingScript.ttf");

fn pdf(objs: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let x = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f\r\n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut v = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    v.extend_from_slice(data);
    v.extend_from_slice(b"\nendstream");
    v
}

/// A glyph's id and advance (thousandths of an em).
fn glyph(c: char) -> (u32, f64) {
    let f = FontRef::new(FONT).unwrap();
    let g: GlyphId = f.charmap().map(c).unwrap();
    let upem = f.head().unwrap().units_per_em() as f64;
    let adv = f.glyph_metrics(skrifa::instance::Size::unscaled(), skrifa::instance::LocationRef::default()).advance_width(g).unwrap() as f64;
    (g.to_u32(), (adv * 1000.0 / upem).round())
}

/// Two pages: "ab" in subset A of a face (it has only a and b), then a figure whose text is in
/// subset B (a, b and c, c at its default width: not in its widths, as the Arm manual's
/// LiberationSerif sets its digits).
fn doc() -> Vec<u8> {
    let hex = |s: &str| s.chars().map(|c| format!("{:04X}", glyph(c).0)).collect::<String>();
    let cmap = |s: &str| {
        let map: String = s.chars().map(|c| format!("<{:04X}> <{:04X}>\n", glyph(c).0, c as u32)).collect();
        format!("/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /T def 1 begincodespacerange <0000> <FFFF> endcodespacerange {} beginbfchar\n{map}endbfchar endcmap CMapName currentdict /CMap defineresource pop end end", s.chars().count())
    };
    let widths = |s: &str| s.chars().map(|c| format!("{} [{}]", glyph(c).0, glyph(c).1)).collect::<Vec<_>>().join(" ");
    let font = |name: &str, cid: usize, cmap: usize| format!("<< /Type /Font /Subtype /Type0 /BaseFont /{name}+DancingScript /Encoding /Identity-H /DescendantFonts [{cid} 0 R] /ToUnicode {cmap} 0 R >>").into_bytes();
    let cid = |name: &str, dw: f64, fd: usize| format!("<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{name}+DancingScript /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /CIDToGIDMap /Identity /DW {dw} /W [{}] /FontDescriptor {fd} 0 R >>", widths("ab")).into_bytes();
    let fd = |name: &str| format!("<< /Type /FontDescriptor /FontName /{name}+DancingScript /Flags 32 /FontBBox [-200 -300 1200 1000] /ItalicAngle 0 /Ascent 900 /Descent -300 /CapHeight 700 /StemV 80 /FontFile2 16 0 R >>").into_bytes();
    let figure = format!("BT /F2 24 Tf 0 10 Td <{}> Tj ET", hex("cab"));
    pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 9 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 11 0 R /Resources << /XObject << /Fm1 10 0 R >> >> >>".to_vec(),
        font("AAAAAA", 7, 12),
        font("BBBBBB", 8, 13),
        cid("AAAAAA", 1000.0, 14),
        cid("BBBBBB", glyph('c').1, 15),
        stream("", format!("BT /F1 24 Tf 20 100 Td <{}> Tj ET", hex("ab")).as_bytes()),
        stream("/Type /XObject /Subtype /Form /BBox [0 0 200 50] /Resources << /Font << /F2 6 0 R >> >>", figure.as_bytes()),
        stream("", b"q 1 0 0 1 20 100 cm /Fm1 Do Q"),
        stream("", cmap("ab").as_bytes()),
        stream("", cmap("abc").as_bytes()),
        fd("AAAAAA"),
        fd("BBBBBB"),
        stream(&format!("/Length1 {}", FONT.len()), FONT),
    ])
}

#[test]
fn what_a_subset_lacks_is_set_in_a_sibling_subset() {
    let tmp = Tmp::new("text-siblings");
    let cache = tmp.path("fonts");
    text::set_font_cache_dir(Some(cache.clone()));
    let bytes = Arc::new(Bytes::Owned(doc()));
    let line = 20.0 + "abc".chars().map(|c| glyph(c).1).sum::<f64>() * 24.0 / 1000.0;
    let indexed = |d: &EditDoc| text::coverage_for(d, 0, 0, "abc", text::Search::Indexed).unwrap().chars.contains(&'c');
    // The index built ahead, then read from disk, then on disk naming a font that isn't B (as an
    // entry of another file with the same key could), then damaged there.
    for session in 0..4 {
        let entry = || std::fs::read_dir(&cache).unwrap().next().unwrap().unwrap().path();
        if session == 2 {
            let store = reader_core::store::Store::new(&cache, "reader-edit-fonts/2", 20 << 20, None);
            let key = entry().file_stem().unwrap().to_string_lossy().into_owned();
            store.put(&key, &store.get(&key).unwrap().replace("\"num\":6,", "\"num\":9,"));
        }
        if session == 3 {
            std::fs::write(entry(), b"{\"format\":").unwrap();
        }
        let mut d = EditDoc::open(Arc::new(Source::open(bytes.clone(), None, 0).unwrap()));
        // An indexed look reads nothing, from the document or disk: it finds B once the index is
        // built (or read from disk and checked) ahead.
        assert!(!indexed(&d), "session {session}");
        let g = text::fonts_generation(&d);
        text::prepare_fonts(&d, 0);
        assert_ne!(text::fonts_generation(&d), g, "session {session}");
        assert!(indexed(&d), "session {session}");
        if session == 2 {
            // What it named was opened first, and isn't of the face: the entry was built again.
            assert!(!std::fs::read_to_string(entry()).unwrap().contains("\\\"num\\\":9,"), "a wrong entry trusted");
        }
        assert!(text::coverage_for(&d, 0, 0, "abc", text::Search::Full).unwrap().chars.contains(&'c'), "session {session}");
        let s = text::edit(&mut d, 0, 0, "abc").unwrap();
        assert_eq!((s.substitute, s.missing), (None, vec![]), "session {session}");
        let runs = text::runs(&d, 0).unwrap();
        assert_eq!(runs.iter().map(|r| r.text.as_str()).collect::<String>(), "abc", "session {session}");
        // At B's widths: the line ends where the font's own "abc" would.
        let end = runs.iter().map(|r| r.rect[2]).fold(0.0, f64::max);
        assert!((end - line).abs() < 0.5, "session {session}: the line ends at {end}, not {line}");
        // B itself on the page, not a standard font.
        let res = d.inherited(d.page(0).unwrap(), b"Resources").map(|o| d.resolve(&o)).unwrap();
        let fonts = d.dget(res.as_dict().unwrap(), b"Font").unwrap();
        let refs: Vec<u32> = fonts.as_dict().unwrap().iter().filter_map(|(_, v)| v.as_ref().map(|r| r.num)).collect();
        assert!(refs.contains(&6), "session {session}: the page's fonts are {refs:?}");
        assert!(fonts.as_dict().unwrap().iter().all(|(_, v)| !matches!(v, Obj::Dict(_))), "session {session}");
    }
    assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 1);
    text::set_font_cache_dir(None);
}
