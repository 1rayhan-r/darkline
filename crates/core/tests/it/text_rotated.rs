//! Text on rotated pages (/Rotate 90, 180, 270) reads as on an upright one.

use reader_core::Document;

fn rotated_pdf(rotate: i32) -> Vec<u8> {
    let content = "BT /F1 18 Tf 72 700 Td (Page three) Tj ET BT /F1 12 Tf 72 680 Td (Rotated page) Tj ET";
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Rotate {rotate} /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>"),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let x = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
    for o in offs {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).bytes());
    out
}

#[test]
fn rotated_pages_keep_their_lines() {
    for rotate in [0, 90, 180, 270] {
        let doc = Document::from_bytes(rotated_pdf(rotate), None).unwrap();
        let text = doc.text_page(0).unwrap().text();
        assert_eq!(text.trim(), "Page three\nRotated page", "/Rotate {rotate}");
    }
}
