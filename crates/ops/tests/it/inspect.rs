//! Objects written inline (a dictionary, not a reference to one) have their container's object
//! number: the outline's and the attachments' checks for an object seen before took a second inline
//! one for the first. Those checks still stop a loop and a file listed twice.

use reader_ops::Bytes;
use reader_ops::inspect::Inspector;
use std::sync::Arc;

/// A PDF from object bodies (each without `N 0 obj`), with a correct cross-reference table.
fn pdf(objs: &[String]) -> Inspector {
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
    Inspector::open(Arc::new(Bytes::Owned(out)), None).unwrap()
}

/// Catalog (with `catalog`), pages, one page (with `page`), then `more` from object 4 on.
fn doc(catalog: &str, page: &str, more: &[String]) -> Inspector {
    let mut objs = vec![format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>"), "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(), format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] {page} >>")];
    objs.extend_from_slice(more);
    pdf(&objs)
}

fn item(title: &str, rest: &str) -> String {
    format!("<< /Title ({title}) /Dest [3 0 R /XYZ 0 700 null] {rest} >>")
}

fn titles(ins: &Inspector) -> Vec<String> {
    ins.outline().into_iter().map(|e| e.title).collect()
}

#[test]
fn an_outline_written_inline_has_every_entry() {
    let chain = item("One", &format!("/Next {}", item("Two", &format!("/Next {}", item("Three", "")))));
    let ins = doc("/Outlines 4 0 R", "", &[format!("<< /Type /Outlines /First {chain} /Count 3 >>")]);
    assert_eq!(titles(&ins), ["One", "Two", "Three"]);
}

#[test]
fn an_outline_that_leads_back_stops() {
    let ins = doc("/Outlines 4 0 R", "", &["<< /Type /Outlines /First 5 0 R /Count 2 >>".to_string(), item("One", "/Next 6 0 R"), item("Two", "/Next 5 0 R")]);
    assert_eq!(titles(&ins), ["One", "Two"]);
}

fn attachment(fs: &str, y: u32) -> String {
    format!("<< /Type /Annot /Subtype /FileAttachment /Rect [72 {y} 92 {}] /FS {fs} >>", y + 20)
}

fn filespec(name: &str, file: u32) -> String {
    format!("<< /Type /Filespec /F ({name}) /UF ({name}) /EF << /F {file} 0 R >> >>")
}

fn embedded(data: &str) -> String {
    format!("<< /Type /EmbeddedFile /Length {} >>\nstream\n{data}\nendstream", data.len())
}

#[test]
fn two_attachments_written_inline_are_both_listed() {
    let annots = format!("/Annots [{} {}]", attachment(&filespec("first.txt", 4), 600), attachment(&filespec("second.txt", 5), 500));
    let ins = doc("", &annots, &[embedded("first file"), embedded("second file")]);
    let names: Vec<String> = ins.attachments().into_iter().map(|a| a.filename).collect();
    assert_eq!(names, ["first.txt", "second.txt"]);
}

#[test]
fn a_file_the_document_and_a_page_both_name_is_listed_once() {
    let ins = doc("/Names << /EmbeddedFiles << /Names [(report.txt) 5 0 R] >> >>", &format!("/Annots [{}]", attachment("5 0 R", 600)), &[embedded("the report"), filespec("report.txt", 4)]);
    let list = ins.attachments();
    assert_eq!(list.len(), 1, "{:?}", list.iter().map(|a| (&a.filename, a.page)).collect::<Vec<_>>());
}

/// Two 2x2 images, one drawn 100 pt square at (50, 50) and one 40 pt at (400, 600), as hex.
fn two_images() -> Inspector {
    let image = |hex: &str| format!("<< /Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length {} >>\nstream\n{hex}>\nendstream", hex.len() + 1);
    let content = "q 100 0 0 100 50 50 cm /Im1 Do Q q 40 0 0 40 400 600 cm /Im2 Do Q";
    doc(
        "",
        "/Contents 4 0 R /Resources << /XObject << /Im1 5 0 R /Im2 6 0 R >> >>",
        &[format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()), image("ff000000ff000000ffffffff"), image("00000000000000000000000")],
    )
}

/// A figure that's one image is that image (its own pixels, for a viewer's Save image); one over
/// two images, or over part of one, isn't.
#[test]
fn a_figure_is_its_image_only_when_it_is_exactly_one() {
    let ins = two_images();
    // Page space from the top: the first image's box is 50..150 across, 642..742 down.
    let (info, px) = ins.figure_image(0, [50.0, 642.0, 150.0, 742.0]).unwrap().expect("one image");
    assert_eq!((info.width, info.height), (2, 2));
    assert!(matches!(px, reader_ops::inspect::PixelData::Raw { width: 2, height: 2, channels: 3, .. }));
    assert!(ins.figure_image(0, [52.0, 644.0, 148.0, 740.0]).unwrap().is_some(), "a box a little inside it");
    assert!(ins.figure_image(0, [40.0, 140.0, 460.0, 752.0]).unwrap().is_none(), "two images");
    assert!(ins.figure_image(0, [50.0, 642.0, 100.0, 742.0]).unwrap().is_none(), "half of one");
    assert!(ins.figure_image(0, [300.0, 300.0, 350.0, 350.0]).unwrap().is_none(), "none there");
}
