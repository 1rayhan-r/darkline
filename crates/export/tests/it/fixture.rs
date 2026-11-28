//! A three-page fixture: a title, numbered headings, a paragraph with a word broken over a
//! line and italic words, a bulleted list, code in Courier, a ruled table, a paragraph that
//! goes on over the page, and a running footer.

use lopdf::{Document as Pdf, Object, Stream, dictionary};
use reader_core::{CancelToken, Document, Granularity, Selection};
use reader_export::{Format, Options, TextMode, convert, export, selection_markdown};

/// Text at (x, y) in a font of the page's resources, and lines to stroke.
fn page(text: &[(&str, f32, f32, f32, &str)], lines: &[(f32, f32, f32, f32)]) -> Vec<u8> {
    let mut s = String::new();
    for (font, size, x, y, t) in text {
        s.push_str(&format!("BT /{font} {size} Tf {x} {y} Td ({t}) Tj ET\n"));
    }
    s.push_str("0.5 w\n");
    for (x0, y0, x1, y1) in lines {
        s.push_str(&format!("{x0} {y0} m {x1} {y1} l S\n"));
    }
    s.into_bytes()
}

pub fn build() -> Vec<u8> {
    let mut doc = Pdf::with_version("1.7");
    let pages_id = doc.new_object_id();
    let font = |doc: &mut Pdf, name: &str| doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => name, "Encoding" => "WinAnsiEncoding" });
    let fonts = dictionary! {
        "R" => font(&mut doc, "Times-Roman"),
        "I" => font(&mut doc, "Times-Italic"),
        "B" => font(&mut doc, "Helvetica-Bold"),
        "C" => font(&mut doc, "Courier"),
        "H" => font(&mut doc, "Helvetica"),
    };
    let resources = doc.add_object(dictionary! { "Font" => fonts });
    let footer = [("H", 9.0, 72.0, 30.0, "Fixture footer"), ("H", 9.0, 530.0, 30.0, "1")];
    let mut p1 = vec![
        ("B", 24.0, 72.0, 720.0, "Export Fixture"),
        ("B", 16.0, 72.0, 680.0, "1 Introduction"),
        ("R", 11.0, 72.0, 660.0, "This paragraph is long enough to wrap onto the next line and it breaks a long word in hyphen-"),
        ("R", 11.0, 72.0, 646.0, "ation so that the export joins it again. Another sentence follows here with some"),
        ("I", 11.0, 72.0, 632.0, "italic words"),
        ("R", 11.0, 132.0, 632.0, "in it."),
        ("H", 11.0, 72.0, 600.0, "\\225 First item of the list"),
        ("H", 11.0, 72.0, 586.0, "\\225 Second item of the list"),
        ("C", 10.0, 72.0, 556.0, "$ derringer export file.pdf --to md"),
        ("C", 10.0, 72.0, 544.0, "    --json"),
        ("H", 11.0, 80.0, 500.0, "Name"),
        ("H", 11.0, 250.0, 500.0, "Value"),
        ("H", 11.0, 80.0, 480.0, "alpha"),
        ("H", 11.0, 250.0, 480.0, "1.5"),
        ("H", 11.0, 80.0, 460.0, "beta"),
        ("H", 11.0, 250.0, 460.0, "2.25"),
        ("R", 11.0, 72.0, 120.0, "A last paragraph on this page that is not finished when the page ends, and the paragraph"),
    ];
    p1.extend(footer);
    let grid = [(76.0, 515.0, 400.0, 515.0), (76.0, 495.0, 400.0, 495.0), (76.0, 475.0, 400.0, 475.0), (76.0, 455.0, 400.0, 455.0), (76.0, 455.0, 76.0, 515.0), (240.0, 455.0, 240.0, 515.0), (400.0, 455.0, 400.0, 515.0)];
    let mut p2 = vec![("R", 11.0, 72.0, 720.0, "continues on the next page."), ("B", 16.0, 72.0, 680.0, "2 Second section"), ("R", 11.0, 72.0, 660.0, "The second section has one sentence.")];
    p2.extend([("H", 9.0, 72.0, 30.0, "Fixture footer"), ("H", 9.0, 530.0, 30.0, "2")]);
    let mut p3 = vec![("B", 16.0, 72.0, 680.0, "3 Third section"), ("R", 11.0, 72.0, 660.0, "The third section has one sentence too.")];
    p3.extend([("H", 9.0, 72.0, 30.0, "Fixture footer"), ("H", 9.0, 530.0, 30.0, "3")]);
    let mut kids = Vec::new();
    for (text, lines) in [(p1, &grid[..]), (p2, &[][..]), (p3, &[][..])] {
        let c = doc.add_object(Stream::new(dictionary! {}, page(&text, lines)));
        let id = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages_id, "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()], "Contents" => c, "Resources" => resources });
        kids.push(Object::Reference(id));
    }
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => 3 }));
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn md(opts: &Options) -> String {
    let doc = Document::from_bytes(build(), None).unwrap();
    let mut out = Vec::new();
    export(&doc, &[0, 1, 2], opts, None, &CancelToken::new(), &mut out).unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn markdown_has_every_block_kind() {
    let m = md(&Options::default());
    assert!(m.starts_with("# Export Fixture\n"), "{m}");
    assert!(m.contains("\n## 1 Introduction\n") && m.contains("\n## 2 Second section\n"), "{m}");
    // The broken word joined, its hyphen gone; italic marked.
    assert!(m.contains("long word in hyphenation so that") && !m.contains("hyphen-"), "{m}");
    assert!(m.contains("*italic words* in it."), "{m}");
    assert!(m.contains("- First item of the list\n- Second item of the list"), "{m}");
    assert!(m.contains("\x60\x60\x60\n$ derringer export file.pdf --to md\n    --json\n\x60\x60\x60"), "{m}");
    assert!(m.contains("| Name | Value |\n| --- | --- |\n| alpha | 1.5 |\n| beta | 2.25 |"), "{m}");
    // Over the page, the paragraph is one; the running footer and page numbers are gone.
    assert!(m.contains("and the paragraph continues on the next page."), "{m}");
    assert!(!m.contains("Fixture footer"), "{m}");
}

#[test]
fn the_report_counts_what_was_written() {
    let doc = Document::from_bytes(build(), None).unwrap();
    let (blocks, report) = convert(&doc, &[0, 1, 2], &Options::default(), None, &CancelToken::new()).unwrap();
    assert!(!blocks.is_empty());
    assert_eq!(report.blocks.tables, 1);
    assert_eq!(report.tables[0].rows, 3);
    assert_eq!(report.blocks.lists, 1);
    assert_eq!(report.blocks.list_items, 2);
    assert_eq!(report.blocks.code, 1);
    assert_eq!(report.heading_source.as_deref(), Some("text"));
    assert_eq!(report.furniture_lines, 6);
}

#[test]
fn plain_text_modes() {
    let p = md(&Options { format: Format::Text, page_breaks: true, ..Options::default() });
    assert!(p.contains("1 Introduction\n\nThis paragraph is long enough"), "{p}");
    assert!(p.contains("- First item of the list") && p.contains("Name\tValue") && p.contains('\x0c'), "{p}");
    assert!(!p.contains('#') && !p.contains("**"), "{p}");
    let lines = md(&Options { format: Format::Text, text_mode: TextMode::Lines, ..Options::default() });
    assert!(lines.contains("long word in hyphenation\nso that the export"), "{lines}");
    assert!(lines.contains("Fixture footer"), "lines as on the page keep the footer: {lines}");
    let layout = md(&Options { format: Format::Text, text_mode: TextMode::Layout, ..Options::default() });
    assert!(layout.contains("Name") && layout.contains("Value"));
}

#[test]
fn page_markers_and_front_matter() {
    let m = md(&Options { page_markers: true, front_matter: true, ..Options::default() });
    assert!(m.contains("<!-- page 1 -->") && m.contains("<!-- page 3 -->"), "{m}");
}

#[test]
fn a_selection_copies_as_markdown() {
    let doc = Document::from_bytes(build(), None).unwrap();
    let tp = doc.text_page(0).unwrap();
    let mut sel = Selection::start(&tp, 0, Granularity::Char);
    sel.extend(&tp, tp.chars.len());
    let m = selection_markdown(&doc, &sel, &CancelToken::new()).unwrap();
    assert!(m.contains("- First item of the list") && m.contains("$ derringer export file.pdf --to md"), "{m}");
    assert!(!m.contains("Fixture footer") || m.matches("Fixture footer").count() == 1, "{m}");
}
