//! A file truncated by another program while it's open (the security audit's L-5): reading it
//! must fail like any damaged file, never kill the process with SIGBUS. Each run is a child
//! process, so a crash is seen rather than suffered.
#![cfg(unix)]

use reader_core::Document;
use std::process::Command;

/// A one-page PDF whose page content (some 300 KB of text) sits after everything an open reads.
fn pdf() -> Vec<u8> {
    let content: String = (0..6000).map(|i| format!("BT /F1 9 Tf 20 {} Td (line {i} of a long page) Tj ET\n", 20 + i % 700)).collect();
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 5 0 R /Resources << /Font << /F1 4 0 R >> >> >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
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
fn a_file_truncated_while_open_fails_cleanly() {
    if let Ok(path) = std::env::var("READER_TRUNCATE_CHILD") {
        let doc = Document::open(&path).unwrap();
        std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(1024).unwrap();
        let _ = doc.text_page(0);
        return;
    }
    let dir = std::env::temp_dir().join(format!("reader-truncate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("doc.pdf");
    std::fs::write(&path, pdf()).unwrap();
    let name = match module_path!().split_once("::") {
        Some((_, m)) => format!("{m}::a_file_truncated_while_open_fails_cleanly"),
        None => "a_file_truncated_while_open_fails_cleanly".into(),
    };
    let out = Command::new(std::env::current_exe().unwrap()).args([name.as_str(), "--exact", "--nocapture", "--test-threads=1"]).env("READER_TRUNCATE_CHILD", &path).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.code().is_some(), "the process died of a signal: {:?}\n{}", out.status, String::from_utf8_lossy(&out.stderr));
}
