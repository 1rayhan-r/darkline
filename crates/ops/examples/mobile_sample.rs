//! The mobile apps' sample document (apps/sample/Sample.pdf, scripts/mobile-sample.sh): two A4 pages
//! in Helvetica (not embedded: every reader has it), a paragraph to highlight, then a small form
//! (two text fields, a check box, a signature field), written by our own writer.
//!   cargo run -p reader-ops --example mobile_sample -- OUT.pdf

use reader_ops::Bytes;
use reader_ops::edit::{self, CompressOptions, SaveMode, SaveOptions};
use std::sync::Arc;

/// A page's text: (font, size, x, y, words), one line each; the lines and boxes to draw after.
fn content(lines: &[(&str, f32, f32, f32, &str)], boxes: &[[f32; 4]]) -> String {
    let mut s = String::from("BT\n");
    for (font, size, x, y, t) in lines {
        let t = t.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)");
        s += &format!("/{font} {size} Tf 1 0 0 1 {x} {y} Tm ({t}) Tj\n");
    }
    s += "ET\n0.6 G 0.75 w\n";
    for b in boxes {
        s += &format!("{} {} {} {} re S\n", b[0], b[1], b[2] - b[0], b[3] - b[1]);
    }
    s
}

fn main() {
    let out = std::env::args().nth(1).expect("the output file");
    let body = 11.0;
    let first = content(
        &[
            ("F2", 20.0, 64.0, 760.0, "A sample to try"),
            ("F1", body, 64.0, 724.0, "Select a sentence in this paragraph, then choose Highlight. The words keep their"),
            ("F1", body, 64.0, 708.0, "colour once you save. Draw for ink and shapes; Add for notes and text boxes."),
            ("F1", body, 64.0, 680.0, "Search finds any word in the document."),
            ("F1", body, 64.0, 652.0, "Page 2 has a small form to fill in and sign."),
        ],
        &[],
    );
    let (name, date, check, sign) = ([64.0, 690.0, 380.0, 714.0], [64.0, 638.0, 220.0, 662.0], [64.0, 600.0, 78.0, 614.0], [64.0, 500.0, 300.0, 560.0]);
    let second = content(
        &[
            ("F2", 20.0, 64.0, 760.0, "A small form"),
            ("F1", body, 64.0, 722.0, "Name"),
            ("F1", body, 64.0, 670.0, "Date"),
            ("F1", body, 86.0, 603.0, "Send me a copy"),
            ("F1", body, 64.0, 568.0, "Signature"),
        ],
        &[name, date, check, sign],
    );
    let rect = |r: [f32; 4]| format!("[{} {} {} {}]", r[0], r[1], r[2], r[3]);
    let stream = |s: &str| format!("<< /Length {} >>\nstream\n{s}endstream", s.len());
    let fonts = "/Font << /F1 9 0 R /F2 10 0 R >>";
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [11 0 R 12 0 R 13 0 R 14 0 R] /DA (/F1 0 Tf 0 g) /DR << /Font << /F1 9 0 R >> >> >> >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 595 842] >>".to_string(),
        format!("<< /Type /Page /Parent 2 0 R /Contents 5 0 R /Resources << {fonts} >> >>"),
        format!("<< /Type /Page /Parent 2 0 R /Contents 6 0 R /Resources << {fonts} >> /Annots [11 0 R 12 0 R 13 0 R 14 0 R] >>"),
        stream(&first),
        stream(&second),
        // The check box's two looks.
        stream("0 g 3 3 8 8 re f\n").replacen("<<", "<< /Type /XObject /Subtype /Form /BBox [0 0 14 14]", 1),
        stream("").replacen("<<", "<< /Type /XObject /Subtype /Form /BBox [0 0 14 14]", 1),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".to_string(),
        format!("<< /FT /Tx /T (name) /TU (Name) /Type /Annot /Subtype /Widget /F 4 /Rect {} /P 4 0 R /DA (/F1 12 Tf 0 g) >>", rect(name)),
        format!("<< /FT /Tx /T (date) /TU (Date) /Type /Annot /Subtype /Widget /F 4 /Rect {} /P 4 0 R /DA (/F1 12 Tf 0 g) >>", rect(date)),
        format!("<< /FT /Btn /T (copy) /TU (Send me a copy) /V /Off /AS /Off /Type /Annot /Subtype /Widget /F 4 /Rect {} /P 4 0 R /AP << /N << /Yes 7 0 R /Off 8 0 R >> >> >>", rect(check)),
        format!("<< /FT /Sig /T (signature) /TU (Signature) /Type /Annot /Subtype /Widget /F 4 /Rect {} /P 4 0 R >>", rect(sign)),
    ];
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let x = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f\r\n", objs.len() + 1).as_bytes());
    for o in offs {
        pdf.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
    }
    pdf.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    // Through our own editor and writer: rewritten whole, compressed, small objects packed.
    let doc = edit::open(Arc::new(Bytes::Owned(pdf)), None, None).expect("the sample reads back");
    let o = SaveOptions { mode: SaveMode::Rewrite, object_streams: Some(true), compress: Some(CompressOptions { dedupe: true, recompress: true, level: 9 }), new_file: true, ..Default::default() };
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes, &o).expect("the sample is written");
    std::fs::write(&out, &bytes).expect("the sample is saved");
    println!("{out}: {} bytes", bytes.len());
}
