//! Text edits: what a run's subset lacks, set in another subset of its face the document embeds.

use crate::common::Tmp;
use reader_ops::Bytes;
use reader_ops::edit::{EditDoc, text};
use reader_ops::pdf::{Obj, Source};
use skrifa::raw::TableProvider;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use std::sync::Arc;

const FONT: &[u8] = include_bytes!("../../../../apps/desktop/assets/DancingScript.ttf");

/// The font index's cache folder is the process's: tests that look for fonts take turns.
static FONTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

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
    doc_named("AAAAAA+")
}

/// [`doc`], subset A's name `{a}DancingScript` (no tag: embedded whole, by its own say).
fn doc_named(a: &str) -> Vec<u8> {
    let hex = |s: &str| s.chars().map(|c| format!("{:04X}", glyph(c).0)).collect::<String>();
    let cmap = |s: &str| {
        let map: String = s.chars().map(|c| format!("<{:04X}> <{:04X}>\n", glyph(c).0, c as u32)).collect();
        format!("/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /T def 1 begincodespacerange <0000> <FFFF> endcodespacerange {} beginbfchar\n{map}endbfchar endcmap CMapName currentdict /CMap defineresource pop end end", s.chars().count())
    };
    let widths = |s: &str| s.chars().map(|c| format!("{} [{}]", glyph(c).0, glyph(c).1)).collect::<Vec<_>>().join(" ");
    let font = |name: &str, cid: usize, cmap: usize| format!("<< /Type /Font /Subtype /Type0 /BaseFont /{name}DancingScript /Encoding /Identity-H /DescendantFonts [{cid} 0 R] /ToUnicode {cmap} 0 R >>").into_bytes();
    let cid = |name: &str, dw: f64, fd: usize| format!("<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{name}DancingScript /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /CIDToGIDMap /Identity /DW {dw} /W [{}] /FontDescriptor {fd} 0 R >>", widths("ab")).into_bytes();
    let fd = |name: &str| format!("<< /Type /FontDescriptor /FontName /{name}DancingScript /Flags 32 /FontBBox [-200 -300 1200 1000] /ItalicAngle 0 /Ascent 900 /Descent -300 /CapHeight 700 /StemV 80 /FontFile2 16 0 R >>").into_bytes();
    let figure = format!("BT /F2 24 Tf 0 10 Td <{}> Tj ET", hex("cab"));
    pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 9 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 11 0 R /Resources << /XObject << /Fm1 10 0 R >> >> >>".to_vec(),
        font(a, 7, 12),
        font("BBBBBB+", 8, 13),
        cid(a, 1000.0, 14),
        cid("BBBBBB+", glyph('c').1, 15),
        stream("", format!("BT /F1 24 Tf 20 100 Td <{}> Tj ET", hex("ab")).as_bytes()),
        stream("/Type /XObject /Subtype /Form /BBox [0 0 200 50] /Resources << /Font << /F2 6 0 R >> >>", figure.as_bytes()),
        stream("", b"q 1 0 0 1 20 100 cm /Fm1 Do Q"),
        stream("", cmap("ab").as_bytes()),
        stream("", cmap("abc").as_bytes()),
        fd(a),
        fd("BBBBBB+"),
        stream(&format!("/Length1 {}", FONT.len()), FONT),
    ])
}

