//! Comparing documents (reader_core::compare): synthetic pairs for each kind of change, the
//! events (aligned first, the view first, the same every run), cancelling, and progit against a
//! copy edited with our own ops.

use reader_core::compare::{self, Change, Data, Event, Kind, Options, Subject};
use reader_core::{CancelToken, Document};
use std::sync::Arc;

/// A PDF of these pages (contents, size) in Helvetica as /F1, each page's `/Annots` (in order),
/// extra objects numbered after the pages (4 + 2 × pages onwards), and catalog entries.
fn pdf_full(pages: &[(String, [f32; 2])], annots: &[&str], extra: &[String], catalog_extra: &str) -> Vec<u8> {
    let n = pages.len();
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + 2 * i)).collect();
    let mut objs = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {catalog_extra} >>"),
        format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    for (i, (c, [w, h])) in pages.iter().enumerate() {
        let a = annots.get(i).map(|a| format!("/Annots [{a}]")).unwrap_or_default();
        objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> {a} >>", 5 + 2 * i));
        objs.push(format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len() + 1));
    }
    objs.extend(extra.iter().cloned());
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

fn pdf(pages: &[String]) -> Vec<u8> {
    let p: Vec<(String, [f32; 2])> = pages.iter().map(|c| (c.clone(), [612.0, 792.0])).collect();
    pdf_full(&p, &[], &[], "")
}

fn open(b: Vec<u8>) -> Document {
    Document::from_bytes(b, None).unwrap()
}

const WORDS: &[&str] = &[
    "river", "stone", "quiet", "market", "signal", "winter", "harbor", "engine", "copper", "garden", "lantern", "meadow", "orbit", "pillar", "ribbon", "saddle", "timber", "velvet", "willow", "anchor", "basket", "candle", "desert",
    "ember", "falcon", "glacier", "hollow", "island", "jasmine", "kettle", "ladder", "mirror", "needle", "oyster", "pepper", "quarry", "rocket", "silver", "tunnel", "valley", "walnut", "yonder",
];

/// `n` words, the same for the same seed.
fn words(seed: u64, n: usize) -> Vec<&'static str> {
    let mut s = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    (0..n)
        .map(|_| {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            WORDS[(s >> 33) as usize % WORDS.len()]
        })
        .collect()
}

/// A distinct line: its number, then words.
fn line(i: u64) -> String {
    format!("Line {i} {}", words(i, 8).join(" "))
}

/// Lines from the top of a page, 14 pt apart.
fn page(lines: &[String]) -> String {
    let mut c = String::from("BT /F1 11 Tf 72 740 Td 14 TL\n");
    for l in lines {
        c.push_str(&format!("({l}) Tj T*\n"));
    }
    c.push_str("ET\n");
    c
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut out: Vec<String> = vec![String::new()];
    for w in text.split(' ') {
        let cur = out.last_mut().unwrap();
        if !cur.is_empty() && cur.len() + 1 + w.len() > width {
            out.push(w.to_string());
        } else {
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(w);
        }
    }
    out
}

/// `k` pages of 30 distinct lines each, numbered from `from`.
fn pages(from: u64, k: u64) -> Vec<String> {
    (0..k).map(|p| page(&(0..30).map(|i| line(from + p * 100 + i)).collect::<Vec<_>>())).collect()
}

fn run(a: &Document, b: &Document, o: &Options) -> compare::Diff {
    compare::compare(a, b, &Data::default(), &Data::default(), o, &CancelToken::new(), |_| {}).unwrap()
}

fn texts(c: &Change) -> (String, String) {
    (c.a.as_ref().map(|s| s.text.clone()).unwrap_or_default(), c.b.as_ref().map(|s| s.text.clone()).unwrap_or_default())
}

#[test]
fn identical_documents_have_no_changes() {
    let b = pdf(&pages(0, 5));
    let d = run(&open(b.clone()), &open(b), &Options::default());
    assert!(d.changes.is_empty(), "{:?}", d.changes);
    assert!(d.summary.identical);
    assert_eq!(d.alignment.pages.len(), 5);
    assert!(d.alignment.pages.iter().enumerate().all(|(i, p)| p.a == Some(i) && p.b == Some(i)));
    assert_eq!(d.alignment.lines_matched, 150);
    // An anchor at the first and last line of each page.
    assert_eq!(d.alignment.anchors.len(), 10);
}

