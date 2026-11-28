//! Annotations and form fields without appearance streams (`/AP`) are drawn from their data, as
//! PDFium and pdf.js draw them (vendored hayro-interpret, `interpret/appearance.rs`).

use reader_core::{CancelToken, Document, RenderRequest};

/// A 300 × 300 page with a red square, a yellow highlight, blue ink, a text field showing
/// "Hello" in blue and a checked box, none with an appearance.
fn annotated() -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [8 0 R 9 0 R] /DR << /Font << /Helv 10 0 R >> >> /DA (/Helv 0 Tf 0 g) >> >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Annots [4 0 R 5 0 R 6 0 R 8 0 R 9 0 R] >>".to_string(),
        "<< /Type /Annot /Subtype /Square /Rect [20 220 100 280] /C [1 0 0] /BS << /W 4 >> >>".to_string(),
        "<< /Type /Annot /Subtype /Highlight /Rect [150 240 280 260] /QuadPoints [150 260 280 260 150 240 280 240] /C [1 1 0] >>".to_string(),
        "<< /Type /Annot /Subtype /Ink /Rect [20 120 120 200] /InkList [[30 130 110 190]] /C [0 0 1] /BS << /W 6 >> >>".to_string(),
        "<< >>".to_string(),
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /V (Hello) /DA (/Helv 20 Tf 0 0 1 rg) /Rect [150 120 290 160] /F 4 >>".to_string(),
        "<< /Type /Annot /Subtype /Widget /FT /Btn /T (ok) /V /Yes /AS /Yes /Rect [150 40 190 80] /F 4 >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string(),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = vec![];
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f\r\n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF", objs.len() + 1).as_bytes());
    out
}

#[test]
fn drawn_from_their_data() {
    let doc = Document::from_bytes(annotated(), None).unwrap();
    let bm = doc.render(&RenderRequest::page(0, 1.0), &CancelToken::new()).unwrap();
    // Page space (y down): PDF y maps to 300 - y.
    let px = |x: u32, y: u32| -> [u8; 3] { bm.data[((y * bm.width + x) * 4) as usize..][..3].try_into().unwrap() };
    let count = |x0: u32, y0: u32, x1: u32, y1: u32, f: &dyn Fn([u8; 3]) -> bool| (x0..x1).flat_map(|x| (y0..y1).map(move |y| (x, y))).filter(|&(x, y)| f(px(x, y))).count();
    assert_eq!(px(20, 50), [255, 0, 0], "the square's left edge");
    assert_eq!(px(60, 50), [255, 255, 255], "the square is hollow");
    assert_eq!(px(215, 50), [255, 255, 0], "the highlight");
    assert_eq!(px(70, 140), [0, 0, 255], "the ink stroke's middle");
    let blue = count(150, 140, 290, 180, &|p| p[2] > 150 && p[0] < 100 && p[1] < 100);
    assert!(blue > 60, "the text field's value: {blue} blue pixels");
    let dark = count(150, 220, 190, 260, &|p| p[0] < 100 && p[1] < 100 && p[2] < 100);
    assert!(dark > 40, "the check mark: {dark} dark pixels");
}