#[test]
fn what_a_subset_lacks_is_set_in_a_sibling_subset() {
    let _turn = FONTS.lock().unwrap_or_else(|e| e.into_inner());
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
        assert!(s.fallbacks.is_empty(), "session {session}: {:?}", s.fallbacks);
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

/// "ab" in a simple TrueType font named ArialMT whose program (DancingScript's, whole) has more
/// glyphs than its widths say: only a and b have widths, so é isn't to be had from it.
fn simple_doc() -> Vec<u8> {
    simple_doc_with("<< /Type /Catalog /Pages 2 0 R >>")
}

/// [`simple_doc`] with `catalog` its catalog.
fn simple_doc_with(catalog: &str) -> Vec<u8> {
    let (a, b) = (glyph('a').1, glyph('b').1);
    pdf(&[
        catalog.as_bytes().to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_vec(),
        stream("", b"BT /F1 24 Tf 20 100 Td (ab) Tj ET"),
        format!("<< /Type /Font /Subtype /TrueType /BaseFont /AAAAAA+ArialMT /Encoding /WinAnsiEncoding /FirstChar 97 /LastChar 98 /Widths [{a} {b}] /FontDescriptor 6 0 R >>").into_bytes(),
        b"<< /Type /FontDescriptor /FontName /AAAAAA+ArialMT /Flags 32 /FontBBox [-200 -300 1200 1000] /ItalicAngle 0 /Ascent 900 /Descent -300 /CapHeight 700 /StemV 80 /FontFile2 7 0 R >>".to_vec(),
        stream(&format!("/Length1 {}", FONT.len()), FONT),
    ])
}

/// The page's fonts' dictionaries.
fn page_fonts(d: &EditDoc) -> Vec<reader_ops::pdf::Dict> {
    let res = d.inherited(d.page(0).unwrap(), b"Resources").map(|o| d.resolve(&o)).unwrap();
    let fonts = d.dget(res.as_dict().unwrap(), b"Font").unwrap();
    fonts.as_dict().unwrap().iter().filter_map(|(_, v)| d.resolve(v).as_dict().cloned()).collect()
}

#[test]
fn what_a_face_lacks_is_set_in_a_font_drawn_to_its_widths_and_edits_again_unsaved() {
    let _turn = FONTS.lock().unwrap_or_else(|e| e.into_inner());
    let mut d = EditDoc::open(Arc::new(Source::open(Arc::new(Bytes::Owned(simple_doc())), None, 0).unwrap()));
    let s = text::edit(&mut d, 0, 0, "abé").unwrap();
    assert_eq!(s.fallbacks, vec![text::Fallback { font: "Liberation Sans".into(), kind: text::FallbackKind::LookAlike, chars: vec!['é'] }]);
    let runs = text::runs(&d, 0).unwrap();
    assert_eq!(runs.iter().map(|r| r.text.as_str()).collect::<String>(), "abé");
    // Embedded: a Type0 subset with its program.
    let embedded = page_fonts(&d).iter().any(|f| {
        let df = d.dget(f, b"DescendantFonts").and_then(|a| a.as_array().and_then(|a| a.first().cloned())).map(|x| d.resolve(&x));
        df.and_then(|x| x.as_dict().cloned()).and_then(|x| d.dget(&x, b"FontDescriptor")).and_then(|x| x.as_dict().cloned()).is_some_and(|fd| fd.has(b"FontFile2"))
    });
    assert!(embedded, "no embedded font for é");
    // The font the edit wrote reads back before the file is saved: its line edits again, in it.
    let e = runs.iter().find(|r| r.text == "é").expect("é's run");
    assert_eq!(e.blocked, None);
    let s = text::edit(&mut d, 0, e.index, "éé").unwrap();
    assert!(s.fallbacks.is_empty(), "{:?}", s.fallbacks);
    assert_eq!(text::runs(&d, 0).unwrap().iter().map(|r| r.text.as_str()).collect::<String>(), "abéé");
}

#[test]
fn glyphs_a_whole_embedded_program_has_are_set_in_it() {
    let _turn = FONTS.lock().unwrap_or_else(|e| e.into_inner());
    let mut d = EditDoc::open(Arc::new(Source::open(Arc::new(Bytes::Owned(doc_named(""))), None, 0).unwrap()));
    // d is in neither font's widths, but A is embedded whole (its name has no subset's tag).
    let s = text::edit(&mut d, 0, 0, "abd").unwrap();
    assert!(s.fallbacks.is_empty(), "{:?}", s.fallbacks);
    let runs = text::runs(&d, 0).unwrap();
    assert_eq!(runs.iter().map(|r| r.text.as_str()).collect::<String>(), "abd");
    let line = 20.0 + "abd".chars().map(|c| glyph(c).1).sum::<f64>() * 24.0 / 1000.0;
    let end = runs.iter().map(|r| r.rect[2]).fold(0.0, f64::max);
    assert!((end - line).abs() < 0.5, "the line ends at {end}, not {line}");
    // The program shared, not copied: every font on the page uses object 16.
    for f in page_fonts(&d) {
        let df = d.dget(&f, b"DescendantFonts").and_then(|a| a.as_array().and_then(|a| a.first().cloned())).map(|x| d.resolve(&x)).and_then(|x| x.as_dict().cloned()).unwrap();
        let fd = d.dget(&df, b"FontDescriptor").and_then(|x| x.as_dict().cloned()).unwrap();
        assert_eq!(fd.get(b"FontFile2").and_then(|o| o.as_ref()).map(|r| r.num), Some(16));
    }
}

#[test]
fn spaces_between_words_another_font_sets_read_back_as_spaces() {
    let _turn = FONTS.lock().unwrap_or_else(|e| e.into_inner());
    // ArialMT here has no space glyph (no width for code 32): spaces are word gaps. Before, a gap
    // ahead of a word in the run's own font, after one the chain set, read as nothing.
    let mut d = EditDoc::open(Arc::new(Source::open(Arc::new(Bytes::Owned(simple_doc())), None, 0).unwrap()));
    text::edit(&mut d, 0, 0, "ab é ab é").unwrap();
    assert_eq!(text::runs(&d, 0).unwrap().iter().map(|r| r.text.as_str()).collect::<String>(), "ab é ab é");
}

#[test]
fn a_page_whose_content_breaks_off_is_not_edited() {
    // What follows the damage would be lost if the parsed part were written back.
    let (a, b) = (glyph('a').1, glyph('b').1);
    let bytes = pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_vec(),
        stream("", b"BT /F1 24 Tf 20 100 Td (ab) Tj ET (never closed BT /F1 24 Tf 20 50 Td (ba) Tj ET"),
        format!("<< /Type /Font /Subtype /TrueType /BaseFont /ArialMT /Encoding /WinAnsiEncoding /FirstChar 97 /LastChar 98 /Widths [{a} {b}] /FontDescriptor 6 0 R >>").into_bytes(),
        b"<< /Type /FontDescriptor /FontName /ArialMT /Flags 32 /FontBBox [-200 -300 1200 1000] /ItalicAngle 0 /Ascent 900 /Descent -300 /CapHeight 700 /StemV 80 /FontFile2 7 0 R >>".to_vec(),
        stream(&format!("/Length1 {}", FONT.len()), FONT),
    ]);
    let mut d = EditDoc::open(Arc::new(Source::open(Arc::new(Bytes::Owned(bytes)), None, 0).unwrap()));
    assert!(text::edit(&mut d, 0, 0, "ba").is_err());
    assert!(d.history().is_empty());
}

