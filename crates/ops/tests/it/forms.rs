//! Form filling: every field kind written, read back by the editor and by the inspector the CLI's
//! `forms` uses, saved as an incremental update, undone; appearances generated and drawn.

use reader_core::{CancelToken, Document, RenderRequest};
use reader_ops::Bytes;
use reader_ops::edit::annots::{Markup, Shape};
use reader_ops::edit::forms::{self, Value};
use reader_ops::edit::{self, EditDoc, Op, SaveOptions};
use reader_ops::inspect::Inspector;
use std::sync::Arc;

/// One 300 x 400 page with a text field, a multi-line one, a check box (with its own appearances),
/// a radio group of two (without any), a combo box and a list box.
fn doc() -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R 6 0 R 7 0 R 8 0 R 11 0 R 12 0 R] /DA (/Helv 0 Tf 0 g) /DR << /Font << /Helv 13 0 R >> >> >> >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 300 400] >>",
        "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Annots [5 0 R 6 0 R 7 0 R 9 0 R 10 0 R 11 0 R 12 0 R] >>",
        "<< /Length 0 >>\nstream\n\nendstream",
        "<< /FT /Tx /T (name) /TU (Your name) /Type /Annot /Subtype /Widget /Rect [20 350 200 370] /P 3 0 R >>",
        "<< /FT /Tx /T (notes) /Ff 4096 /Type /Annot /Subtype /Widget /Rect [20 250 200 340] /P 3 0 R /DA (/Helv 10 Tf 0 0 1 rg) >>",
        "<< /FT /Btn /T (agree) /V /Off /Type /Annot /Subtype /Widget /Rect [20 220 34 234] /P 3 0 R /AS /Off /AP << /N << /Yes 14 0 R /Off 15 0 R >> >> >>",
        "<< /FT /Btn /T (size) /Ff 49152 /Kids [9 0 R 10 0 R] >>",
        "<< /Parent 8 0 R /Type /Annot /Subtype /Widget /Rect [20 190 34 204] /P 3 0 R /MK << >> /AP << /N << /S 14 0 R /Off 15 0 R >> >> /AS /Off >>",
        "<< /Parent 8 0 R /Type /Annot /Subtype /Widget /Rect [60 190 74 204] /P 3 0 R >>",
        "<< /FT /Ch /T (colour) /Ff 131072 /Opt [[(r) (Red)] [(g) (Green)]] /Type /Annot /Subtype /Widget /Rect [20 150 200 170] /P 3 0 R >>",
        "<< /FT /Ch /T (days) /Ff 2097152 /Opt [(Mon) (Tue) (Wed)] /Type /Annot /Subtype /Widget /Rect [20 60 200 140] /P 3 0 R /Q 1 >>",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        "<< /Type /XObject /Subtype /Form /BBox [0 0 14 14] /Length 13 >>\nstream\n0 g 2 2 10 10 re f\nendstream",
        "<< /Type /XObject /Subtype /Form /BBox [0 0 14 14] /Length 0 >>\nstream\n\nendstream",
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let x = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f\r\n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

/// The form of `doc` in a certified document: /Perms /DocMDP points at the certification's signature
/// (filling allowed, P 2), and a usage-rights signature (/UR3), which filling does break.
fn certified() -> Vec<u8> {
    let plain = String::from_utf8(doc()).unwrap();
    let cat = "<< /Type /Catalog /Pages 2 0 R /AcroForm";
    let at = plain.find(cat).unwrap();
    let certified = plain.replacen(cat, "<< /Type /Catalog /Pages 2 0 R /Perms << /DocMDP << /Type /Sig /Filter /Adobe.PPKLite /Contents <00> /Reference [<< /TransformMethod /DocMDP /TransformParams << /P 2 /V /1.2 >> >>] >> /UR3 << /Type /Sig /Contents <00> >> >> /AcroForm", 1);
    let _ = at;
    // The xref offsets are off by the insertion: rebuilt as the engine reads it (repaired).
    certified.into_bytes()
}

fn open(b: &[u8]) -> EditDoc {
    edit::open(Arc::new(Bytes::Owned(b.to_vec())), None, None).unwrap()
}

fn values(d: &EditDoc) -> Vec<(String, Value)> {
    forms::fields(d).into_iter().map(|f| (f.name, f.value)).collect()
}

