//! Fonts written inline in a page's resources (a dictionary, not a reference to one) are each
//! their own style: they share the page's object number, so every one of them read as the first
//! (all bold after a bold heading, code no longer monospace).

use reader_core::Document;
use std::collections::HashMap;

/// One page: three fonts inline in its resources, and a form XObject with two of its own.
fn pdf() -> Vec<u8> {
    let font = |name: &str| format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} >>");
    let content = "BT /F2 16 Tf 72 720 Td (Heading) Tj ET\nBT /F1 11 Tf 72 690 Td (plain words) Tj ET\nBT /F4 11 Tf 72 670 Td (code) Tj ET\n/X1 Do\n";
    let form = "BT /F1 11 Tf 72 400 Td (boxed) Tj ET\nBT /F2 11 Tf 72 380 Td (Strong) Tj ET\n";
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 612 792] >>".to_string(),
        format!("<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /Font << /F1 {} /F2 {} /F4 {} >> /XObject << /X1 5 0 R >> >> >>", font("Helvetica"), font("Helvetica-Bold"), font("Courier")),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        format!("<< /Type /XObject /Subtype /Form /BBox [0 0 612 792] /Resources << /Font << /F1 {} /F2 {} >> >> /Length {} >>\nstream\n{form}\nendstream", font("Times-Roman"), font("Times-Bold"), form.len()),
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

#[test]
fn fonts_written_inline_are_each_their_own_style() {
    let doc = Document::from_bytes(pdf(), None).unwrap();
    let (tp, _) = doc.styled_page(0).unwrap();
    // Each style's letters, by font name.
    let mut text: HashMap<&str, String> = HashMap::new();
    for c in tp.chars.iter().filter(|c| c.style > 0 && !c.c.is_whitespace()) {
        text.entry(tp.styles[c.style as usize - 1].name.as_str()).or_default().push(c.c);
    }
    assert_eq!(tp.styles.len(), 5, "{:?}", tp.styles);
    for (name, words) in [("Helvetica-Bold", "Heading"), ("Helvetica", "plainwords"), ("Courier", "code"), ("Times-Roman", "boxed"), ("Times-Bold", "Strong")] {
        assert_eq!(text.get(name).map(String::as_str), Some(words), "{name}: {text:?}");
    }
    let style = |name: &str| tp.styles.iter().find(|s| s.name == name).unwrap();
    assert!(style("Helvetica-Bold").bold && !style("Helvetica").bold && style("Times-Bold").bold && !style("Times-Roman").bold);
    assert!(style("Courier").mono && !style("Helvetica").mono);
}