/// A paragraph in a simple TrueType font (DancingScript's a, b and space), set ragged at 12 pt in
/// a measure of 110 pt, each line breaking where the next word wouldn't fit: its words, and the
/// boxes of its lines (page space from the top).
fn paragraph_doc(words: &[&str]) -> (Vec<u8>, Vec<[f64; 4]>) {
    paragraph_doc_with(words, None)
}

/// [`paragraph_doc`], and `next` as a line of its own a line and a third below it: a link and
/// a highlight on it (objects 8 and 9), and a link far from both (10).
fn paragraph_doc_with(words: &[&str], next: Option<&str>) -> (Vec<u8>, Vec<[f64; 4]>) {
    let w = |s: &str| s.chars().map(|c| glyph(c).1).sum::<f64>() * 12.0 / 1000.0;
    let (space, measure) = (w(" "), 110.0);
    let mut lines: Vec<Vec<&str>> = vec![Vec::new()];
    for word in words {
        let line = lines.last_mut().unwrap();
        let with = line.iter().map(|x| w(x)).sum::<f64>() + line.len() as f64 * space + w(word);
        if !line.is_empty() && with > measure {
            lines.push(vec![word]);
        } else {
            line.push(word);
        }
    }
    let mut content = String::from("BT /F1 12 Tf 20 150 Td");
    let mut rects = Vec::new();
    for (k, l) in lines.iter().enumerate() {
        let text = l.join(" ");
        if k > 0 {
            content.push_str(" 0 -14 Td");
        }
        content.push_str(&format!(" ({text}) Tj"));
        let base = 200.0 - (150.0 - 14.0 * k as f64);
        rects.push([20.0, base - 10.8, 20.0 + w(&text), base + 3.6]);
    }
    if let Some(t) = next {
        content.push_str(&format!(" 0 -18.7 Td ({t}) Tj"));
    }
    content.push_str(" ET");
    let widths: Vec<String> = (32..=98).map(|c| match c as u8 as char { ' ' | 'a' | 'b' => glyph(c as u8 as char).1.to_string(), _ => "0".into() }).collect();
    let mut objs = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >>{} >>", if next.is_some() { " /Annots [8 0 R 9 0 R 10 0 R]" } else { "" }).into_bytes(),
        stream("", content.as_bytes()),
        format!("<< /Type /Font /Subtype /TrueType /BaseFont /DancingScript /Encoding /WinAnsiEncoding /FirstChar 32 /LastChar 98 /Widths [{}] /FontDescriptor 6 0 R >>", widths.join(" ")).into_bytes(),
        b"<< /Type /FontDescriptor /FontName /DancingScript /Flags 32 /FontBBox [-200 -300 1200 1000] /ItalicAngle 0 /Ascent 900 /Descent -300 /CapHeight 700 /StemV 80 /FontFile2 7 0 R >>".to_vec(),
        stream(&format!("/Length1 {}", FONT.len()), FONT),
    ];
    if let Some(t) = next {
        let (y, x1) = (150.0 - 14.0 * (lines.len() - 1) as f64 - 18.7, 20.0 + w(t));
        objs.push(format!("<< /Type /Annot /Subtype /Link /Rect [20 {} {x1} {}] /Border [0 0 0] /A << /S /URI /URI (https://example.org) >> >>", y - 3.0, y + 10.0).into_bytes());
        objs.push(format!("<< /Type /Annot /Subtype /Highlight /Rect [20 {} {x1} {}] /QuadPoints [20 {} {x1} {} 20 {} {x1} {}] /C [1 1 0] >>", y - 3.0, y + 10.0, y + 10.0, y + 10.0, y - 3.0, y - 3.0).into_bytes());
        objs.push(b"<< /Type /Annot /Subtype /Link /Rect [250 180 290 195] /Border [0 0 0] /A << /S /URI /URI (https://example.org) >> >>".to_vec());
    }
    (pdf(&objs), rects)
}

