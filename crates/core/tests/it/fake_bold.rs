//! Fake bold drawn a letter at a time (each glyph again 0.05 em off, as Full Circle's titles) reads
//! once: "UUBBUUNNTTUU 2266..0044" in reading mode, search and copy. Real double letters stay.

use reader_core::Document;

/// One page: "BOOK 26.04" with each letter drawn twice, 0.55 pt left and up at 11 pt, a line of
/// real double letters drawn once, and a dashed rule whose last dash overlaps the one before.
fn pdf() -> Vec<u8> {
    let mut content = String::new();
    let mut x = 72.0;
    for c in "BOOK 26.04".chars() {
        for (dx, dy) in [(0.55, -0.55), (0.0, 0.0)] {
            content += &format!("BT /F1 11 Tf {} {} Td ({c}) Tj ET\n", x + dx, 720.0 + dy);
        }
        // Helvetica-Bold's advances.
        x += 11.0 * match c {
            'B' | 'K' => 0.722,
            'O' => 0.778,
            ' ' | '.' => 0.278,
            _ => 0.556,
        };
    }
    content += "BT /F1 11 Tf 72 690 Td (letter Aachen 2266) Tj ET\n";
    for x in [72.0, 75.7, 79.4, 80.0] {
        content += &format!("BT /F1 11 Tf {x} 660 Td (-) Tj ET\n");
    }
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 612 792] >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >> >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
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
fn fake_bold_drawn_a_letter_at_a_time_reads_once() {
    let doc = Document::from_bytes(pdf(), None).unwrap();
    let text = doc.text_page(0).unwrap().text();
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    assert_eq!(lines, ["BOOK 26.04", "letter Aachen 2266", "----"], "{text:?}");
}
