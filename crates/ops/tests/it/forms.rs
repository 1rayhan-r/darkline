//! Form filling: every field kind written, read back by the editor and by the inspector the CLI's
//! `forms` uses, saved as an incremental update, undone; appearances generated and drawn.

use reader_core::{CancelToken, Document, RenderRequest};
use reader_ops::Bytes;
use reader_ops::edit::forms::{self, Kind, Value};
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
#[test]
#[ignore = "fails on main (M-5): filling removes all of /Perms, the certification included"]
fn filling_keeps_the_certification() {
    let mut d = open(&certified());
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
#[test]
#[ignore = "fails on main (M-5): signatures() reads only /FT on the field itself"]
fn signatures_inherit_their_type_and_count_certifications() {
    let plain = String::from_utf8(doc()).unwrap();
    // The radio group's parent becomes a signature field: its kid (with a value) inherits /FT.
    let inherited = plain.replacen("<< /FT /Btn /T (size) /Ff 49152 /Kids [9 0 R 10 0 R] >>", "<< /FT /Sig /T (size) /Kids [9 0 R 10 0 R] >>", 1).replacen("<< /Parent 8 0 R /Type /Annot /Subtype /Widget /Rect [20 190 34 204]", "<< /Parent 8 0 R /T (a) /V << /Type /Sig /Contents <00> >> /Type /Annot /Subtype /Widget /Rect [20 190 34 204]", 1);
    assert_eq!(open(inherited.as_bytes()).signatures(), 1, "a signature field typed by its parent");
    assert!(open(&certified()).signatures() >= 1, "a certified document");
}

#[test]
fn reads_every_kind() {
    let d = open(&doc());
    let fs = forms::fields(&d);
    let kinds: Vec<&Kind> = fs.iter().map(|f| &f.kind).collect();
    assert!(matches!(kinds[0], Kind::Text { multiline: false, .. }));
    assert!(matches!(kinds[1], Kind::Text { multiline: true, .. }));
    assert_eq!(kinds[2..], [&Kind::Check, &Kind::Radio, &Kind::Combo { editable: false }, &Kind::List { multi: true }]);
    assert_eq!(fs[0].label.as_deref(), Some("Your name"));
    assert_eq!(fs[3].widgets.iter().map(|w| w.on.as_deref()).collect::<Vec<_>>(), [Some("S"), Some("Yes")]);
    assert_eq!(fs[4].options, [("r".into(), "Red".into()), ("g".into(), "Green".into())]);
    // Tab: page order, the radio group once.
    assert_eq!(forms::tab_order(&fs), [(0, 0), (1, 0), (2, 0), (3, 0), (4, 0), (5, 0)]);
}

#[test]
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

#[test]
fn undo_restores_the_values() {
    let mut d = open(&doc());
    let before = values(&d);
    fill(&mut d);
    assert_ne!(values(&d), before);
    d.undo().unwrap();
    assert_eq!(values(&d), before);
    // Clearing a text field removes its value.
    fill(&mut d);
    let name = forms::fields(&d)[0].field;
    d.apply(Op::SetFields { values: vec![(name, Value::Text(String::new()))] }).unwrap();
    assert_eq!(forms::fields(&d)[0].value, Value::Text(String::new()));
    // A value of the wrong kind is refused.
    assert!(d.apply(Op::SetFields { values: vec![(name, Value::On(None))] }).is_err());
    let size = forms::fields(&d)[3].field;
    assert!(d.apply(Op::SetFields { values: vec![(size, Value::On(Some("M".into())))] }).is_err());
}

#[test]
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

#[test]
fn missing_appearances_are_drawn() {
    // A value without an appearance (as forms filled by other tools that set NeedAppearances carry).
    let s = String::from_utf8(doc()).unwrap().replace("/T (name) /TU", "/T (name) /V (Pre-filled) /TU");
    let mut d = open(s.as_bytes());
    assert!(forms::ensure_appearances(&mut d).unwrap() >= 1);
    let e = &d;
    let w = forms::fields(e)[0].widgets[0].annot;
    assert!(e.get_dict(w).unwrap().has(b"AP"));
}

/// The IRS W-4 from the corpus: an XFA form whose AcroForm is what's filled.
#[test]
fn irs_w4() {
    let path = crate::common::corpus_dir().join("form_irs_fw4.pdf");
    let Ok(base) = std::fs::read(path) else { return };
    let mut d = open(&base);
    let fs = forms::fields(&d);
    assert_eq!(fs.len(), 48);
    let text = fs.iter().find(|f| matches!(f.kind, Kind::Text { .. }) && !f.read_only).unwrap().field;
    let check = fs.iter().find(|f| f.kind == Kind::Check).unwrap();
    let on = check.widgets[0].on.clone();
    d.apply(Op::SetFields { values: vec![(text, Value::Text("Jane Q. Public".into())), (check.field, Value::On(on.clone()))] }).unwrap();
    let saved = d.to_bytes(&SaveOptions::default()).unwrap();
    assert!(saved.starts_with(&base));
    let e = open(&saved);
    let got = forms::fields(&e);
    assert_eq!(got.iter().find(|f| f.field == text).unwrap().value, Value::Text("Jane Q. Public".into()));
    assert_eq!(got.iter().find(|f| f.field == check.field).unwrap().value, Value::On(on));
    let ins = Inspector::open(Arc::new(Bytes::Owned(saved)), None).unwrap();
    assert!(!ins.form().xfa, "the XFA would show other values in readers that prefer it");
}
