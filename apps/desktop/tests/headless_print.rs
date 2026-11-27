//! Print… in a headless run (`--snap`, scripts) returns at once and says why: the system's print
//! dialog, which nobody can answer there, never shows. (It used to wait some 1,000 s on macOS for
//! a reply that never came, then report "printed: false".)

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A one-page PDF with a line of text.
fn pdf() -> Vec<u8> {
    let content = "BT /F1 24 Tf 72 720 Td (Print me) Tj ET";
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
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
fn headless_print_returns_at_once() {
    let dir = std::env::temp_dir().join(format!("reader-headless-print-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let doc = dir.join("doc.pdf");
    std::fs::write(&doc, pdf()).unwrap();
    let script = dir.join("print.json");
    std::fs::write(&script, r#"[{"t": 0.3, "type": "key", "name": "p", "cmd": true}]"#).unwrap();
    // The log goes to a file: a pipe nobody reads while waiting could fill and stall the app.
    let log = dir.join("app.log");
    let t0 = Instant::now();
    let mut app = Command::new(env!("CARGO_BIN_EXE_reader-desktop"))
        .arg("--script")
        .arg(&script)
        .arg("--snap")
        .arg(dir.join("snap.png"))
        .args(["--at", "1.5"])
        .arg(&doc)
        .env("READER_TRACE", "1")
        .env("RUNE_DIRS_ROOT", dir.join("dirs"))
        .env_remove("READER_PRINT_TO")
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(&log).unwrap())
        .spawn()
        .unwrap();
    while app.try_wait().unwrap().is_none() {
        if t0.elapsed() > Duration::from_secs(60) {
            let _ = app.kill();
            let _ = app.wait();
            panic!("Print… held a headless run for a minute:\n{}", std::fs::read_to_string(&log).unwrap_or_default());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let took = t0.elapsed();
    let out = std::fs::read_to_string(&log).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.contains("print asked"), "⌘P reached Print…:\n{out}");
    assert!(out.contains("print skipped: A headless run doesn't print"), "{out}");
    assert!(!out.contains("print dialog opening"), "{out}");
    assert!(took < Duration::from_secs(30), "the run took {took:?}");
}