#[test]
fn a_paragraph_is_set_anew_a_line_at_a_time_and_unchanged_text_writes_nothing() {
    let _turn = FONTS.lock().unwrap_or_else(|e| e.into_inner());
    let words = ["ab", "ba", "aab", "abb", "bab", "aba", "ab", "bba", "aab", "ba", "abab", "ab", "bab", "ba", "aab", "abba", "ab"];
    let (bytes, lines) = paragraph_doc(&words);
    assert!(lines.len() >= 3, "{} lines", lines.len());
    let mut d = EditDoc::open(Arc::new(Source::open(Arc::new(Bytes::Owned(bytes)), None, 0).unwrap()));
    let was = words.join(" ");
    assert_eq!(text::block_text(&d, 0, &lines).unwrap(), was);
    text::edit_block(&mut d, 0, &lines, &was).unwrap();
    assert!(d.history().is_empty(), "the text as it was wrote something");
    // A longer word early: the lines after it break anew, all within the measure, and read back;
    // drawn while typed where the edit draws it (each line starts at its first caret, the last
    // ends at the last).
    let now = was.replacen("ba", "bababab", 1);
    let mut editing = text::Editing::block(&d, 0, &lines, 2.0).unwrap();
    assert_eq!(editing.text(), was);
    let preview = editing.preview(&now, text::Search::Full).unwrap();
    assert_eq!(preview.carets.len(), now.chars().count() + 1);
    text::edit_block(&mut d, 0, &lines, &now).unwrap();
    for r in text::runs(&d, 0).unwrap().iter().filter(|r| !r.text.trim().is_empty()) {
        let on: Vec<f64> = preview.carets.iter().zip(&preview.baselines).filter(|(_, y)| **y > r.rect[1] && **y < r.rect[3]).map(|(x, _)| *x).collect();
        let (lo, hi) = on.iter().fold((f64::MAX, f64::MIN), |(a, b), &x| (a.min(x), b.max(x)));
        assert!((lo - r.rect[0]).abs() < 0.01 && hi <= r.rect[2] + 0.01, "line “{}” at {:?}, its carets {lo}..{hi}", r.text, r.rect);
    }
    let last = text::runs(&d, 0).unwrap().iter().filter(|r| !r.text.trim().is_empty()).map(|r| r.rect[2]).next_back().unwrap();
    assert!((preview.carets.last().unwrap() - last).abs() < 0.01, "the paragraph ends at {last}, its last caret at {:?}", preview.carets.last());
    let runs = text::runs(&d, 0).unwrap();
    let read: Vec<String> = runs.iter().map(|r| r.text.trim().to_string()).filter(|t| !t.is_empty()).collect();
    assert_eq!(read.join(" "), now);
    let widest = lines.iter().map(|r| r[2]).fold(0.0, f64::max);
    for r in &runs {
        assert!(r.rect[2] <= widest + 1.5, "a line ends at {} past the measure's {widest}", r.rect[2]);
    }
}