fn filled() -> Vec<(&'static str, Value)> {
    vec![
        ("name", Value::Text("Ada Lövelace".into())),
        ("notes", Value::Text("A first line that is long enough to wrap in the box.\nAnd a second.".into())),
        ("agree", Value::On(Some("Yes".into()))),
        ("size", Value::On(Some("Yes".into()))),
        ("colour", Value::Choice(vec!["g".into()])),
        ("days", Value::Choice(vec!["Mon".into(), "Wed".into()])),
    ]
}

fn fill(d: &mut EditDoc) {
    let fs = forms::fields(d);
    let values = filled().into_iter().map(|(n, v)| (fs.iter().find(|f| f.name == n).unwrap().field, v)).collect();
    d.apply(Op::SetFields { values }).unwrap();
}

/// Filling a certified document's form keeps its certification (/Perms /DocMDP, the security
/// review's M-5); only the usage-rights signature, which filling breaks, goes.
fn filling_keeps_the_certification() {
    let mut d = open(&certified());
    assert_eq!(forms::certification(&d), Some(2), "certified, filling allowed");
    assert_eq!(forms::certification(&open(&doc())), None);
    fill(&mut d);
    let out = d.to_bytes(&SaveOptions::default()).unwrap();
    let src = reader_ops::pdf::Source::open(Arc::new(Bytes::Owned(out)), None, 0).unwrap();
    let r = src.root();
    let cat = src.get_dict(r.num, r.gn).unwrap();
    let perms = cat.get(b"Perms").and_then(|p| match p {
        reader_ops::pdf::Obj::Dict(d) => Some(d.clone()),
        reader_ops::pdf::Obj::Ref(r) => src.get_dict(r.num, r.gn),
        _ => None,
    });
    let perms = perms.expect("/Perms is gone: the certification with it");
    assert!(perms.has(b"DocMDP") && !perms.has(b"UR3"), "{perms:?}");
}

/// A signed field whose type it inherits from its parent, and a certification alone, count as
/// signatures (the save policy keeps them valid by appending).
fn signatures_inherit_their_type_and_count_certifications() {
    let plain = String::from_utf8(doc()).unwrap();
    // The radio group's parent becomes a signature field: its kid (with a value) inherits /FT.
    let inherited = plain.replacen("<< /FT /Btn /T (size) /Ff 49152 /Kids [9 0 R 10 0 R] >>", "<< /FT /Sig /T (size) /Kids [9 0 R 10 0 R] >>", 1).replacen("<< /Parent 8 0 R /Type /Annot /Subtype /Widget /Rect [20 190 34 204]", "<< /Parent 8 0 R /T (a) /V << /Type /Sig /Contents <00> >> /Type /Annot /Subtype /Widget /Rect [20 190 34 204]", 1);
    assert_eq!(open(inherited.as_bytes()).signatures(), 1, "a signature field typed by its parent");
    assert!(open(&certified()).signatures() >= 1, "a certified document");
}

fn filled_values_save_incrementally_and_read_back() {
    let base = doc();
    let mut d = open(&base);
    // The radio group's second button has no on-state of its own (it gets "Yes"); choose the first.
    let mut want = filled();
    want[3].1 = Value::On(Some("S".into()));
    let fs = forms::fields(&d);
    let ids: Vec<_> = want.iter().map(|(n, v)| (fs.iter().find(|f| f.name == *n).unwrap().field, v.clone())).collect();
    d.apply(Op::SetFields { values: ids }).unwrap();
    let saved = d.to_bytes(&SaveOptions::default()).unwrap();
    assert!(saved.starts_with(&base), "not an incremental update");
    let want: Vec<(String, Value)> = want.into_iter().map(|(n, v)| (n.to_string(), v)).collect();
    assert_eq!(values(&d), want);
    assert_eq!(values(&open(&saved)), want);
    // The inspector (the CLI's forms) sees the values, and an appearance on every widget.
    let ins = Inspector::open(Arc::new(Bytes::Owned(saved.clone())), None).unwrap();
    let f = ins.form();
    let v: Vec<Option<String>> = f.fields.iter().map(|f| f.value.as_ref().map(|v| v.to_string())).collect();
    assert_eq!(v[0].as_deref(), Some("\"Ada Lövelace\""));
    assert_eq!(f.fields[2].checked, Some(true));
    assert_eq!(f.fields[3].checked, Some(true));
    assert_eq!(v[4].as_deref(), Some("\"g\""));
    let e = open(&saved);
    for fd in forms::fields(&e) {
        for w in fd.widgets {
            let wd = e.get_dict(w.annot).unwrap();
            assert!(wd.has(b"AP"), "{} has no appearance", fd.name);
        }
    }
    // The radio buttons show the chosen one.
    let as_of = |i: usize| e.get_dict(forms::fields(&e)[3].widgets[i].annot).unwrap().name(b"AS").map(|n| n.to_vec());
    assert_eq!((as_of(0), as_of(1)), (Some(b"S".to_vec()), Some(b"Off".to_vec())));
}