#[test]
fn an_inserted_page_is_one_change_and_shifts_nothing() {
    let a = pages(0, 5);
    let mut b = a.clone();
    b.insert(2, pages(9000, 1).remove(0));
    let d = run(&open(pdf(&a)), &open(pdf(&b)), &Options::default());
    assert_eq!(d.changes.len(), 1, "{:?}", d.changes);
    let c = &d.changes[0];
    assert_eq!((c.kind, c.on, c.page), (Kind::Insert, Subject::Page, 2));
    assert_eq!(c.b.as_ref().unwrap().spans[0].page, 2);
    let pairs: Vec<_> = d.alignment.pages.iter().map(|p| (p.a, p.b)).collect();
    assert_eq!(pairs, [(Some(0), Some(0)), (Some(1), Some(1)), (None, Some(2)), (Some(2), Some(3)), (Some(3), Some(4)), (Some(4), Some(5))]);
    // And deleted: the same the other way round.
    let d = run(&open(pdf(&b)), &open(pdf(&a)), &Options::default());
    assert_eq!(d.changes.len(), 1);
    assert_eq!((d.changes[0].kind, d.changes[0].on, d.changes[0].a.as_ref().unwrap().spans[0].page), (Kind::Delete, Subject::Page, 2));
}

#[test]
fn a_reflowed_paragraph_marks_only_the_changed_word() {
    let para = words(77, 120).join(" ");
    let edited = para.replacen("lantern", "lighthouse", 1);
    assert_ne!(para, edited);
    let before: Vec<String> = (0..8).map(line).collect();
    let after: Vec<String> = (8..16).map(line).collect();
    let doc = |p: &str, width: usize| pdf(&[page(&[before.clone(), wrap(p, width), after.clone()].concat())]);
    let d = run(&open(doc(&para, 80)), &open(doc(&edited, 55)), &Options::default());
    assert_eq!(d.changes.len(), 1, "{:?}", d.changes.iter().map(texts).collect::<Vec<_>>());
    let c = &d.changes[0];
    assert_eq!((c.kind, c.on), (Kind::Change, Subject::Text));
    assert_eq!(texts(c), ("lantern".to_string(), "lighthouse".to_string()));
    // Its place: one rectangle on each side, on the paragraph's lines.
    assert_eq!(c.a.as_ref().unwrap().spans[0].rects.len(), 1);
    assert!(c.b.as_ref().unwrap().spans[0].rects[0].y0 > 740.0 - 792.0 + 8.0 * 14.0);
}

#[test]
fn a_rewritten_paragraph_is_one_block() {
    let before: Vec<String> = (0..8).map(line).collect();
    let doc = |seed| pdf(&[page(&[before.clone(), wrap(&words(seed, 60).join(" "), 70)].concat())]);
    let d = run(&open(doc(1)), &open(doc(2)), &Options::default());
    assert_eq!(d.changes.len(), 1, "{:?}", d.changes.iter().map(texts).collect::<Vec<_>>());
    assert_eq!((d.changes[0].kind, d.changes[0].on), (Kind::Change, Subject::Text));
    assert_eq!(texts(&d.changes[0]).0.split(' ').count(), 60);
}

#[test]
fn a_moved_paragraph_is_one_move() {
    let paras: Vec<Vec<String>> = (0..5).map(|k| (0..4).map(|i| line(k * 10 + i)).collect()).collect();
    let a = paras.concat();
    let b = [paras[0].clone(), paras[1].clone(), paras[3].clone(), paras[4].clone(), paras[2].clone()].concat();
    let d = run(&open(pdf(&[page(&a)])), &open(pdf(&[page(&b)])), &Options::default());
    assert_eq!(d.changes.len(), 1, "{:?}", d.changes);
    let c = &d.changes[0];
    assert_eq!((c.kind, c.on), (Kind::Move, Subject::Text));
    let (x, y) = texts(c);
    assert_eq!(x, y);
    assert!(x.starts_with("Line 20 "));
}

