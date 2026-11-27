//! Editing text in place: runs read through their fonts, a change kept to the glyphs it touches,
//! the run's own font used where its embedded subset has the glyphs and a matching standard
//! font where it doesn't, saved as an incremental update, undone.

use reader_core::{CancelToken, Document, RenderRequest};
use reader_ops::Bytes;
use reader_ops::edit::{self, EditDoc, Op, OpResult, SaveOptions, text};
use std::sync::Arc;

/// One page, two lines in Helvetica (not embedded), the first shown with a typo.
fn doc() -> Vec<u8> {
    let content = "BT /F1 18 Tf 72 700 Td (Hello Wrold) Tj 0 -30 Td [(Second) -278 (line)] TJ ET";
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 612 792] >>".into(),
        "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len() + 1),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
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

fn open(b: &[u8]) -> EditDoc {
    edit::open(Arc::new(Bytes::Owned(b.to_vec())), None, None).unwrap()
}

fn set(d: &mut EditDoc, page: usize, index: usize, t: &str) -> reader_core::Result<text::Setting> {
    d.apply(Op::EditText { page, index, text: t.into() }).map(|r| match r {
        OpResult::Text(s) => s,
        other => panic!("{other:?}"),
    })
}

fn page_text(b: Vec<u8>, page: usize) -> String {
    Document::from_bytes(b, None).unwrap().text_page(page).unwrap().text()
}

#[test]
fn a_typo_fixed_in_a_standard_font() {
    let base = doc();
    let mut d = open(&base);
    let runs = text::runs(&d, 0).unwrap();
    assert_eq!(runs.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["Hello Wrold", "Second line"]);
    assert_eq!((runs[0].font.as_str(), runs[0].size.round()), ("Helvetica", 18.0));
    assert!(runs[0].rect[1] > 75.0 && runs[0].rect[3] < 97.0, "{:?}", runs[0].rect);
    assert_eq!(set(&mut d, 0, 0, "Hello World").unwrap(), text::Setting::default());
    let saved = d.to_bytes(&SaveOptions::default()).unwrap();
    assert!(saved.starts_with(&base), "an incremental update");
    let t = page_text(saved, 0);
    assert!(t.contains("Hello World") && !t.contains("Wrold") && t.contains("Second line"), "{t}");
    // Anything in the standard encoding goes; what isn't there is refused, and nothing changes.
    set(&mut d, 0, 0, "Grüße, 5 €").unwrap();
    assert!(set(&mut d, 0, 0, "你好").is_err());
    assert_eq!(text::runs(&d, 0).unwrap()[0].text, "Grüße, 5 €");
    // Undo, back to the typo.
    d.undo().unwrap();
    d.undo().unwrap();
    assert_eq!(text::runs(&d, 0).unwrap()[0].text, "Hello Wrold");
}

fn corpus(name: &str) -> Option<Vec<u8>> {
    std::fs::read(std::path::Path::new(&std::env::var("READER_CORPUS").ok()?).join(name)).ok()
}

/// Pixels of page 0 at scale 2 inside a page-space box.
fn pixels(b: &[u8], r: [f64; 4]) -> Vec<u8> {
    let doc = Document::from_bytes(b.to_vec(), None).unwrap();
    let bm = doc.render(&RenderRequest::page(0, 2.0), &CancelToken::new()).unwrap();
    let mut out = Vec::new();
    for y in (r[1] * 2.0) as u32..(r[3] * 2.0) as u32 {
        let i = ((y * bm.width + (r[0] * 2.0) as u32) * 4) as usize;
        out.extend_from_slice(&bm.data[i..i + ((r[2] - r[0]) * 2.0) as usize * 4]);
    }
    out
}

/// The paper's title (pdfTeX, a Times subset with words spaced by kerning): a word changed, the
/// rest of the line drawn exactly as before.
#[test]
fn pdftex_title_keeps_its_font_and_its_kerning() {
    let Some(base) = corpus("attention.pdf") else { return };
    let mut d = open(&base);
    let runs = text::runs(&d, 0).unwrap();
    let title = runs.iter().find(|r| r.text == "Attention Is All You Need").expect("the title is one run");
    let cov = text::coverage(&d, 0, title.index).unwrap();
    assert!(cov.embedded && cov.chars.contains(&'d') && !cov.chars.contains(&'ñ'), "{cov:?}");
    assert_eq!(set(&mut d, 0, title.index, "Attention Is All You Needed").unwrap().substitute, None);
    let saved = d.to_bytes(&SaveOptions::default()).unwrap();
    assert!(saved.starts_with(&base));
    assert!(page_text(saved.clone(), 0).contains("Attention Is All You Needed"));
    // "Attention Is All You " is pixel for pixel where it was.
    let left = [title.rect[0] - 2.0, title.rect[1] - 2.0, title.rect[0] + (title.rect[2] - title.rect[0]) * 0.75, title.rect[3] + 2.0];
    assert!(pixels(&base, left) == pixels(&saved, left), "the unchanged words moved");
    // A character the subset lacks: set in the standard font that matches (Times, bold).
    let line = runs.iter().find(|r| r.text.starts_with("Provided proper attribution")).unwrap();
    let s = set(&mut d, 0, line.index, &line.text.replace("Google", "Señor")).unwrap();
    assert_eq!((s.substitute, s.missing.as_slice()), (Some("Times-Roman"), ['ñ'].as_slice()));
    let t = page_text(d.to_bytes(&SaveOptions::default()).unwrap(), 0);
    assert!(t.contains("Señor"), "{t}");
    assert!(text::runs(&d, 0).unwrap().iter().any(|r| r.font == "Times-Roman" && r.text.contains('ñ')));
}