fn appearances_draw_the_values() {
    let base = doc();
    let mut d = open(&base);
    fill(&mut d);
    let saved = Document::from_bytes(d.to_bytes(&SaveOptions::default()).unwrap(), None).unwrap();
    let preview = Document::from_bytes(base, None).unwrap().with_overlay(d.overlay().unwrap()).unwrap();
    for doc in [&preview, &saved] {
        let b = doc.render(&RenderRequest::page(0, 2.0), &CancelToken::new()).unwrap();
        // Dark pixels inside a page-space box (top-left origin), at scale 2.
        let ink = |r: [f64; 4]| {
            let mut n = 0;
            for y in (r[1] * 2.0) as u32..(r[3] * 2.0) as u32 {
                for x in (r[0] * 2.0) as u32..(r[2] * 2.0) as u32 {
                    let i = ((y * b.width + x) * 4) as usize;
                    if b.data[i] < 128 && b.data[i + 1] < 128 {
                        n += 1;
                    }
                }
            }
            n
        };
        assert!(ink([20.0, 30.0, 200.0, 50.0]) > 50, "name not drawn");
        assert!(ink([20.0, 60.0, 200.0, 150.0]) > 50, "notes not drawn");
        assert!(ink([20.0, 166.0, 34.0, 180.0]) > 20, "check box not drawn");
        assert!(ink([60.0, 196.0, 74.0, 210.0]) > 10, "radio button not drawn");
        assert!(ink([20.0, 230.0, 200.0, 250.0]) > 50, "combo box not drawn");
        assert!(ink([20.0, 260.0, 200.0, 340.0]) > 50, "list box not drawn");
        assert_eq!(ink([220.0, 30.0, 290.0, 380.0]), 0);
    }
}

/// M-5 (security review): filling keeps a certification signature; signatures inherit their type.
#[test]
fn filling_keeps_certifications() {
    let cases: &[(&str, fn())] = &[
        ("filling_keeps_the_certification", filling_keeps_the_certification),
        ("signatures_inherit_their_type_and_count_certifications", signatures_inherit_their_type_and_count_certifications),
    ];
    for (name, case) in cases {
        eprintln!("case: {name}");
        case();
    }
}

/// Fill forms: values saved incrementally and read back, their appearances drawn.
#[test]
fn forms_fill_and_read_back() {
    let cases: &[(&str, fn())] = &[
        ("filled_values_save_incrementally_and_read_back", filled_values_save_incrementally_and_read_back),
        ("appearances_draw_the_values", appearances_draw_the_values),
    ];
    for (name, case) in cases {
        eprintln!("case: {name}");
        case();
    }
}

/// Pixels of page 0's page-space box `r` (top-left origin) at scale 2, after `change`.
fn drawn(change: impl Fn(&mut EditDoc), r: [f64; 4]) -> Vec<u8> {
    let mut d = open(&doc());
    change(&mut d);
    let saved = Document::from_bytes(d.to_bytes(&SaveOptions::default()).unwrap(), None).unwrap();
    let b = saved.render(&RenderRequest::page(0, 2.0), &CancelToken::new()).unwrap();
    let mut out = Vec::new();
    for y in (r[1] * 2.0) as u32..(r[3] * 2.0) as u32 {
        let row = ((y * b.width + (r[0] * 2.0) as u32) * 4) as usize;
        out.extend_from_slice(&b.data[row..row + ((r[2] - r[0]) * 2.0) as usize * 4]);
    }
    out
}