#[test]
fn a_changed_number_in_a_table() {
    let rows = [("Bolts", "120", "4.50"), ("Nuts", "300", "0.75"), ("Washers", "75", "0.20"), ("Screws", "220", "1.10")];
    let table = |price: &str| {
        let mut c = page(&(0..6).map(line).collect::<Vec<_>>());
        for (i, (item, qty, p)) in rows.iter().enumerate() {
            let y = 500.0 - 18.0 * i as f32;
            let p = if *item == "Nuts" { price } else { p };
            for (x, cell) in [(72.0, *item), (220.0, *qty), (340.0, p)] {
                c.push_str(&format!("BT /F1 11 Tf 1 0 0 1 {x} {y} Tm ({cell}) Tj ET\n"));
            }
        }
        pdf(&[c])
    };
    let d = run(&open(table("0.75")), &open(table("0.85")), &Options::default());
    assert_eq!(d.changes.len(), 1, "{:?}", d.changes.iter().map(texts).collect::<Vec<_>>());
    let c = &d.changes[0];
    assert_eq!((c.kind, c.on), (Kind::Change, Subject::Text));
    assert_eq!(texts(c), ("0.75".to_string(), "0.85".to_string()));
    let r = c.b.as_ref().unwrap().spans[0].rects[0];
    // The second row's baseline is at 482 (310 from the top).
    assert!(r.x0 >= 339.0 && r.x1 < 380.0 && (r.y0..r.y1).contains(&306.0), "{r:?}");
}

/// One text field, `amount`, holding `value`; a sticky note saying `note`.
fn form(value: &str, note: &str) -> Vec<u8> {
    let field = format!("<< /Type /Annot /Subtype /Widget /FT /Tx /T (amount) /V ({value}) /Rect [100 600 250 620] /P 4 0 R /F 4 >>");
    let sticky = format!("<< /Type /Annot /Subtype /Text /Rect [300 300 320 320] /Contents ({note}) >>");
    pdf_full(&[(page(&(0..30).map(line).collect::<Vec<_>>()), [612.0, 792.0])], &["6 0 R 7 0 R"], &[field, sticky], "/AcroForm << /Fields [6 0 R] >>")
}

fn data(b: &[u8]) -> Data {
    reader_ops::inspect::Inspector::open(Arc::new(reader_ops::Bytes::Owned(b.to_vec())), None).unwrap().compare_data(true)
}

#[test]
fn form_values_by_default_annotations_when_asked() {
    let (x, y) = (form("100", "ok"), form("120", "not ok"));
    let (da, db) = (data(&x), data(&y));
    let (a, b) = (open(x), open(y));
    let d = compare::compare(&a, &b, &da, &db, &Options::default(), &CancelToken::new(), |_| {}).unwrap();
    assert_eq!(d.changes.len(), 1, "{:?}", d.changes);
    let c = &d.changes[0];
    assert_eq!((c.kind, c.on, c.label.as_deref()), (Kind::Change, Subject::Form, Some("amount")));
    assert_eq!(texts(c), ("100".to_string(), "120".to_string()));
    assert_eq!(c.b.as_ref().unwrap().spans[0].rects[0], reader_core::Rect::new(100.0, 172.0, 250.0, 192.0));
    let o = Options { forms: false, annotations: true, ..Default::default() };
    let d = compare::compare(&a, &b, &da, &db, &o, &CancelToken::new(), |_| {}).unwrap();
    // Without form values, the value the field draws is page text like any other.
    assert_eq!(d.changes.len(), 2, "{:?}", d.changes);
    assert_eq!((d.changes[0].on, texts(&d.changes[0])), (Subject::Text, ("100".to_string(), "120".to_string())));
    assert_eq!((d.changes[1].kind, d.changes[1].on, d.changes[1].label.as_deref()), (Kind::Change, Subject::Annotation, Some("Text")));
    assert_eq!(texts(&d.changes[1]), ("ok".to_string(), "not ok".to_string()));
}

/// A page with a label and a text field whose appearance shows its value.
fn drawn_form(value: &str) -> Vec<u8> {
    let field = format!("<< /Type /Annot /Subtype /Widget /FT /Tx /T (amount) /V ({value}) /Rect [100 600 250 620] /P 4 0 R /F 4 /AP << /N 7 0 R >> >>");
    let ap = format!("BT /F1 12 Tf 2 5 Td ({value}) Tj ET");
    let ap = format!("<< /Type /XObject /Subtype /Form /BBox [0 0 150 20] /Resources << /Font << /F1 3 0 R >> >> /Length {} >>\nstream\n{ap}\nendstream", ap.len() + 1);
    pdf_full(&[("BT /F1 12 Tf 72 700 Td (Amount) Tj ET".to_string(), [612.0, 792.0])], &["6 0 R"], &[field, ap], "/AcroForm << /Fields [6 0 R] >>")
}