/// The IRS W-4: Helvetica Neue subsets (no K, V or X), WinAnsi, no ToUnicode.
#[test]
fn irs_form_subset() {
    let Some(base) = corpus("form_irs_fw4.pdf") else { return };
    let mut d = open(&base);
    let runs = text::runs(&d, 0).unwrap();
    let r = runs.iter().find(|r| r.text.starts_with("Internal Revenue Service")).unwrap();
    let s = set(&mut d, 0, r.index, "Internal Revenue Service X").unwrap();
    assert_eq!((s.substitute, s.missing.as_slice()), (Some("Helvetica"), ['X'].as_slice()));
    let s = set(&mut d, 0, r.index, "Internal Revenue Service").unwrap();
    assert_eq!(s.substitute, None);
    assert!(page_text(d.to_bytes(&SaveOptions::default()).unwrap(), 0).contains("Internal Revenue Service"));
}

/// The line being typed looks as it will on the page: the preview is the edit's own glyphs, in
/// the line's embedded font (NimbusRomNo9L-Regu here), where the renderer draws them; a character
/// the subset lacks comes from the regular standard font, never a bold one.
#[test]
fn the_preview_draws_what_the_edit_will() {
    let Some(base) = corpus("attention.pdf") else { return };
    let d = open(&base);
    let (page, run) = (0..d.page_count())
        .find_map(|p| text::runs(&d, p).unwrap().into_iter().find(|r| r.text.contains("beam size of")).map(|r| (p, r)))
        .expect("the beam search line");
    assert!(run.font.contains("NimbusRomNo9L-Regu"), "{}", run.font);
    let same = text::preview(&d, page, run.index, &run.text, 0.0).unwrap();
    let n = run.text.chars().count();
    assert_eq!(same.carets.len(), n + 1);
    assert!(same.carets.windows(2).all(|w| w[1] >= w[0] - 1e-6), "carets out of order");
    assert!(same.glyphs.len() >= run.text.chars().filter(|c| !c.is_whitespace()).count());
    assert_eq!(same.color, [0.0; 3]);
    let r = run.rect;
    let ink = same.glyphs.iter().map(kurbo::Shape::bounding_box).reduce(|a, b| a.union(b)).unwrap();
    assert!(ink.x0 >= r[0] - 1.0 && ink.x1 <= r[2] + 1.0 && ink.y0 >= r[1] - 2.0 && ink.y1 <= r[3] + 2.0, "{ink:?} outside {r:?}");
    // Where the renderer puts ink on the line, the preview's glyphs are: the same extent.
    let bm = Document::from_bytes(base.clone(), None).unwrap().render(&RenderRequest::page(page, 2.0), &CancelToken::new()).unwrap();
    let dark = |x: u32| ((r[1] * 2.0) as u32..(r[3] * 2.0) as u32).any(|y| bm.data[((y * bm.width + x) * 4) as usize] < 128);
    let cols: Vec<u32> = ((r[0] * 2.0) as u32 - 4..(r[2] * 2.0) as u32 + 4).filter(|x| dark(*x)).collect();
    let (left, right) = (*cols.first().unwrap() as f64 / 2.0, (*cols.last().unwrap() + 1) as f64 / 2.0);
    assert!((left - ink.x0).abs() < 1.0 && (right - ink.x1).abs() < 1.0, "rendered ink {left:.1}..{right:.1}, preview {:.1}..{:.1}", ink.x0, ink.x1);
    // A character the subset lacks: the regular standard font sets it.
    let more = text::preview(&d, page, run.index, &format!("{} ñ", run.text), 0.0).unwrap();
    assert_eq!(more.setting.substitute, Some("Times-Roman"));
    assert_eq!(more.carets.len(), n + 3);
    // The ñ (the run's spaces are word spaces between glyphs, not glyphs).
    assert_eq!(more.glyphs.len(), same.glyphs.len() + 1);
    assert!(more.carets[n + 2] > more.carets[n + 1], "the ñ has no width");
}