#[test]
fn a_growing_paragraph_pushes_the_text_below_it_down() {
    let _turn = FONTS.lock().unwrap_or_else(|e| e.into_inner());
    let words = ["ab", "ba", "aab", "abb", "bab", "aba", "ab", "bba", "aab", "ba", "abab", "ab", "bab", "ba", "aab", "abba", "ab"];
    let (bytes, lines) = paragraph_doc_with(&words, Some("ab ba"));
    let mut d = EditDoc::open(Arc::new(Source::open(Arc::new(Bytes::Owned(bytes)), None, 0).unwrap()));
    let below = |d: &EditDoc| text::runs(d, 0).unwrap().into_iter().find(|r| r.text == "ab ba").unwrap().rect;
    let marks = |d: &EditDoc| reader_ops::edit::annots::list(d, 0).unwrap().into_iter().map(|a| a.rect).collect::<Vec<_>>();
    let was = below(&d);
    let marked = marks(&d);
    // Three lines' more words: the line below moves down as far as the paragraph grows.
    let grown = format!("{} abab abab abab abab abab abab abab abab abab abab abab abab", words.join(" "));
    text::edit_block(&mut d, 0, &lines, &grown).unwrap();
    let now = below(&d);
    let grew = text::runs(&d, 0).unwrap().iter().filter(|r| r.text != "ab ba" && !r.text.trim().is_empty()).count() - lines.len();
    assert!(grew > 0, "the paragraph didn't grow");
    assert!((now[1] - was[1] - 14.0 * grew as f64).abs() < 0.01 && (now[0] - was[0]).abs() < 0.01, "the line below went from {was:?} to {now:?}, the paragraph {grew} lines longer");
    // Its link and highlight with it; the link far from it where it was.
    let marked_now = marks(&d);
    for k in 0..2 {
        assert!((marked_now[k][1] - marked[k][1] - 14.0 * grew as f64).abs() < 0.01 && (marked_now[k][0] - marked[k][0]).abs() < 0.01, "annotation {k} went from {:?} to {:?}", marked[k], marked_now[k]);
    }
    assert_eq!(marked_now[2], marked[2], "the link far from it moved");
}


#[test]
fn saving_after_page_text_edits_rewrites_the_file_so_the_old_text_is_gone() {
    let _turn = FONTS.lock().unwrap_or_else(|e| e.into_inner());
    let mut d = EditDoc::open(Arc::new(Source::open(Arc::new(Bytes::Owned(simple_doc())), None, 0).unwrap()));
    d.apply(reader_ops::edit::Op::EditText { page: 0, index: 0, text: "ba".into() }).unwrap();
    let mut out = Vec::new();
    let report = d.save_to(&mut out, &reader_ops::pdf::SaveOptions::default()).unwrap();
    assert_eq!(report.mode, "rewrite", "{}", report.reason);
    assert!(!out.windows(7).any(|w| w == b"(ab) Tj"), "the old text is still in the file");
    // Signed, it's appended to (the signatures kept) and the report says the old text stays.
    let signed = simple_doc_with("<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [<< /FT /Sig /T (s) /V << /Type /Sig >> >>] >> >>");
    let mut d = EditDoc::open(Arc::new(Source::open(Arc::new(Bytes::Owned(signed)), None, 0).unwrap()));
    d.apply(reader_ops::edit::Op::EditText { page: 0, index: 0, text: "ba".into() }).unwrap();
    let report = d.save_to(&mut Vec::new(), &reader_ops::pdf::SaveOptions::default()).unwrap();
    assert_eq!(report.mode, "incremental", "{}", report.reason);
    assert!(report.warnings.iter().any(|w| w.contains("still in the file")), "{:?}", report.warnings);
}

