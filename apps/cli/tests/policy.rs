//! The save policy (docs/decisions.md): incremental updates where they are safe, rewrites where
//! data is removed (and the removed bytes really are gone), signatures kept, compaction.

mod common;

use common::*;
use std::path::Path;

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

fn mode(v: &serde_json::Value) -> (String, String) {
    let o = &v["outputs"][0];
    (o["mode"].as_str().unwrap_or("").to_string(), o["reason"].as_str().unwrap_or("").to_string())
}

/// Whether `needle` is anywhere in the file: raw bytes, or any stream decompressed.
fn anywhere(path: &Path, needle: &[u8]) -> bool {
    let raw = std::fs::read(path).unwrap();
    if raw.windows(needle.len()).any(|w| w == needle) {
        return true;
    }
    // Object streams and compressed content: scan every revision's objects the way a recovery
    // tool would (lopdf reads only the latest, so also scan raw Flate streams).
    let mut i = 0;
    while let Some(p) = raw[i..].windows(6).position(|w| w == b"stream") {
        let start = i + p + 6;
        let start = start + raw[start..].iter().take_while(|c| **c == b'\r' || **c == b'\n').count();
        if let Some(e) = raw[start..].windows(9).position(|w| w == b"endstream") {
            let mut out = Vec::new();
            if std::io::Read::read_to_end(&mut flate2::read::ZlibDecoder::new(&raw[start..start + e]), &mut out).is_ok() && out.windows(needle.len()).any(|w| w == needle) {
                return true;
            }
            i = start + e;
        } else {
            break;
        }
    }
    false
}

#[test]
fn incremental_where_safe() {
    let d = tmp("pol-inc");
    let f = fixture(&d);
    let before = std::fs::metadata(&f).unwrap().len();
    let v = json(&["metadata", "set", s(&f), "--title", "Changed", "--in-place"]);
    let (m, _) = mode(&v);
    assert_eq!(m, "incremental");
    let after = std::fs::metadata(&f).unwrap().len();
    assert!(after > before && after - before < 2000, "{before} -> {after}");
    // The original bytes are untouched: the update is appended.
    assert_eq!(json(&["metadata", "get", s(&f)])["title"], "Changed");
    let v = json(&["rotate", s(&f), "-p", "2", "--in-place"]);
    assert_eq!(mode(&v).0, "incremental");
    assert_eq!(json(&["info", s(&f), "--no-analysis"])["pages"][1]["rotation"], 90);
    // A new file is written compactly unless asked otherwise.
    let out = d.join("o.pdf");
    assert_eq!(mode(&json(&["rotate", s(&f), "-o", s(&out)])).0, "rewrite");
    assert_eq!(mode(&json(&["rotate", s(&f), "-o", s(&out), "--incremental"])).0, "incremental");
    assert_eq!(mode(&json(&["rotate", s(&f), "--in-place", "--rewrite"])).0, "rewrite");
}

#[test]
fn removing_data_always_rewrites() {
    let d = tmp("pol-rm");
    let f = fixture(&d);
    // Metadata removed: rewrite, and the old value is nowhere in the file.
    assert!(anywhere(&f, b"Tests"));
    let v = json(&["metadata", "set", s(&f), "--unset", "author", "--in-place"]);
    let (m, why) = mode(&v);
    assert_eq!(m, "rewrite");
    assert!(why.contains("removing metadata"), "{why}");
    assert!(!anywhere(&f, b"Tests"));
    // Redaction: rewrite, even when an update is asked for, and the text is gone.
    let g = fixture(&tmp("pol-rm2"));
    let o = run(&["redact", s(&g), "--text", "123-45-6789", "--in-place", "--incremental", "--json"]);
    assert_ne!(o.status.code(), Some(0), "redact must refuse to append");
    assert!(anywhere(&g, b"123-45-6789"));
    let v = json(&["redact", s(&g), "--text", "123-45-6789", "--in-place"]);
    assert_eq!(mode(&v).0, "rewrite");
    for part in [b"123-45-6789".as_slice(), b"6789", b"45-"] {
        assert!(!anywhere(&g, part), "{:?} survived", String::from_utf8_lossy(part));
    }
    // Encrypting and decrypting rewrite too.
    let e = d.join("e.pdf");
    assert_ne!(run(&["encrypt", s(&g), "--user-password", "x", "-o", s(&e), "--incremental"]).status.code(), Some(0), "encrypt --incremental must fail");
    assert_eq!(mode(&json(&["encrypt", s(&g), "--user-password", "x", "-o", s(&e)])).0, "rewrite");
}

#[test]
fn signed_documents_stay_incremental() {
    let d = tmp("pol-sig");
    let f = signed_fixture(&d);
    let v = json(&["rotate", s(&f), "-p", "1", "--in-place"]);
    assert_eq!(mode(&v).0, "incremental");
    assert_eq!(v["outputs"][0]["signatures"], 1);
    // Even a new file keeps the signed bytes and appends.
    let out = d.join("o.pdf");
    let v = json(&["metadata", "set", s(&f), "--title", "T", "-o", s(&out)]);
    assert_eq!(mode(&v).0, "incremental");
    // Removing data rewrites anyway, with a warning that the signature breaks.
    let v = json(&["redact", s(&f), "--text", "Hello", "-o", s(&d.join("r.pdf"))]);
    assert_eq!(mode(&v).0, "rewrite");
}

#[test]
fn compaction_after_many_updates() {
    let d = tmp("pol-compact");
    let f = fixture(&d);
    for i in 0..9 {
        let v = json(&["metadata", "set", s(&f), "--title", &format!("T{i}"), "--in-place"]);
        assert_eq!(mode(&v).0, "incremental", "update {i}");
    }
    // Ten sections now: the next save compacts.
    let v = json(&["metadata", "set", s(&f), "--title", "Final", "--in-place"]);
    let (m, why) = mode(&v);
    assert_eq!(m, "rewrite", "{why}");
    assert!(why.contains("update sections"), "{why}");
    assert_eq!(json(&["metadata", "get", s(&f)])["title"], "Final");
    // And a compacted file takes updates again.
    assert_eq!(mode(&json(&["metadata", "set", s(&f), "--title", "Again", "--in-place"])).0, "incremental");
}
