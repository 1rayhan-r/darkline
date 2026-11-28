//! `scan` against the fake scanner (`READER_SCAN_FAKE`), each test's state in its own folder
//! (`RUNE_DIRS_ROOT`): devices and status, a run into a new PDF, a session through a jam to its
//! finish, one session a scanner (the next finds it busy), an empty feeder, pages into an open
//! file, and MCP's session steps.

use crate::common::{bin, tmp};
use std::process::{Command, Output, Stdio};

/// The binary with a fake scanner scripted by `fake` and state under `root`.
fn scan(root: &std::path::Path, fake: &str, args: &[&str]) -> Output {
    Command::new(bin()).args(args).env("RUNE_DIRS_ROOT", root).env("READER_SCAN_FAKE", fake).output().unwrap()
}

fn events(o: &Output) -> Vec<serde_json::Value> {
    String::from_utf8_lossy(&o.stdout).lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).unwrap()).collect()
}

fn kinds(ev: &[serde_json::Value]) -> Vec<String> {
    ev.iter().map(|e| e["event"].as_str().unwrap_or("").to_string()).collect()
}

fn pages_of(path: &std::path::Path) -> u64 {
    let o = Command::new(bin()).args(["info", path.to_str().unwrap(), "--json"]).output().unwrap();
    serde_json::from_slice::<serde_json::Value>(&o.stdout).unwrap()["page_count"].as_u64().unwrap()
}

const DEV: &str = "fake:fake-scanner";

/// With text recognised (the default): whether this machine has an engine (else a no_text warning
/// and no text layer, the page counts still checked), and if so that the pages' "PAGE n" came
/// back as text events and is in the PDF's text. Only one test recognises text (OCR takes seconds);
/// reader-scan's pdf::a_new_document_of_scanned_pages_takes_their_text_layers covers a new
/// document's text layers without it.
fn recognised(ev: &[serde_json::Value], pdf: &std::path::Path, n: u32) -> bool {
    if ev.iter().any(|e| e["code"] == "no_text") {
        eprintln!("no OCR engine here: the text layer isn't checked");
        return false;
    }
    let texts: Vec<&str> = ev.iter().filter(|e| e["event"] == "text").filter_map(|e| e["text"].as_str()).collect();
    assert!(texts.iter().any(|t| t.contains("PAGE")), "no page's text was recognised: {texts:?}");
    let o = Command::new(bin()).args(["text", pdf.to_str().unwrap(), "-p", &n.to_string()]).output().unwrap();
    assert!(String::from_utf8_lossy(&o.stdout).contains("PAGE"), "page {n} of {} has no text layer", pdf.display());
    true
}