fn set_name(d: &mut EditDoc, v: &str) {
    let f = forms::fields(d).into_iter().find(|f| f.name == "name").unwrap().field;
    d.apply(Op::SetFields { values: vec![(f, Value::Text(v.into()))] }).unwrap();
}

/// Japanese, Greek and Arabic values are drawn, not as `?` (they were: the appearance was set in
/// Helvetica, WinAnsi), in an embedded subset of a font that has them (Type0; Type 3 outlines for
/// a CFF2 face, Android's CJK font).
fn other_scripts_are_drawn_in_fields() {
    let field = [20.0, 30.0, 200.0, 50.0];
    for v in ["山田 太郎", "Ελένη", "محمد"] {
        let qs: String = v.chars().map(|c| if c == ' ' { ' ' } else { '?' }).collect();
        let (shown, unknown) = (drawn(|d| set_name(d, v), field), drawn(|d| set_name(d, &qs), field));
        assert!(shown != unknown, "{v} is drawn as {qs}");
        let mut d = open(&doc());
        set_name(&mut d, v);
        let saved = d.to_bytes(&SaveOptions::default()).unwrap();
        let s = String::from_utf8_lossy(&saved);
        assert!(s.contains("/ToUnicode") && (s.contains("/Identity-H") && (s.contains("/FontFile2") || s.contains("/FontFile3")) || s.contains("/Type3")), "{v}: no embedded font");
        assert!(saved.len() < doc().len() + 64 * 1024, "{v}: {} bytes, not a subset", saved.len());
        assert_eq!(values(&open(&saved))[0].1, Value::Text(v.into()));
    }
}

/// FNV-1a, for comparing appearances with what they were.
fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf29ce484222325u64, |h, &c| (h ^ c as u64).wrapping_mul(0x100000001b3))
}

/// Latin values' appearances are byte for byte what they were before other scripts were drawn.
fn latin_appearances_are_unchanged() {
    let mut d = open(&doc());
    fill(&mut d);
    let mut all = Vec::new();
    for f in forms::fields(&d) {
        for w in f.widgets {
            let wd = d.get_dict(w.annot).unwrap();
            let Some(reader_ops::pdf::Obj::Dict(ap)) = wd.get(b"AP").map(|a| d.resolve(a)) else { continue };
            let Some(reader_ops::pdf::Obj::Stream(s)) = ap.get(b"N").map(|n| d.resolve(n)) else { continue };
            all.extend(d.stream_decoded(&s).unwrap());
            all.extend(format!("{:?}", s.dict.get(b"Resources")).into_bytes());
        }
    }
    assert_eq!(fnv(&all), LATIN_APPEARANCES, "{}", String::from_utf8_lossy(&all));
}
const LATIN_APPEARANCES: u64 = 3818098098477186983;

/// Text boxes take any script (they refused all but Windows-1252's letters).
fn text_boxes_take_other_scripts() {
    let r = [20.0, 100.0, 200.0, 130.0];
    let add = |text: &str| {
        let text = text.to_string();
        move |d: &mut EditDoc| {
            let m = Markup { shape: Shape::FreeText { rect: r, size: 12.0 }, color: [0.0; 3], opacity: 1.0, width: 1.0, contents: Some(text.clone()) };
            d.apply(Op::AddMarkup { page: 0, markup: m, id: "reader-0".into(), date: "D:20261129".into() }).unwrap();
        }
    };
    assert!(drawn(add("山田 太郎"), r) != drawn(add("?? ??"), r));
}

/// What the shown document lists under a point (no editor: `Document::annot_at`) is the editor's
/// annotation, a new one too (the shown document gives it another object number), and form
/// fields aren't in it.
#[test]
fn annotations_are_found_where_shown() {
    let bytes = doc();
    let base = Document::from_bytes(bytes.clone(), None).unwrap();
    assert!(base.annots(0).is_empty(), "form fields are listed: {:?}", base.annots(0));
    let mut d = open(&bytes);
    let m = Markup { shape: Shape::FreeText { rect: [20.0, 100.0, 200.0, 130.0], size: 12.0 }, color: [0.0; 3], opacity: 1.0, width: 1.0, contents: Some("Hi".into()) };
    let edit::OpResult::Annot(added) = d.apply(Op::AddMarkup { page: 0, markup: m, id: "reader-0".into(), date: "D:20261201".into() }).unwrap() else { panic!("no annotation") };
    let shown = base.with_overlay(d.overlay().unwrap()).unwrap();
    let a = shown.annot_at(0, [100.0, 115.0]).expect("the text box is listed where it is");
    assert_eq!(a.subtype, "FreeText");
    assert_eq!(edit::annots::at(&d, 0, a.index), Some(added));
    assert!(shown.annot_at(0, [100.0, 300.0]).is_none());
}

