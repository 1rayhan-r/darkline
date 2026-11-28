//! `scan` end to end against the fake eSCL scanner on 127.0.0.1, over real HTTP (the eSCL
//! backend's own device id, so no discovery): a feeder of two sheets into a new PDF.

#[path = "../../../../crates/scan/dev/escl_fake.rs"]
#[allow(dead_code)]
mod escl_fake;

use crate::common::{bin, tmp};
use std::process::Command;

#[test]
fn scan_into_a_new_pdf() {
    let fake = escl_fake::Fake::start(escl_fake::Script { sheets: 2, reports_feeder: true, ..Default::default() });
    let root = tmp("scan-escl");
    let out = root.join("scanned.pdf");
    let device = format!("escl:{}", fake.url);
    // The fake's drawn pages are mostly white: kept, not dropped as blank.
    let o = Command::new(bin()).args(["scan", &device, "--source", "feeder", "--dpi", "100", "--no-ocr", "--keep-blank", "-o", out.to_str().unwrap(), "--json"]).env("RUNE_DIRS_ROOT", &root).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let events: Vec<serde_json::Value> = String::from_utf8_lossy(&o.stdout).lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(events.iter().filter(|e| e["event"] == "page").count(), 2, "{events:?}");
    let o = Command::new(bin()).args(["info", out.to_str().unwrap(), "--json"]).output().unwrap();
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&o.stdout).unwrap()["page_count"], 2);
}