#[test]
fn a_field_value_drawn_on_the_page_is_one_form_change() {
    let (x, y) = (drawn_form("100"), drawn_form("120"));
    let (da, db) = (data(&x), data(&y));
    let d = compare::compare(&open(x), &open(y), &da, &db, &Options::default(), &CancelToken::new(), |_| {}).unwrap();
    assert_eq!(d.changes.len(), 1, "{:?}", d.changes);
    assert_eq!((d.changes[0].on, texts(&d.changes[0])), (Subject::Form, ("100".to_string(), "120".to_string())));
}

/// A drawing: three rectangles, the second at `x`, the whole shifted by `shift` points, and a
/// label.
fn drawing(x: f32, shift: f32, label: &str) -> String {
    format!("q 1 0 0 1 {shift} {shift} cm 0 0 0 RG 2 w 100 100 200 150 re S {x} 400 120 80 re S 0.5 g 150 550 100 100 re f Q BT /F1 12 Tf 420 120 Td ({label}) Tj ET\n")
}

#[test]
fn drawings_by_pixels_with_a_tolerance_and_words_masked() {
    let one = |c: String| open(pdf(&[c]));
    let base = one(drawing(350.0, 0.0, "Rev A"));
    // A rectangle moved 40 pt right: its old left edge and its new right edge (the top and
    // bottom edges overlap).
    let d = run(&base, &one(drawing(390.0, 0.0, "Rev A")), &Options::default());
    assert_eq!(d.changes.len(), 2, "{:?}", d.changes);
    assert!(d.changes.iter().all(|c| c.on == Subject::Graphic));
    let r = d.changes.iter().map(|c| c.b.as_ref().unwrap().spans[0].rects[0]).reduce(|x, y| x.union(&y)).unwrap();
    assert!(r.x0 <= 349.0 && r.x1 >= 511.0 && r.y0 <= 311.0 && r.y1 >= 393.0 && r.x1 - r.x0 < 180.0, "{r:?}");
    assert_eq!(d.timings.graphic_pages, 1);
    // Everything shifted by under half a point: nothing.
    let d = run(&base, &one(drawing(350.0, 0.4, "Rev A")), &Options::default());
    assert!(d.changes.is_empty(), "{:?}", d.changes);
    // The label changed: one text change, its pixels not reported again.
    let d = run(&base, &one(drawing(350.0, 0.0, "Rev B")), &Options::default());
    assert_eq!(d.changes.len(), 1, "{:?}", d.changes);
    assert_eq!(d.changes[0].on, Subject::Text);
    // Graphics off: only text.
    let d = run(&base, &one(drawing(390.0, 0.0, "Rev A")), &Options { graphics: false, ..Default::default() });
    assert!(d.changes.is_empty());
}

#[test]
fn aligned_first_then_the_view_first_the_same_every_run() {
    let a = pages(0, 10);
    let mut b = a.clone();
    for p in [1usize, 8] {
        b[p] = b[p].replacen(&format!("Line {} ", p * 100 + 5), &format!("Line {} changed ", p * 100 + 5), 1);
    }
    let (a, b) = (open(pdf(&a)), open(pdf(&b)));
    let events = |o: &Options| {
        let mut ev = Vec::new();
        let d = compare::compare(&a, &b, &Data::default(), &Data::default(), o, &CancelToken::new(), |e| match e {
            Event::Aligned(al) => ev.push(format!("aligned {}", al.pages.len())),
            Event::Region { region, changes } => ev.push(format!("region {region} page {}", changes[0].page)),
            Event::Progress { .. } => {}
        })
        .unwrap();
        (ev, d.changes)
    };
    let (ev, changes) = events(&Options { view: 8, threads: 1, ..Default::default() });
    assert_eq!(ev, ["aligned 10", "region 0 page 8", "region 1 page 1"]);
    assert_eq!(changes.iter().map(|c| c.page).collect::<Vec<_>>(), [1, 8]);
    for threads in [2, 8, 16] {
        assert_eq!(events(&Options { view: 8, threads, ..Default::default() }), (ev.clone(), changes.clone()));
    }
    let (ev0, changes0) = events(&Options::default());
    assert_eq!(ev0, ["aligned 10", "region 0 page 1", "region 1 page 8"]);
    let strip = |cs: &[Change]| cs.iter().map(|c| (c.kind, c.page, texts(c))).collect::<Vec<_>>();
    assert_eq!(strip(&changes0), strip(&changes));
}