/// A text box left out of a drawing (`RenderRequest::hidden_annot`, by its place in the page's
/// list, `annots::place`): where it is, the page as it was without it; another box as drawn.
/// What a box being moved or typed in is drawn over (a plain fill hid the page's text too).
#[test]
fn a_text_box_is_left_out_of_a_drawing() {
    let bytes = doc();
    let base = Document::from_bytes(bytes.clone(), None).unwrap();
    let mut d = open(&bytes);
    let mut add = |rect: [f64; 4], text: &str| {
        let m = Markup { shape: Shape::FreeText { rect, size: 12.0 }, color: [0.0; 3], opacity: 1.0, width: 1.0, contents: Some(text.into()) };
        let edit::OpResult::Annot(a) = d.apply(Op::AddMarkup { page: 0, markup: m, id: format!("reader-{text}"), date: "D:20261201".into() }).unwrap() else { panic!("no annotation") };
        a
    };
    let (one, two) = (add([20.0, 100.0, 200.0, 130.0], "One"), add([20.0, 200.0, 200.0, 230.0], "Two"));
    let shown = base.with_overlay(d.overlay().unwrap()).unwrap();
    let i = edit::annots::place(&d, 0, one).expect("the box is in the page's list");
    assert_eq!(edit::annots::at(&d, 0, i), Some(one));
    assert!(edit::annots::place(&d, 0, two).is_some_and(|j| j != i));
    let draw = |doc: &Document, hidden: Option<usize>, y: u32| {
        let req = RenderRequest { hidden_annot: hidden, display_list: false, ..RenderRequest::page(0, 2.0).region(reader_core::PixelRect::new(36, y, 372, 68)) };
        doc.render(&req, &CancelToken::new()).unwrap().data
    };
    assert!(draw(&shown, None, 196) != draw(&base, None, 196), "the box is drawn");
    assert!(draw(&shown, Some(i), 196) == draw(&base, None, 196), "where the box left out was, the page as it was");
    assert!(draw(&shown, Some(i), 396) == draw(&shown, None, 396), "the other box as drawn");
    assert!(draw(&shown, Some(i), 396) != draw(&base, None, 396));
}

/// The editor opened on the file reader-core has open (its parse and bytes shared, not read
/// again) saves as one opened from the file: an incremental update after the file's own bytes.
#[test]
fn editing_the_open_file_saves_it() {
    let bytes = doc();
    let shown = Document::from_bytes(bytes.clone(), None).unwrap();
    let mut d = edit::open_engine(shown.engine_file().expect("the file as read"), None, None).unwrap();
    let m = Markup { shape: Shape::FreeText { rect: [20.0, 100.0, 200.0, 130.0], size: 12.0 }, color: [0.0; 3], opacity: 1.0, width: 1.0, contents: Some("Saved".into()) };
    d.apply(Op::AddMarkup { page: 0, markup: m, id: "reader-0".into(), date: "D:20261201".into() }).unwrap();
    let saved = d.to_bytes(&SaveOptions { mode: edit::SaveMode::Incremental, ..Default::default() }).unwrap();
    assert!(saved.starts_with(&bytes) && saved.len() > bytes.len(), "not an update after the file");
    let back = Document::from_bytes(saved, None).unwrap();
    assert_eq!(back.annots(0).iter().map(|a| a.subtype.as_str()).collect::<Vec<_>>(), ["FreeText"]);
}