#[test]
fn devices_and_status() {
    let root = tmp("scan-devices");
    let o = scan(&root, "sheets=3", &["scan", "devices", "--timeout", "0.3", "--json"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["schema"], "reader.scan-devices/1");
    let d = v["devices"].as_array().unwrap().iter().find(|d| d["id"] == DEV).expect("the fake scanner");
    assert_eq!((d["two_sided"].as_bool(), d["paper_loaded"].as_bool()), (Some(true), Some(true)));
    assert_eq!(d["sources"], serde_json::json!(["glass", "feeder"]));
    let o = scan(&root, "sheets=0", &["scan", "status", DEV, "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!((v["state"].as_str(), v["feeder"].as_str()), (Some("idle"), Some("empty")));
}

#[test]
fn a_run_writes_a_pdf_with_an_event_a_page() {
    let root = tmp("scan-run");
    let out = root.join("run.pdf");
    let o = scan(&root, "sheets=2", &["scan", DEV, "--two-sided", "--dpi", "100", "--no-ocr", "-o", out.to_str().unwrap(), "--json"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let ev = events(&o);
    assert_eq!(kinds(&ev), ["started", "page", "page", "page", "page", "done"]);
    assert_eq!(ev[0]["schema"], "reader.scan-event/1");
    assert_eq!(ev.iter().filter(|e| e["event"] == "page").map(|e| e["side"].as_str().unwrap()).collect::<Vec<_>>(), ["front", "back", "front", "back"]);
    assert_eq!((ev[1]["class"].as_str(), ev[1]["encoding"].as_str()), (Some("bw"), Some("jbig2")));
    let done = ev.last().unwrap();
    assert_eq!((done["pages"].as_u64(), done["sheets"].as_u64(), done["complete"].as_bool()), (Some(4), Some(2), Some(true)));
    assert_eq!(pages_of(&out), 4);
}

#[test]
fn a_feeder_straight_to_a_new_pdf_with_its_text() {
    let root = tmp("scan-text-new");
    let out = root.join("new.pdf");
    let o = scan(&root, "sheets=2", &["scan", DEV, "--source", "feeder", "--dpi", "150", "--output", out.to_str().unwrap(), "--json"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let ev = events(&o);
    assert_eq!(ev.last().unwrap()["pages"].as_u64(), Some(2));
    assert_eq!(pages_of(&out), 2);
    recognised(&ev, &out, 2);
}

#[test]
fn a_feeder_into_an_open_file() {
    let root = tmp("scan-text-into");
    let f = root.join("open.pdf");
    assert!(scan(&root, "sheets=1", &["scan", DEV, "--no-ocr", "--dpi", "100", "-o", f.to_str().unwrap()]).status.success());
    let o = scan(&root, "sheets=2", &["scan", DEV, "--source", "feeder", "--dpi", "100", "--no-ocr", "--into", f.to_str().unwrap(), "--json"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(events(&o).last().unwrap()["pages"].as_u64(), Some(2));
    assert_eq!(pages_of(&f), 3);
}

#[test]
fn a_session_finishes_into_a_new_pdf() {
    let root = tmp("scan-text-session");
    let out = root.join("session-text.pdf");
    let o = scan(&root, "sheets=2", &["scan", DEV, "--source", "feeder", "--dpi", "100", "--no-ocr", "--session", "t1", "-o", out.to_str().unwrap(), "--json"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let o = scan(&root, "sheets=0", &["scan", "--session", "t1", "--finish", "--json"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(events(&o).last().unwrap()["pages"].as_u64(), Some(2));
    assert_eq!(pages_of(&out), 2);
}

#[test]
fn a_session_waits_through_a_jam_and_finishes_short_of_what_was_expected() {
    let root = tmp("scan-session");
    let out = root.join("session.pdf");
    let o = scan(&root, "sheets=5,jam=2", &["scan", DEV, "--dpi", "100", "--no-ocr", "--session", "s1", "-o", out.to_str().unwrap(), "--json"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let ev = events(&o);
    assert_eq!(kinds(&ev), ["started", "page", "page", "waiting"]);
    assert_eq!((ev[3]["reason"].as_str(), ev[3]["pages"].as_u64()), (Some("jam"), Some(2)));
    assert!(!out.exists(), "nothing is written before the finish");
    // Cleared and continued: the rest of the stack (this fake has one sheet left).
    let o = scan(&root, "sheets=1", &["scan", "--session", "s1", "--continue", "--json"]);
    assert_eq!(kinds(&events(&o)), ["started", "page"]);
    let o = scan(&root, "sheets=0", &["scan", "--session", "s1", "--finish", "--expect", "5", "--json"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let ev = events(&o);
    assert_eq!(kinds(&ev), ["warning", "done"]);
    assert_eq!(ev[0]["code"], "fewer_sheets");
    assert_eq!((ev[1]["pages"].as_u64(), ev[1]["complete"].as_bool()), (Some(3), Some(false)));
    assert_eq!(pages_of(&out), 3);
    // The session is gone.
    let o = scan(&root, "sheets=0", &["scan", "--session", "s1", "--finish", "--json"]);
    assert!(String::from_utf8_lossy(&o.stderr).contains("no_session"));
}

#[test]
fn a_scanner_is_one_sessions_until_it_finishes() {
    let root = tmp("scan-busy");
    let a = root.join("a.pdf");
    let o = scan(&root, "sheets=3,jam=1", &["scan", DEV, "--no-ocr", "--dpi", "100", "--session", "held", "-o", a.to_str().unwrap(), "--json"]);
    assert_eq!(kinds(&events(&o)).last().map(String::as_str), Some("waiting"));
    // Another run while the session holds it: busy, saying who has it.
    let b = root.join("b.pdf");
    let o = scan(&root, "sheets=3", &["scan", DEV, "--no-ocr", "-o", b.to_str().unwrap(), "--json"]);
    assert_eq!(o.status.code(), Some(7));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("scanner_busy") && err.contains("scan session held"), "{err}");
    let st: serde_json::Value = serde_json::from_slice(&scan(&root, "sheets=3", &["scan", "status", DEV, "--json"]).stdout).unwrap();
    assert_eq!(st["held_by"]["session"], "held");
    assert!(scan(&root, "sheets=0", &["scan", "--session", "held", "--finish", "--json"]).status.success());
    assert!(scan(&root, "sheets=3", &["scan", DEV, "--no-ocr", "--dpi", "100", "-o", b.to_str().unwrap(), "--json"]).status.success());
}

#[test]
fn an_empty_feeder_is_no_paper_and_writes_nothing() {
    let root = tmp("scan-empty");
    let out = root.join("empty.pdf");
    let o = scan(&root, "sheets=0,no-glass", &["scan", DEV, "-o", out.to_str().unwrap(), "--json"]);
    assert_eq!(o.status.code(), Some(7));
    assert!(String::from_utf8_lossy(&o.stderr).contains("\"no_paper\""));
    assert!(!out.exists());
}

#[test]
fn pages_go_into_an_open_file_after_a_page() {
    let root = tmp("scan-into");
    let f = root.join("into.pdf");
    assert!(scan(&root, "sheets=2", &["scan", DEV, "--no-ocr", "--dpi", "100", "-o", f.to_str().unwrap()]).status.success());
    let o = scan(&root, "sheets=0", &["scan", DEV, "--source", "glass", "--no-ocr", "--dpi", "100", "--into", f.to_str().unwrap(), "--after", "1", "--json"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(events(&o).last().unwrap()["into"], true);
    assert_eq!(pages_of(&f), 3);
}

#[test]
fn mcp_runs_a_session_in_steps() {
    use std::io::{BufRead, BufReader, Write};
    let root = tmp("scan-mcp");
    let out = root.join("mcp.pdf");
    // Its writes stay inside its roots: the test's folder.
    let mut p = Command::new(bin()).args(["mcp", "--root", root.to_str().unwrap()]).env("RUNE_DIRS_ROOT", &root).env("READER_SCAN_FAKE", "sheets=2").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut stdin = p.stdin.take().unwrap();
    let mut lines = BufReader::new(p.stdout.take().unwrap()).lines();
    let mut n = 0;
    let mut raw = |name: &str, args: serde_json::Value| -> serde_json::Value {
        n += 1;
        writeln!(stdin, "{}", serde_json::json!({"jsonrpc": "2.0", "id": n, "method": "tools/call", "params": {"name": name, "arguments": args}})).unwrap();
        loop {
            let r: serde_json::Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
            if r["id"] == n {
                return r["result"].clone();
            }
        }
    };
    // A file outside the server's roots is refused before anything scans.
    let outside = std::env::temp_dir().join(format!("reader-scan-outside-{}.pdf", std::process::id()));
    let r = raw("scan_start", serde_json::json!({"device": DEV, "output": outside.to_str().unwrap(), "no_ocr": true}));
    assert_eq!(r["isError"], true, "{r}");
    assert!(!outside.exists());
    let mut call = |name: &str, args: serde_json::Value| -> serde_json::Value {
        let r = raw(name, args);
        assert_eq!(r["isError"], false, "{name}: {r}");
        r["structuredContent"].clone()
    };
    let s = call("scan_start", serde_json::json!({"device": DEV, "output": out.to_str().unwrap(), "source": "feeder", "dpi": "100", "no_ocr": true}));
    let id = s["session"].as_str().unwrap().to_string();
    let mut got = Vec::new();
    loop {
        let w = call("scan_wait", serde_json::json!({"session": id, "timeout_s": 50}));
        got.extend(w["events"].as_array().unwrap().iter().map(|e| e["event"].as_str().unwrap().to_string()));
        if w["running"] == false {
            break;
        }
    }
    assert_eq!(got, ["started", "page", "page"]);
    let f = call("scan_finish", serde_json::json!({"session": id}));
    let done = f["events"].as_array().unwrap().last().unwrap().clone();
    assert_eq!((done["event"].as_str(), done["pages"].as_u64()), (Some("done"), Some(2)));
    drop(stdin);
    p.wait().unwrap();
    assert_eq!(pages_of(&out), 2);
}