#[test]
fn cancelled() {
    let b = pdf(&pages(0, 3));
    let cancel = CancelToken::new();
    cancel.cancel();
    let r = compare::compare(&open(b.clone()), &open(b), &Data::default(), &Data::default(), &Options::default(), &cancel, |_| {});
    assert_eq!(r.err().map(|e| e.kind), Some(reader_core::ErrorKind::Cancelled));
}

fn corpus(name: &str) -> Option<std::path::PathBuf> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus").join(name);
    p.exists().then_some(p)
}

/// Progit against a copy edited with our own ops: a word changed in place, a line stamped on a
/// page, a page deleted and one moved. Each is found once, and nothing else is.
#[test]
fn progit_against_a_lightly_edited_copy() {
    use reader_ops::edit::{self, Anchor, Op, SaveOptions, StampFont, StampSpec, text};
    let Some(path) = corpus("progit.pdf") else { return };
    let bytes = std::fs::read(&path).unwrap();
    let mut d = edit::open(Arc::new(reader_ops::Bytes::Owned(bytes.clone())), None, None).unwrap();
    // A word on page 50 changed in place: the first run of plain words that can be edited.
    let runs = text::runs(&d, 50).unwrap();
    let run0 = runs.iter().find(|r| r.blocked.is_none() && r.text.split(' ').filter(|w| w.len() > 3 && w.chars().all(char::is_alphabetic)).count() >= 3).expect("an editable run");
    let word = run0.text.split(' ').find(|w| w.len() > 3 && w.chars().all(char::is_alphabetic)).unwrap().to_string();
    let swapped: String = word.chars().rev().collect();
    d.apply(Op::EditText { page: 50, index: run0.index, text: run0.text.replacen(&word, &swapped, 1) }).unwrap();
    let spec = StampSpec { font: StampFont::Helvetica, size: 12.0, color: [1.0, 0.0, 0.0], opacity: 1.0, rotate: 0.0, anchor: Anchor::Bottom, margin: 18.0, offset: (0.0, 0.0), under: false };
    d.apply(Op::Stamp { items: vec![(300, "Reviewed by the compare test".into())], spec }).unwrap();
    // Page 100 deleted, page 200 moved after page 210.
    let mut picks = d.picks();
    let moved = picks.remove(200);
    picks.insert(210, moved);
    picks.remove(100);
    d.apply(Op::SetPages { picks, options: Default::default() }).unwrap();
    let edited = d.to_bytes(&SaveOptions::default()).unwrap();

    let (a, b) = (open(bytes), open(edited));
    let t = std::time::Instant::now();
    let diff = run(&a, &b, &Options::default());
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    eprintln!(
        "progit ({} pages): first region {:.1} ms, text {:.1} ms, all {:.1} ms ({} page pairs by pixels), {} changes",
        a.page_count(),
        diff.timings.first_region.unwrap_or(0.0),
        diff.timings.text,
        ms,
        diff.timings.graphic_pages,
        diff.changes.len()
    );
    for c in &diff.changes {
        eprintln!("  {:?} {:?} p{} {:?}", c.kind, c.on, c.page + 1, texts(c));
    }
    let has = |kind, on, f: &dyn Fn(&Change) -> bool| diff.changes.iter().filter(|c| c.kind == kind && c.on == on && f(c)).count();
    assert_eq!(has(Kind::Change, Subject::Text, &|c| texts(c) == (word.clone(), swapped.clone()) && c.a.as_ref().unwrap().spans[0].page == 50), 1, "the edited word");
    assert_eq!(has(Kind::Insert, Subject::Text, &|c| texts(c).1 == "Reviewed by the compare test"), 1, "the stamp");
    assert_eq!(has(Kind::Delete, Subject::Page, &|c| c.a.as_ref().unwrap().spans[0].page == 100), 1, "the deleted page");
    assert_eq!(has(Kind::Move, Subject::Page, &|c| c.a.as_ref().unwrap().spans[0].page == 200), 1, "the moved page");
    assert_eq!(diff.changes.len(), 4, "nothing else");
    assert!(diff.alignment.lines_matched as f64 >= 0.99 * diff.alignment.lines_a as f64);
}