/// A text box typed in place (its preview, `annots::text_box_preview`) is drawn as the saved
/// file draws it: the same lines, wrapped at the same words, where they land on the page.
fn text_boxes_draw_as_typed() {
    let r = [20.0, 100.0, 150.0, 200.0];
    let text = "Typed in place, wrapped where the file wraps it\nand a second paragraph";
    let saved = drawn(
        |d: &mut EditDoc| {
            let m = Markup { shape: Shape::FreeText { rect: r, size: 12.0 }, color: [0.0; 3], opacity: 1.0, width: 1.0, contents: Some(text.into()) };
            d.apply(Op::AddMarkup { page: 0, markup: m, id: "reader-0".into(), date: "D:20261130".into() }).unwrap();
        },
        r,
    );
    let p = edit::annots::text_box_preview(text, r, 12.0).unwrap();
    let (w, h) = (((r[2] - r[0]) * 2.0) as u16, ((r[3] - r[1]) * 2.0) as u16);
    let to_px = kurbo::Affine::scale(2.0) * kurbo::Affine::translate((-r[0], -r[1]));
    let glyphs: Vec<kurbo::BezPath> = p.glyphs.iter().map(|g| to_px * g.clone()).collect();
    let typed = reader_core::fill_paths(&glyphs, [0, 0, 0, 255], [255; 4], w, h);
    // Each row band of ink (a line of text) and how far it reaches, in pixels.
    let bands = |px: &[u8]| {
        let ink = |x: usize, y: usize| px[(y * w as usize + x) * 4] < 128;
        let rows: Vec<Option<(usize, usize)>> = (0..h as usize).map(|y| {
            let xs: Vec<usize> = (0..w as usize).filter(|&x| ink(x, y)).collect();
            Some((*xs.first()?, *xs.last()?))
        }).collect();
        let mut out: Vec<[usize; 4]> = Vec::new();
        for (y, row) in rows.iter().enumerate() {
            match (row, out.last_mut()) {
                (Some((a, b)), Some(last)) if last[3] + 1 >= y => *last = [last[0].min(*a), last[1], last[2].max(*b), y],
                (Some((a, b)), _) => out.push([*a, y, *b, y]),
                _ => {}
            }
        }
        out
    };
    let (s, t) = (bands(&saved), bands(&typed));
    // Wrapped (two paragraphs, three lines or more), as the file wraps it.
    assert!(p.lines.len() > 2, "{:?}", p.lines);
    assert_eq!(s.len(), t.len(), "lines saved {s:?}, typed {t:?}");
    for (a, b) in s.iter().zip(&t) {
        assert!(a.iter().zip(b).all(|(x, y)| x.abs_diff(*y) <= 2), "a line lands elsewhere: saved {a:?}, typed {b:?}");
    }
    // The caret after the last character is where the last line's ink ends.
    let last = p.lines.last().unwrap();
    assert_eq!(last.end, text.chars().count());
    assert!(((last.carets.last().unwrap() - r[0]) * 2.0 - t.last().unwrap()[2] as f64).abs() <= 3.0);
}

/// Typed signatures draw letters their font lacks in a font that has them (two missing glyphs
/// drew alike: 山田 and 田山 were the same).
fn typed_signatures_take_other_scripts() {
    let font = include_bytes!("../../../../apps/desktop/assets/DancingScript.ttf");
    let outlines = |t: &str| format!("{:?}", edit::sign::typed(t, font, [0.0; 3]).unwrap().ink);
    assert!(outlines("山田") != outlines("田山"));
    assert_eq!(outlines("Ada"), outlines("Ada"));
}

/// Form values, text boxes and typed signatures in scripts the standard fonts lack (Japanese,
/// Greek, Arabic) are drawn in a font of the system's that has them; Latin ones as before.
#[test]
fn other_scripts_are_drawn() {
    let cases: &[(&str, fn())] = &[
        ("other_scripts_are_drawn_in_fields", other_scripts_are_drawn_in_fields),
        ("latin_appearances_are_unchanged", latin_appearances_are_unchanged),
        ("text_boxes_take_other_scripts", text_boxes_take_other_scripts),
        ("text_boxes_draw_as_typed", text_boxes_draw_as_typed),
        ("typed_signatures_take_other_scripts", typed_signatures_take_other_scripts),
    ];
    let mut failed = Vec::new();
    for (name, case) in cases {
        eprintln!("case: {name}");
        if std::panic::catch_unwind(case).is_err() {
            failed.push(*name);
        }
    }
    assert!(failed.is_empty(), "failed: {failed:?}");
}
