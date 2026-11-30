//! A phrase set wide for emphasis inside a line (the Grundgesetz's "G r u n d g e s e t z f ü r d i e",
//! its letters 0.2 em apart) reads as its words, its spaces drawn or not; single letters with spaces
//! drawn between them stay apart.

use reader_core::Document;

/// One page: "Grundgesetz für die" set with 2 points after every character (0.2 em), spaces too, as
/// the Grundgesetz is, between words set tight; the same with no space drawn anywhere, its words
/// 4.8 points further apart (as TeX sets it); and a line of single letters with their spaces drawn.
fn pdf() -> Vec<u8> {
    let content = "BT /F1 10 Tf 72 700 Td (das beschlossene ) Tj 2 Tc (Grundgesetz f\\374r die) Tj 0 Tc ( Bundesrepublik in der Woche) Tj ET\nBT /F1 10 Tf 72 680 Td [(das) -285 (beschlossene) -285] TJ 2 Tc [(Grundgesetz) -480 (f\\374r) -480 (die)] TJ 0 Tc [-285 (Bundesrepublik) -285 (in) -285 (der) -285 (Woche)] TJ ET\nBT /F1 10 Tf 72 660 Td (Punkte A B C D) Tj ET\n";
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 612 792] >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >> >> >> >>".to_string(),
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
fn a_word_set_wide_reads_as_its_words() {
    let doc = Document::from_bytes(pdf(), None).unwrap();
    let text = doc.text_page(0).unwrap().text();
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let phrase = "das beschlossene Grundgesetz für die Bundesrepublik in der Woche";
    assert_eq!(lines, [phrase, phrase, "Punkte A B C D"], "{text:?}");
}
