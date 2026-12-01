//! End-to-end tests of every command against a fixture built in code (and the corpus, when
//! `corpus/` is there). Goldens live in tests/golden (UPDATE_GOLDEN=1 rewrites them).

use crate::common::*;
use std::path::Path;

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

fn text_of(file: &str) -> String {
    ok(&["text", file])
}

fn qpdf_check(file: &str) {
    qpdf_check_pw(file, None);
}

/// `qpdf --check`, with the password of an encrypted file.
fn qpdf_check_pw(file: &str, password: Option<&str>) {
    let qpdf = ["qpdf", "/opt/homebrew/bin/qpdf"].into_iter().map(String::from).chain(std::env::var("HOME").ok().map(|h| format!("{h}/.local/bin/qpdf"))).find(|q| std::process::Command::new(q).arg("--version").output().is_ok());
    if let Some(q) = qpdf {
        let mut args = vec!["--check".to_string(), file.to_string()];
        if let Some(pw) = password {
            args.insert(0, format!("--password={pw}"));
        }
        let o = std::process::Command::new(q).args(&args).output().unwrap();
        assert!(o.status.success(), "qpdf --check {file}: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    }
}

#[test]
fn inspect_facts() {
    let d = tmp("facts");
    let f = fixture(&d);
    let f = s(&f);
    let info = json(&["info", f]);
    assert_eq!(info["schema"], "reader.info/1");
    assert_eq!(info["page_count"], 3);
    assert_eq!(info["title"], "Fixture");
    assert_eq!((&info["structure"]["page_layout"], &info["structure"]["direction"]), (&serde_json::json!("TwoPageRight"), &serde_json::json!("R2L")));
    assert_eq!(info["structure"]["form_fields"], 1);
    assert_eq!(info["structure"]["attachments"], 1);
    assert_eq!(info["structure"]["links"], 2);
    assert_eq!(info["pages"][2]["rotation"], 90);
    assert_eq!(info["pages"][2]["width"], 792.0);
    let links = json(&["links", f]);
    let by_kind = |k: &str| links["links"].as_array().unwrap().iter().find(|l| l["kind"] == k).unwrap().clone();
    assert_eq!(by_kind("uri")["uri"], "https://example.com/");
    assert_eq!(by_kind("uri")["text"], "Hello World");
    assert_eq!(by_kind("goto")["dest"]["page"], 2);
    assert_eq!(by_kind("goto")["text"], "Go to page two");
    let ann = json(&["annotations", f, "--type", "highlight"]);
    assert_eq!(ann["annotations"][0]["contents"], "check this");
    assert_eq!(ann["annotations"][0]["author"], "Reviewer");
    assert!(ann["annotations"][0]["text"].as_str().unwrap().starts_with("Second line"));
    let forms = json(&["forms", f]);
    assert_eq!(forms["fields"][0]["name"], "name");
    assert_eq!(forms["fields"][0]["value"], "Ada");
    assert_eq!(forms["fields"][0]["widgets"][0]["page"], 2);
    // Extract the attachment.
    let out = d.join("att");
    let a = json(&["attachments", f, "--extract", s(&out)]);
    assert_eq!(a["extracted"][0]["bytes"], 3);
    assert_eq!(std::fs::read(out.join("hello.txt")).unwrap(), b"hi\n");
    assert_eq!(ok(&["attachments", f, "--index", "1", "--stdout"]), "hi\n");
}

#[test]
fn text_formats_and_search() {
    let d = tmp("text");
    let f = fixture(&d);
    let f = s(&f);
    let t = text_of(f);
    assert!(t.contains("Hello World") && t.contains("Page two") && t.contains('\x0c'));
    let md = ok(&["text", f, "--format", "markdown"]);
    assert!(md.contains("<!-- page 1 -->") && md.contains("# Hello World"), "{md}");
    let hocr = ok(&["text", f, "--format", "hocr", "-p", "1"]);
    assert!(hocr.contains("class=\"ocrx_word\"") && hocr.contains(">Hello</span>"));
    let lay = ok(&["text", f, "--layout", "-p", "1"]);
    assert!(lay.contains("Hello World"));
    let chars = json_lines(&["chars", f, "-p", "1"]);
    assert_eq!(chars[0]["chars"][0]["c"], "H");
    let hits = json(&["search", f, r"\d{3}-\d{2}-\d{4}", "--regex"]);
    assert_eq!(hits["hit_count"], 1);
    assert_eq!(hits["hits"][0]["text"], "123-45-6789");
    // grep: file:page:line, exit 1 on no match.
    let g = ok(&["grep", "-i", "page t", f]);
    assert!(g.lines().any(|l| l.ends_with(":2:1:Page two")), "{g}");
    assert_eq!(run(&["grep", "nothing-like-this", f]).status.code(), Some(1));
    // Determinism: same input, same bytes.
    assert_eq!(ok(&["text", f, "--json", "--detail", "words"]), ok(&["text", f, "--json", "--detail", "words"]));
    // Stdin.
    let o = run_stdin(&["info", "-", "--json", "--no-analysis"], &std::fs::read(f).unwrap());
    assert!(o.status.success());
}

#[test]
fn render_formats() {
    let d = tmp("render");
    let f = fixture(&d);
    let f = s(&f);
    let r = json(&["render", f, "-p", "1", "--scale", "1", "-o", s(&d.join("p{page}.png"))]);
    assert_eq!(r["outputs"][0]["width"], 612);
    assert_eq!(r["outputs"][0]["height"], 792);
    let png = std::fs::read(d.join("p1.png")).unwrap();
    assert!(png.starts_with(b"\x89PNG"));
    ok(&["render", f, "-p", "3", "--thumbnail", "100", "-o", s(&d.join("t.jpg"))]);
    assert!(std::fs::read(d.join("t.jpg")).unwrap().starts_with(&[0xFF, 0xD8]));
    let sheet = json(&["render", f, "--sheet", s(&d.join("sheet.png")), "--columns", "3", "--thumbnail", "64"]);
    assert_eq!(sheet["sheet"]["tiles"].as_array().unwrap().len(), 3);
    let o = run(&["render", f, "-p", "1", "--background", "transparent", "--scale", "0.5", "-o", "-"]);
    assert!(o.stdout.starts_with(b"\x89PNG"));
}

#[test]
fn stamp_annotations() {
    let d = tmp("stamp-annot");
    let f = fixture(&d);
    let f = s(&f);
    let (a, b, c) = (d.join("a.pdf"), d.join("b.pdf"), d.join("c.pdf"));
    // A standard stamp, its word and fields filled in.
    let r = json(&["stamp", f, "-o", s(&a), "--standard", "approved", "--name", "Ada", "--date", "1 Dec 2026", "--at", "300,300", "--pages", "1"]);
    assert_eq!(r["details"]["stamps"][0]["words"], "Approved, Ada · 1 Dec 2026");
    // Words of one's own, turned, on every page: each page's own number.
    ok(&["stamp", s(&a), "-o", s(&b), "--annotation", "--text", "Paid {date}\\nPage {page} of {pages}", "--border", "double", "--date", "2026-12-01", "--rotate", "15"]);
    let j = json(&["annotations", s(&b)]);
    let stamps: Vec<_> = j["annotations"].as_array().unwrap().iter().filter(|x| x["subtype"] == "Stamp").collect();
    assert_eq!(stamps.len(), 4, "one approved, one on each of three pages");
    assert_eq!(stamps[0]["raw"]["Name"], "/Approved");
    // Its words its subject, as Acrobat keeps a stamp's; no contents (Acrobat's note on it).
    assert!(stamps.iter().any(|x| x["subject"] == "Paid 2026-12-01, Page 3 of 3"));
    assert!(stamps.iter().all(|x| x["contents"].is_null()));
    assert!(stamps.iter().all(|x| x["appearance"] == true));
    // An image stamp, its own transparency kept.
    let png = d.join("seal.png");
    ok(&["render", f, "-p", "1", "--thumbnail", "60", "-o", s(&png)]);
    ok(&["stamp", s(&b), "-o", s(&c), "--image", s(&png), "--width", "80", "--pages", "2"]);
    qpdf_check(s(&c));
    // Refused: an unknown standard stamp, and a stamp off the page.
    assert!(!run(&["stamp", f, "-o", s(&d.join("x.pdf")), "--standard", "nope"]).status.success());
    assert!(!run(&["stamp", f, "-o", s(&d.join("x.pdf")), "--standard", "draft", "--at", "5000,5000"]).status.success());
}

#[test]
fn security_and_metadata() {
    let d = tmp("sec");
    let f = fixture(&d);
    let f = s(&f);
    let enc = d.join("enc.pdf");
    ok(&["encrypt", f, "--user-password-file", &password_file(&d, "pw"), "--owner-password-file", &password_file(&d, "own"), "--allow", "print", "-o", s(&enc)]);
    let o = run(&["info", s(&enc), "--json"]);
    assert_eq!(o.status.code(), Some(5));
    let err: serde_json::Value = serde_json::from_slice(&o.stderr).unwrap();
    assert_eq!(err["error"]["code"], "encrypted");
    assert!(err["error"]["hint"].is_string());
    let info = json(&["info", s(&enc), "--password-file", &password_file(&d, "pw")]);
    assert_eq!(info["structure"]["security"]["method"], "AES-256");
    assert_eq!(info["structure"]["security"]["permissions"]["copy"], false);
    assert_eq!(info["structure"]["security"]["permissions"]["print"], true);
    assert!(ok(&["text", s(&enc), "--password-file", &password_file(&d, "pw")]).contains("Hello World"));
    let dec = d.join("dec.pdf");
    ok(&["decrypt", s(&enc), "--password-file", &password_file(&d, "pw"), "-o", s(&dec)]);
    assert!(text_of(s(&dec)).contains("Hello World"));
    qpdf_check(s(&dec));
    let aes128 = d.join("enc128.pdf");
    ok(&["encrypt", f, "--user-password-file", &password_file(&d, "x"), "--method", "aes128", "-o", s(&aes128)]);
    assert_eq!(json(&["info", s(&aes128), "--password-file", &password_file(&d, "x")])["structure"]["security"]["method"], "AES-128");
    let meta = d.join("meta.pdf");
    ok(&["metadata", "set", f, "--title", "Neu Ü", "--set", "Company=ACME", "--unset", "author", "-o", s(&meta)]);
    let m = json(&["metadata", "get", s(&meta)]);
    assert_eq!(m["title"], "Neu Ü");
    assert_eq!(m["custom"]["Company"], "ACME");
    assert!(m["author"].is_null());
}

/// An encrypted document stays encrypted when redacted (the security review's H-4): the output
/// needs the same password, and its text is gone.
#[test]
fn redact_keeps_encryption() {
    let d = tmp("redact-enc");
    let f = fixture(&d);
    let enc = d.join("enc.pdf");
    ok(&["encrypt", s(&f), "--user-password-file", &password_file(&d, "pw"), "--owner-password-file", &password_file(&d, "own"), "-o", s(&enc)]);
    let out = d.join("red.pdf");
    ok(&["redact", s(&enc), "--password-file", &password_file(&d, "pw"), "--text", "Hello World", "-o", s(&out)]);
    let open = run(&["text", s(&out)]);
    assert!(!open.status.success(), "the redacted output opens without the password: {}", String::from_utf8_lossy(&open.stdout));
    let t = ok(&["text", s(&out), "--password-file", &password_file(&d, "pw")]);
    assert!(!t.contains("Hello World") && t.contains("Second line"), "{t}");
    qpdf_check_pw(s(&out), Some("pw"));
}

/// A page holding "SECRET" in every place a PDF keeps text or a picture of it: the page's text,
/// its thumbnail, an image's soft mask, a drawing, a form field and the XFA, marked content (its
/// properties inline and named) and the structure tree, a soft mask's group, a tiling pattern's
/// cell, a bookmark, the document's properties and XMP.
fn leak_fixture(path: &Path) {
    fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
        let mut v = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
        v.extend_from_slice(data);
        v.extend_from_slice(b"\nendstream");
        v
    }
    let content = b"/P << /MCID 0 /ActualText (SECRET) >> BDC BT /F1 20 Tf 20 150 Td (SECRET) Tj ET EMC BT /F1 20 Tf 20 50 Td (public) Tj ET 0 g 120 140 30 30 re f q 40 0 0 40 150 20 cm /Im1 Do Q q /GS1 gs 0 g 0 140 110 40 re f Q q /Pattern cs /P1 scn 0 140 110 40 re f Q /Span /MC1 BDC EMC";
    let alpha: Vec<u8> = (0..64).map(|i| if i % 8 == i / 8 { 255 } else { 0 }).collect();
    let objs: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R] /XFA 7 0 R >> /StructTreeRoot 8 0 R /MarkInfo << /Marked true >> /Outlines 10 0 R /Metadata 12 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> /XObject << /Im1 14 0 R >> /ExtGState << /GS1 17 0 R >> /Pattern << /P1 19 0 R >> /Properties << /MC1 << /ActualText (SECRET) >> >> >> /Annots [6 0 R] /Thumb 13 0 R /StructParents 0 >>".to_vec(),
        stream("", content),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /FT /Tx /T (name) /V (SECRET NAME) /Type /Annot /Subtype /Widget /Rect [18 140 105 172] /P 3 0 R >>".to_vec(),
        stream("", b"<xdp:xdp><xfa:datasets><data><name>SECRET NAME</name></data></xfa:datasets></xdp:xdp>"),
        b"<< /Type /StructTreeRoot /K [9 0 R] >>".to_vec(),
        b"<< /Type /StructElem /S /P /P 8 0 R /Pg 3 0 R /K 0 /ActualText (SECRET) /Alt (a SECRET picture) >>".to_vec(),
        b"<< /Type /Outlines /First 11 0 R /Last 11 0 R /Count 1 >>".to_vec(),
        b"<< /Title (The SECRET chapter) /Parent 10 0 R /Dest [3 0 R /Fit] >>".to_vec(),
        stream("/Type /Metadata /Subtype /XML", b"<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><dc:title>SECRET report</dc:title></x:xmpmeta>"),
        stream("/Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8", &[0, 255, 255, 0]),
        stream("/Type /XObject /Subtype /Image /Width 8 /Height 8 /ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask 15 0 R", &[255u8; 192]),
        stream("/Type /XObject /Subtype /Image /Width 8 /Height 8 /ColorSpace /DeviceGray /BitsPerComponent 8", &alpha),
        b"<< /Title (SECRET report) /Author (Someone) >>".to_vec(),
        b"<< /Type /ExtGState /SMask << /Type /Mask /S /Luminosity /G 18 0 R >> >>".to_vec(),
        stream("/Type /XObject /Subtype /Form /BBox [0 0 200 200] /Group << /S /Transparency /CS /DeviceGray >> /Resources << /Font << /F1 5 0 R >> >>", b"1 g BT /F1 20 Tf 20 150 Td (SECRET) Tj ET"),
        stream("/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 200 200] /XStep 200 /YStep 200 /Resources << /Font << /F1 5 0 R >> >>", b"0 g BT /F1 20 Tf 20 150 Td (SECRET) Tj ET"),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let x = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f\r\n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R /Info 16 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    std::fs::write(path, out).unwrap();
}

/// The file with every stream decompressed (qpdf --qdf), when qpdf is there.
fn qpdf_plain(file: &Path, password: Option<&str>) -> Option<Vec<u8>> {
    let q = ["qpdf", "/opt/homebrew/bin/qpdf"].into_iter().map(String::from).chain(std::env::var("HOME").ok().map(|h| format!("{h}/.local/bin/qpdf"))).find(|q| std::process::Command::new(q).arg("--version").output().is_ok())?;
    let out = file.with_extension("qdf.pdf");
    let mut args = vec!["--qdf".to_string(), "--object-streams=disable".into(), "--decrypt".into()];
    if let Some(pw) = password {
        args.push(format!("--password={pw}"));
    }
    args.extend([s(file).to_string(), s(&out).to_string()]);
    let o = std::process::Command::new(q).args(&args).output().unwrap();
    assert!(o.status.code().is_some_and(|c| c == 0 || c == 3), "qpdf --qdf: {}", String::from_utf8_lossy(&o.stderr));
    std::fs::read(out).ok()
}

/// Redacting "SECRET" (bookmarks and metadata included) leaves it nowhere: not in the text, not in
/// the file's bytes, not in any stream decompressed; no thumbnail, alternate text or XFA left;
/// qpdf finds the file sound; an encrypted file stays encrypted.
#[test]
fn redact_leaves_nothing_behind() {
    let d = tmp("redact-leaks");
    let f = d.join("leaks.pdf");
    leak_fixture(&f);
    assert!(text_of(s(&f)).contains("SECRET"));
    let enc = d.join("enc.pdf");
    ok(&["encrypt", s(&f), "--user-password-file", &password_file(&d, "pw"), "-o", s(&enc)]);
    for (input, pw) in [(&f, None), (&enc, Some("pw"))] {
        let pf = pw.map(|p| password_file(&d, p));
        let out = d.join(format!("red-{}.pdf", pw.is_some()));
        let mut args = vec!["redact", s(input), "--text", "SECRET", "--remove-hidden", "-o", s(&out)];
        if let Some(p) = &pf {
            args.extend(["--password-file", p.as_str()]);
        }
        let rep = json(&args);
        assert_eq!(rep["details"]["verification"]["verified"], true, "{rep}");
        let mut t = vec!["text", s(&out)];
        if let Some(p) = &pf {
            t.extend(["--password-file", p.as_str()]);
            assert!(!run(&["text", s(&out)]).status.success(), "the encrypted input came out decrypted");
        }
        let text = ok(&t);
        assert!(!text.contains("SECRET") && text.contains("public"), "{text}");
        let holds = |b: &[u8], n: &[u8]| b.windows(n.len()).any(|w| w == n);
        if pw.is_none() {
            assert!(!holds(&std::fs::read(&out).unwrap(), b"SECRET"), "the file's bytes hold SECRET");
        }
        if let Some(plain) = qpdf_plain(&out, pw) {
            for (what, needle) in [("SECRET", b"SECRET".as_slice()), ("a thumbnail", b"/Thumb"), ("alternate text", b"/ActualText"), ("alternate text", b"/Alt "), ("the XFA", b"/XFA")] {
                assert!(!holds(&plain, needle), "the decompressed file holds {what}");
            }
        }
        let mut fa = vec!["forms", s(&out)];
        if let Some(p) = &pf {
            fa.extend(["--password-file", p.as_str()]);
        }
        let forms = json(&fa);
        assert!(forms["fields"].as_array().is_none_or(|f| f.iter().all(|x| x["value"].is_null() || x["value"] == "")), "{forms}");
        qpdf_check_pw(s(&out), pw);
    }
}

#[test]
fn agent_surface() {
    let d = tmp("agent");
    let f = fixture(&d);
    let f = s(&f);
    let cmds = json(&["commands"]);
    let names: Vec<&str> = cmds["commands"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    for n in ["info", "text", "split", "merge", "redact", "batch", "mcp", "schema"] {
        assert!(names.contains(&n), "{n} missing");
    }
    // Every advertised output schema exists.
    for c in cmds["commands"].as_array().unwrap() {
        for o in c["outputs"].as_array().unwrap() {
            let sc = json(&["schema", o.as_str().unwrap()]);
            assert!(sc["type"].is_string() || sc["$schema"].is_string(), "{o}");
        }
    }
    let all = json(&["schema", "--all"]);
    assert!(all["reader.info/1"].is_object() && all["reader.error/1"].is_object());
    // Batch: in order, ids kept, a bad job doesn't stop the rest.
    // Written with serde_json, which escapes the path (a Windows path's backslashes aren't JSON).
    let jobs = [
        serde_json::json!({"id": "a", "args": ["info", f, "--no-analysis"]}),
        serde_json::json!(["text", f, "-p", "9"]),
        serde_json::json!({"id": 7, "command": "search", "args": [f, "page"]}),
    ]
    .iter()
    .map(|j| j.to_string() + "\n")
    .collect::<String>();
    let o = run_stdin(&["batch"], jobs.as_bytes());
    let lines: Vec<serde_json::Value> = String::from_utf8(o.stdout).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0]["id"], "a");
    assert_eq!(lines[0]["records"][0]["page_count"], 3);
    assert_eq!(lines[1]["exit"], 2);
    assert_eq!(lines[1]["error"]["error"]["code"], "page_out_of_range");
    assert_eq!(lines[2]["id"], 7);
    // "page" on pages 1 and 2, and both lines of the rotated page 3.
    assert_eq!(lines[2]["records"][0]["hit_count"], 4);
    // MCP: initialize, list tools, call one (with json, which agents pass and the command was
    // refused for, as given twice).
    // Then commands, a flag sent as "true", a dpi that isn't a number, an argument links hasn't, and
    // document's info.
    let msgs = format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n",
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        serde_json::json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"fonts","arguments":{"file":[f],"json":true}}}),
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"commands","arguments":{}}}"#,
        serde_json::json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"links","arguments":{"file":f,"no_text":"true"}}}),
        serde_json::json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"render","arguments":{"file":f,"dpi":"high"}}}),
        serde_json::json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"links","arguments":{"file":f,"path":f}}}),
        serde_json::json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"document","arguments":{"file":f,"op":"info"}}})
    );
    // Calls read and write only inside the server's root (security.rs has the rest).
    let o = run_stdin(&["mcp", "--root", s(&d)], msgs.as_bytes());
    let replies: Vec<serde_json::Value> = String::from_utf8(o.stdout).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let by_id = |id: i64| replies.iter().find(|r| r["id"] == id).unwrap().clone();
    assert_eq!(by_id(1)["result"]["protocolVersion"], "2025-06-18");
    let tools = by_id(2)["result"]["tools"].as_array().unwrap().clone();
    assert!(tools.iter().any(|t| t["name"] == "split" && t["inputSchema"]["properties"]["every"].is_object()));
    // Each name once: annotations and forms were listed both as commands and as document tools,
    // and a call by the name only ever reached the document tool.
    let mut names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    assert!(names.windows(2).all(|w| w[0] != w[1]), "a tool listed twice: {names:?}");
    // One name for the input file in every tool, and numbers typed as numbers: agents passed files
    // where file was asked, and a dpi of 110 was refused as not a string.
    assert!(tools.iter().all(|t| t["inputSchema"]["properties"].get("files").is_none()), "a tool names its input files");
    let render = tools.iter().find(|t| t["name"] == "render").unwrap();
    assert_eq!(render["inputSchema"]["properties"]["dpi"]["type"], "number");
    // One name a job: the commands content and document do as ops aren't tools of their own, nor
    // optimize (compress until it linearizes).
    for gone in ["runs", "edit-text", "images", "info", "outline", "attachments", "ocr", "optimize", "from-images"] {
        assert!(!names.contains(&gone), "{gone} listed");
    }
    assert_eq!(by_id(3)["result"]["isError"], false);
    assert_eq!(by_id(8)["result"]["structuredContent"]["pages"], 3);
    // commands lists the tools as served: the CLI's list named export's flags, and an agent called
    // the export tool with them.
    let index = by_id(4)["result"]["structuredContent"]["tools"].as_array().unwrap().clone();
    let export = index.iter().find(|t| t["name"] == "export").unwrap();
    assert!(export["args"]["op"].is_array() && export["args"]["file"].is_string(), "{export}");
    assert!(export["about"].as_str().unwrap().contains("Word"), "{export}");
    assert!(index.iter().all(|t| t["args"].get("files").is_none()));
    // "true" is a flag set, not one left out; a dpi of "high" is refused, saying what to send.
    assert_eq!(by_id(5)["result"]["isError"], false);
    let bad = by_id(6)["result"].clone();
    assert_eq!(bad["isError"], true);
    assert!(bad["content"][0]["text"].as_str().unwrap().contains("send dpi: 1.5"), "{bad}");
    let unknown = by_id(7)["result"].to_string();
    assert!(unknown.contains("has no argument `path`; it takes file"), "{unknown}");
}

/// A short line just under a heading stays in the text: reflow's check found "Sign" taken into
/// "Third Party Designee" (its letters are inside "Designee"), so it vanished from the flow and the
/// heading showed twice.
#[test]
fn a_short_line_under_a_heading_stays() {
    let d = tmp("flow-heading");
    let f = heading_page(&d, "BT /F2 14 Tf 72 700 Td (3 Third Party Designee) Tj ET\nBT /F1 9 Tf 72 689 Td (Sign) Tj ET\n", "", "", &[]);
    let flow = json(&["export", "--to", "json", s(&f)]);
    let texts: Vec<(String, String)> = flow["blocks"].as_array().unwrap().iter().map(|b| (b["kind"].as_str().unwrap_or("").to_string(), b["spans"].as_array().map(|s| s.iter().map(|s| s["text"].as_str().unwrap_or("")).collect::<String>()).unwrap_or_default())).collect();
    assert!(texts.iter().any(|(_, t)| t.trim() == "Sign"), "{texts:?}");
    assert_eq!(texts.iter().filter(|(_, t)| t.contains("Third Party Designee")).count(), 1, "{texts:?}");
}

/// A heading over two lines, the first with a drop cap, is one heading: its first line read
/// "BOperators in Type 4", matched no words of the title, and stayed as text above it (the PDF
/// Reference's appendices, in every export).
#[test]
fn a_drop_capped_heading_is_not_doubled() {
    let d = tmp("drop-cap");
    let f = heading_page(&d, "BT /F2 30 Tf 72 750 Td (Language Reference) Tj ET\nBT /F3 40 Tf 72 700 Td (B) Tj /F2 24 Tf (Operators in Type 4) Tj ET\nBT /F2 24 Tf 120 672 Td (Functions) Tj ET\n", "", "", &[]);
    for to in ["md", "txt"] {
        let out = ok(&["export", "--to", to, s(&f), "-o", "-"]);
        assert_eq!(out.matches("Operators in Type 4").count(), 1, "{out}");
        assert!(!out.contains("BOperators"), "{out}");
    }
}

/// A tagged heading set over four lines is one heading: it reached three lines below its top,
/// so the W-4's "Claim / Dependent / and Other / Credits" left "Credits" as text under it.
#[test]
fn a_tagged_heading_over_four_lines_is_not_doubled() {
    let d = tmp("tagged-heading");
    let mut head = String::from("/H1 << /MCID 0 >> BDC BT /F2 18 Tf 72 740 Td (Withholding Certificate) Tj ET EMC\n/H2 << /MCID 1 >> BDC\n");
    for (k, line) in ["Claim", "Dependent", "and Other", "Credits"].iter().enumerate() {
        head.push_str(&format!("BT /F2 10 Tf 36 {} Td ({line}) Tj ET\n", 700.0 - 11.5 * k as f32));
    }
    head.push_str("EMC\n");
    let tree = ["<< /Type /StructTreeRoot /K [9 0 R 10 0 R] /ParentTree 11 0 R >>", "<< /S /H1 /P 8 0 R /Pg 3 0 R /K 0 >>", "<< /S /H2 /P 8 0 R /Pg 3 0 R /K 1 >>", "<< /Nums [0 [9 0 R 10 0 R]] >>"];
    let f = heading_page(&d, &head, " /StructTreeRoot 8 0 R /MarkInfo << /Marked true >>", " /StructParents 0", &tree);
    for to in ["md", "txt"] {
        let out = ok(&["export", "--to", to, s(&f), "-o", "-"]);
        assert_eq!(out.matches("Credits").count(), 1, "{out}");
        assert!(out.contains("Claim Dependent and Other Credits"), "{out}");
    }
}

/// A tagged document's headings held in an object stream, as Acrobat writes them (NASA's slides):
/// every format has the tagged headings, Markdown's the flow's. Each element's chain up to the
/// root broke there (read through its child, the root in the child's object stream was taken for
/// a cycle), so reading mode and Word found none, while Markdown, from the tree walked whole, had
/// them.
#[test]
fn tagged_headings_in_an_object_stream_reach_every_format() {
    let d = tmp("tagged-objstm");
    let mut content = String::new();
    for (k, (mcid, title)) in [(0, "Mission Overview"), (2, "Crew Survival")].iter().enumerate() {
        let top = 720 - 200 * k as i32;
        content.push_str(&format!("/H2 << /MCID {mcid} >> BDC BT /F1 12 Tf 72 {top} Td ({title}) Tj ET EMC\n"));
        for l in 1..8 {
            content.push_str(&format!("BT /F1 12 Tf 72 {} Td (The lunar south pole is cold and dark, and rescue must reach a crew fast.) Tj ET\n", top - 18 * l));
        }
    }
    let plain = [
        "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 6 0 R /MarkInfo << /Marked true >> >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /StructParents 0 /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    // Objects 6-10 in object stream 11: the root, the document element, the parent tree, two H2s.
    let packed = [
        "<< /Type /StructTreeRoot /K 7 0 R /ParentTree 8 0 R >>",
        "<< /S /Document /P 6 0 R /K [9 0 R 10 0 R] >>",
        "<< /Nums [0 [9 0 R null 10 0 R null]] >>",
        "<< /S /H2 /P 7 0 R /Pg 3 0 R /K 0 >>",
        "<< /S /H2 /P 7 0 R /Pg 3 0 R /K 2 >>",
    ];
    let mut body = String::new();
    let mut header = String::new();
    for (i, o) in packed.iter().enumerate() {
        header.push_str(&format!("{} {} ", 6 + i, body.len()));
        body.push_str(o);
        body.push(' ');
    }
    let stm = format!("<< /Type /ObjStm /N {} /First {} /Length {} >>\nstream\n{header}{body}\nendstream", packed.len(), header.len(), header.len() + body.len());
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut at = Vec::new();
    for (i, o) in plain.iter().chain([&stm]).enumerate() {
        at.push(pdf.len());
        let n = if i < plain.len() { i + 1 } else { 11 };
        pdf.extend(format!("{n} 0 obj\n{o}\nendobj\n").as_bytes());
    }
    // A cross-reference stream (rows: type, offset or stream, index), unfiltered.
    let x = pdf.len();
    let mut rows: Vec<u8> = vec![0, 0, 0, 0, 0, 0xff, 0xff];
    let row = |t: u8, a: usize, b: u16| [vec![t], (a as u32).to_be_bytes().to_vec(), b.to_be_bytes().to_vec()].concat();
    for &o in &at[..plain.len()] {
        rows.extend(row(1, o, 0));
    }
    for i in 0..packed.len() {
        rows.extend(row(2, 11, i as u16));
    }
    rows.extend(row(1, at[plain.len()], 0));
    rows.extend(row(1, x, 0));
    pdf.extend(format!("12 0 obj\n<< /Type /XRef /Size 13 /W [1 4 2] /Root 1 0 R /Length {} >>\nstream\n", rows.len()).as_bytes());
    pdf.extend(&rows);
    pdf.extend(format!("\nendstream\nendobj\nstartxref\n{x}\n%%EOF\n").as_bytes());
    let f = d.join("tagged.pdf");
    std::fs::write(&f, pdf).unwrap();

    let md = ok(&["export", "--to", "md", s(&f), "-o", "-"]);
    let md_heads: Vec<&str> = md.lines().filter(|l| l.starts_with('#')).collect();
    assert_eq!(md_heads, ["## Mission Overview", "## Crew Survival"], "{md}");
    let flow = json(&["export", "--to", "json", s(&f)]);
    let flow_heads: Vec<String> = flow["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|b| b["kind"] == "heading")
        .map(|b| format!("{} {}", "#".repeat(b["level"].as_u64().unwrap() as usize), b["spans"].as_array().unwrap().iter().map(|s| s["text"].as_str().unwrap()).collect::<String>()))
        .collect();
    assert_eq!(flow_heads, md_heads, "{flow}");
}

/// A page exported alone has the headings the flow gives it: Markdown decided "tagged" from the
/// pages exported (none on page 2), so a large line there became a heading that the whole
/// document's export, reading mode and Word didn't have (the document's tags say what its headings
/// are).
#[test]
fn a_page_range_has_the_flows_headings() {
    let d = tmp("range-headings");
    let mut p1 = String::new();
    for (k, (mcid, t)) in [(0, "Getting Started"), (1, "Installing")].iter().enumerate() {
        let top = 720 - 300 * k as i32;
        p1.push_str(&format!("/H1 << /MCID {mcid} >> BDC BT /F1 18 Tf 72 {top} Td ({t}) Tj ET EMC\n"));
        for l in 1..10 {
            p1.push_str(&format!("BT /F1 10 Tf 72 {} Td (Body text on the first page, set as every page's text is set here.) Tj ET\n", top - 14 * l));
        }
    }
    let mut p2 = String::from("BT /F1 20 Tf 72 720 Td (A Pull Quote Set Large) Tj ET\n");
    for l in 1..20 {
        p2.push_str(&format!("BT /F1 10 Tf 72 {} Td (Body text on the second page, set as every page's text is set here.) Tj ET\n", 700 - 14 * l));
    }
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 8 0 R /MarkInfo << /Marked true >> >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 5 0 R /StructParents 0 /Resources << /Font << /F1 7 0 R >> >> >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R /Resources << /Font << /F1 7 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{p1}\nendstream", p1.len()),
        format!("<< /Length {} >>\nstream\n{p2}\nendstream", p2.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        "<< /Type /StructTreeRoot /K [9 0 R 10 0 R] /ParentTree 11 0 R >>".to_string(),
        "<< /S /H1 /P 8 0 R /Pg 3 0 R /K 0 >>".to_string(),
        "<< /S /H1 /P 8 0 R /Pg 3 0 R /K 1 >>".to_string(),
        "<< /Nums [0 [9 0 R 10 0 R]] >>".to_string(),
    ];
    let f = write_pdf(&d, &objs);
    let heads = |args: &[&str]| -> Vec<String> {
        let flow = json(args);
        flow["blocks"].as_array().unwrap().iter().filter(|b| b["kind"] == "heading" || b["kind"] == "title").map(|b| b["spans"].as_array().unwrap().iter().map(|s| s["text"].as_str().unwrap()).collect()).collect()
    };
    let md = ok(&["export", "--to", "md", "-p", "2", s(&f), "-o", "-"]);
    let md_heads: Vec<String> = md.lines().filter(|l| l.starts_with('#')).map(|l| l.trim_start_matches('#').trim().to_string()).collect();
    assert_eq!(md_heads, heads(&["export", "--to", "json", "-p", "2", s(&f)]), "{md}");
    assert!(md.contains("A Pull Quote Set Large") && md_heads.is_empty(), "{md}");
}

/// The running head beside a section's (repeated) is left out, as that one: the PDF Reference's
/// "Lexical Conventions", set only on page 49, was glued to the paragraph carried over to it.
#[test]
fn a_running_head_beside_a_repeated_one_is_left_out() {
    let d = tmp("running-head");
    let pages: Vec<String> = (0..4)
        .map(|p| {
            let mut c = String::from("BT /F1 8 Tf 72 750 Td (SECTION 3.1) Tj ET\n");
            if p == 3 {
                c.push_str("BT /F1 8 Tf 400 750 Td (Lexical Conventions) Tj ET\n");
            }
            for k in 0..12 {
                c.push_str(&format!("BT /F1 10 Tf 72 {} Td (Body text of page {p} runs on this line, as it does on every page here.) Tj ET\n", 700 - 14 * k));
            }
            c
        })
        .collect();
    let f = pages_pdf(&d, &pages);
    for to in ["md", "txt"] {
        let out = ok(&["export", "--to", to, s(&f), "-o", "-"]);
        assert!(!out.contains("Lexical Conventions"), "{out}");
        assert_eq!(out.matches("Body text of page 3").count(), 12, "{out}");
    }
}

/// A table's caption inside its rules is the caption, not its first row: the PDF Reference's
/// "TABLE 3.1 White-space characters" was folded into the cells.
#[test]
fn a_caption_inside_a_tables_rules_is_its_caption() {
    let d = tmp("table-caption");
    let mut head = String::from("0.5 w 72 716 m 540 716 l S 72 680 m 540 680 l S 72 618 m 540 618 l S\nBT /F2 9 Tf 72 704 Td (TABLE 3.1 White-space characters) Tj ET\n");
    let rows = [["DECIMAL", "HEXADECIMAL", "OCTAL", "NAME"], ["0", "00", "000", "Null"], ["9", "09", "011", "Tab"], ["10", "0A", "012", "Line feed"], ["12", "0C", "014", "Form feed"]];
    for (r, row) in rows.iter().enumerate() {
        let y = if r == 0 { 686.0 } else { 668.0 - 12.0 * (r - 1) as f32 };
        for (c, cell) in row.iter().enumerate() {
            head.push_str(&format!("BT /F{} 9 Tf {} {y} Td ({cell}) Tj ET\n", if r == 0 { 2 } else { 1 }, 72 + 120 * c));
        }
    }
    let f = heading_page(&d, &head, "", "", &[]);
    let flow = json(&["export", "--to", "json", s(&f)]);
    let blocks = flow["blocks"].as_array().unwrap();
    let at = blocks.iter().position(|b| b["kind"] == "table").expect("a table");
    let cells = blocks[at].to_string();
    assert!(!cells.contains("White-space"), "{cells}");
    assert!(blocks[..at].iter().any(|b| b.to_string().contains("TABLE 3.1 White-space characters")), "{blocks:?}");
}

/// A caption over a table's header alone, the rows on the next page, is a caption, not the table's
/// first row; the header stays a table: the PDF Reference's TABLE 3.4 at the foot of page 62, and
/// 65 more.
#[test]
fn a_caption_over_a_header_alone_is_a_caption() {
    let d = tmp("caption-header");
    let head = "0.5 w 72 716 m 540 716 l S 72 680 m 540 680 l S\nBT /F2 9 Tf 200 704 Td (TABLE 3.4) Tj ET\nBT /F1 9 Tf 260 704 Td (Entries common to all stream dictionaries) Tj ET\nBT /F2 8 Tf 72 686 Td (KEY) Tj ET\nBT /F2 8 Tf 160 686 Td (TYPE) Tj ET\nBT /F2 8 Tf 260 686 Td (VALUE) Tj ET\n";
    let f = heading_page(&d, head, "", "", &[]);
    let flow = json(&["export", "--to", "json", s(&f)]);
    let blocks = flow["blocks"].as_array().unwrap();
    assert!(!blocks.iter().any(|b| b["kind"] == "table" && b.to_string().contains("TABLE 3.4")), "{blocks:?}");
    let caption = blocks.iter().find(|b| b["kind"] == "caption").map(|b| b["spans"].as_array().unwrap().iter().map(|s| s["text"].as_str().unwrap()).collect::<String>());
    assert_eq!(caption.as_deref(), Some("TABLE 3.4 Entries common to all stream dictionaries"), "{blocks:?}");
    assert!(blocks.iter().any(|b| b["kind"] == "table" && b["rows"] == serde_json::json!([["KEY", "TYPE", "VALUE"]])), "{blocks:?}");
}

/// A figure drawn rather than placed as an image, its labels words set vertically in rows, is a
/// figure: attention.pdf's Figures 3-5 (attention maps: lines between two rows of rotated words)
/// drew no image, so they had no region and their words were left out as vertical text. A lone
/// vertical line (an arXiv stamp) is still left out, and words without a drawing don't make one.
#[test]
fn rows_of_vertical_labels_on_a_drawing_are_a_figure() {
    let d = tmp("drawn-figure");
    let words = ["It", "is", "in", "this", "spirit", "that", "majority", "governments"];
    let page = |strokes: bool| {
        let mut c = String::new();
        for (k, w) in words.iter().enumerate() {
            let x = 120 + 20 * k;
            c.push_str(&format!("BT /F1 9 Tf 0 -1 1 0 {x} 700 Tm ({w}) Tj ET\nBT /F1 9 Tf 0 -1 1 0 {x} 610 Tm ({w}) Tj ET\n"));
            if strokes {
                c.push_str(&format!("0.5 w {} 640 m {} 615 l S\n", x + 3, 120 + 20 * ((k + 3) % 8) + 3));
            }
        }
        c.push_str("BT /F1 9 Tf 0 1 -1 0 30 300 Tm (arXiv:1706.03762v7 [cs.CL] 2 Aug 2023) Tj ET\n");
        c.push_str("BT /F1 9 Tf 72 520 Td (Figure 3: Attention from one word to the others in the sentence.) Tj ET\n");
        for k in 0..6 {
            c.push_str(&format!("BT /F1 10 Tf 72 {} Td (Body text of the paper runs on this line, a sentence or two of it.) Tj ET\n", 480 - 14 * k));
        }
        c
    };
    let drawn = pages_pdf(&d, &[page(true)]);
    let flow = json(&["export", "--to", "json", s(&drawn)]);
    let blocks = flow["blocks"].as_array().unwrap();
    let figures: Vec<&serde_json::Value> = blocks.iter().filter(|b| b["kind"] == "figure").collect();
    assert_eq!(figures.len(), 1, "{blocks:?}");
    assert!(figures[0]["alt"].as_str().unwrap().starts_with("Figure 3: Attention"), "{blocks:?}");
    let text = |b: &serde_json::Value| b["spans"].as_array().map(|s| s.iter().map(|s| s["text"].as_str().unwrap_or("")).collect::<String>()).unwrap_or_default();
    assert!(!blocks.iter().any(|b| text(b).contains("spirit")), "the labels are the figure's: {blocks:?}");
    assert!(!blocks.iter().any(|b| text(b).contains("arXiv")), "a lone vertical line is left out: {blocks:?}");
    assert!(blocks.iter().any(|b| b["kind"] == "caption" && text(b).starts_with("Figure 3:")), "{blocks:?}");
    let plain = pages_pdf(&tmp("drawn-figure-words"), &[page(false)]);
    let flow = json(&["export", "--to", "json", s(&plain)]);
    assert!(!flow["blocks"].as_array().unwrap().iter().any(|b| b["kind"] == "figure"), "no drawing, no figure: {flow}");
}

/// A drawing of marks between two rules, its caption under it inside them, is a figure and the
/// caption a caption: the PDF Reference's FIGURE 6.2 (a halftone cell's asterisks, read as an
/// 11-row hybrid table) and FIGURE 6.3 (its caption read as the table's last row). A real table
/// with a few asterisks among its words stays a table, beside a figure's caption too.
#[test]
fn a_drawing_of_marks_between_rules_is_a_figure() {
    let d = tmp("marks-figure");
    let rules = |top: i32, bottom: i32| format!("0.5 w 72 {top} m 540 {top} l S 72 {bottom} m 540 {bottom} l S\n");
    let mut c = rules(716, 560);
    for (r, cols) in [(0, 3..5), (1, 2..6), (2, 1..7), (3, 0..8), (4, 1..7), (5, 2..6)] {
        for k in cols {
            c.push_str(&format!("BT /F1 9 Tf {} {} Td (*) Tj ET\n", 220 + 18 * k, 700 - 14 * r));
        }
    }
    c.push_str("BT /F2 9 Tf 200 572 Td (FIGURE 6.3) Tj ET\nBT /F1 9 Tf 260 572 Td (Angled halftone cell divided into two squares) Tj ET\n");
    for k in 0..6 {
        c.push_str(&format!("BT /F1 10 Tf 72 {} Td (Body text of the book runs on this line, a sentence or two of it.) Tj ET\n", 520 - 14 * k));
    }
    let f = pages_pdf(&d, &[c]);
    let flow = json(&["export", "--to", "json", s(&f)]);
    let blocks = flow["blocks"].as_array().unwrap();
    let text = |b: &serde_json::Value| b["spans"].as_array().map(|s| s.iter().map(|s| s["text"].as_str().unwrap_or("")).collect::<String>()).unwrap_or_default();
    assert!(!blocks.iter().any(|b| b["kind"] == "table"), "{blocks:?}");
    let fig = blocks.iter().find(|b| b["kind"] == "figure").unwrap_or_else(|| panic!("no figure: {blocks:?}"));
    assert!(fig["alt"].as_str().unwrap().starts_with("FIGURE 6.3 Angled"), "{blocks:?}");
    assert!(blocks.iter().any(|b| b["kind"] == "caption" && text(b) == "FIGURE 6.3 Angled halftone cell divided into two squares"), "{blocks:?}");

    let mut c = rules(716, 620);
    c.push_str("BT /F2 8 Tf 72 704 Td (KEY) Tj ET\nBT /F2 8 Tf 200 704 Td (TYPE) Tj ET\nBT /F2 8 Tf 320 704 Td (VALUE) Tj ET\n");
    for (r, (k, t, v)) in [("Length", "integer", "*"), ("Filter", "name", "(Optional) The filter"), ("DecodeParms", "*", "(Optional) Its parameters"), ("F", "string", "*")].iter().enumerate() {
        let y = 688 - 14 * r as i32;
        c.push_str(&format!("BT /F1 8 Tf 72 {y} Td ({k}) Tj ET\nBT /F1 8 Tf 200 {y} Td ({t}) Tj ET\nBT /F1 8 Tf 320 {y} Td ({v}) Tj ET\n"));
    }
    c.push_str("BT /F2 9 Tf 200 606 Td (FIGURE 3.1) Tj ET\nBT /F1 9 Tf 260 606 Td (Entries in a stream dictionary) Tj ET\n");
    let f = pages_pdf(&tmp("marks-table"), &[c]);
    let flow = json(&["export", "--to", "json", s(&f)]);
    assert!(flow["blocks"].as_array().unwrap().iter().any(|b| b["kind"] == "table" && b.to_string().contains("DecodeParms")), "{flow}");
}

/// A few ruled cells of short labels, half of them empty, over a figure's caption with the
/// drawing's loose labels between, is a figure: ISO 32000's Figure 86 (a page's boxes and crop
/// marks, a 3x2 lattice "table"), and its alt is the caption past those labels. A small ruled
/// table with every cell filled stays a table, over a figure's caption too.
#[test]
fn a_few_ruled_cells_of_labels_over_a_figure_caption_are_a_figure() {
    let grid = |cells: [&str; 6], caption: &str| {
        let mut c = String::from("0.5 w\n");
        for y in [700, 660, 620, 580] {
            c.push_str(&format!("150 {y} m 450 {y} l S\n"));
        }
        for x in [150, 300, 450] {
            c.push_str(&format!("{x} 580 m {x} 700 l S\n"));
        }
        for (k, w) in cells.iter().enumerate() {
            if !w.is_empty() {
                c.push_str(&format!("BT /F1 9 Tf {} {} Td ({w}) Tj ET\n", 160 + 150 * (k % 2), 685 - 40 * (k / 2)));
            }
        }
        c.push_str("BT /F1 8 Tf 320 562 Td (Bleed box) Tj ET\nBT /F1 8 Tf 180 550 Td (Media box) Tj ET\n");
        c.push_str(&format!("BT /F2 9 Tf 220 520 Td ({caption}) Tj ET\n"));
        for k in 0..6 {
            c.push_str(&format!("BT /F1 10 Tf 72 {} Td (Body text of the standard runs on this line, a sentence or two of it.) Tj ET\n", 480 - 14 * k));
        }
        c
    };
    let f = pages_pdf(&tmp("labels-figure"), &[grid(["", "Headline", "", "Bleed: 10.75x8.25", "Printer marks", ""], "Figure 86. Page boundaries")]);
    let flow = json(&["export", "--to", "json", s(&f)]);
    let blocks = flow["blocks"].as_array().unwrap();
    let text = |b: &serde_json::Value| b["spans"].as_array().map(|s| s.iter().map(|s| s["text"].as_str().unwrap_or("")).collect::<String>()).unwrap_or_default();
    assert!(!blocks.iter().any(|b| b["kind"] == "table"), "{blocks:?}");
    let fig = blocks.iter().find(|b| b["kind"] == "figure").unwrap_or_else(|| panic!("no figure: {blocks:?}"));
    assert_eq!(fig["alt"], "Figure 86. Page boundaries", "{blocks:?}");
    assert!(blocks.iter().any(|b| b["kind"] == "para" && text(b) == "Media box"), "the loose labels stay text: {blocks:?}");

    let f = pages_pdf(&tmp("labels-table"), &[grid(["Box", "Meaning", "Media", "The page's paper", "Crop", "What shows"], "Figure 3. Boxes")]);
    let flow = json(&["export", "--to", "json", s(&f)]);
    assert!(flow["blocks"].as_array().unwrap().iter().any(|b| b["kind"] == "table" && b.to_string().contains("Meaning")), "{flow}");
}

/// "Figure 1. Text" is a caption, as "Figure 1: Text" is (Pro Git's), and "Figure 3 shows" is not.
#[test]
fn a_caption_numbered_with_a_full_stop_is_a_caption() {
    let d = tmp("figure-caption");
    let head = "BT /F1 9 Tf 72 700 Td (Figure 1. Local version control diagram) Tj ET\nBT /F1 9 Tf 72 640 Td (Figure 3 shows how the parts fit.) Tj ET\n";
    let f = heading_page(&d, head, "", "", &[]);
    let flow = json(&["export", "--to", "json", s(&f)]);
    let kind = |t: &str| flow["blocks"].as_array().unwrap().iter().find(|b| b.to_string().contains(t)).map(|b| b["kind"].as_str().unwrap().to_string());
    assert_eq!(kind("Local version control").as_deref(), Some("caption"), "{flow}");
    assert_eq!(kind("Figure 3 shows").as_deref(), Some("para"), "{flow}");
}

/// Footnote marks set together after a name are each a link to their note: attention.pdf's
/// "Gomez∗ †" was one superscript "∗ †", no note's mark, and stayed as text.
#[test]
fn marks_set_together_link_each_note() {
    let d = tmp("split-marks");
    let head = "BT /F2 10 Tf 72 700 Td (Aidan N. Gomez) Tj /F1 7 Tf 3 Ts (* \\262) Tj ET\nBT /F2 10 Tf 300 700 Td (Lukasz Kaiser) Tj /F1 7 Tf 3 Ts (*) Tj ET\n0.5 w 72 132 m 200 132 l S\nBT /F1 5.5 Tf 72 120 Td 3 Ts (*) Tj /F1 8 Tf 0 Ts ( Equal contribution.) Tj ET\nBT /F1 5.5 Tf 72 108 Td 3 Ts (\\262) Tj /F1 8 Tf 0 Ts ( Work performed while at Google Brain.) Tj ET\n";
    let f = heading_page(&d, head, "", "", &[]);
    let out = ok(&["export", "--to", "md", s(&f), "-o", "-"]);
    assert!(out.contains("Gomez**[^1] [^2]"), "{out}");
    assert!(out.contains("[^2]: Work performed while at Google Brain."), "{out}");
}

/// "Abstract" on a paper's first page is a heading: the cut that drops the title page's
/// candidates (names, affiliations) took it with them, and in two columns the other column's
/// line beside it made it a table cell (paper_gqa_2col.pdf).
#[test]
fn a_papers_abstract_is_a_heading() {
    let d = tmp("abstract");
    let mut c = String::from("BT /F2 17 Tf 160 720 Td (Attention Is All You Need) Tj ET\nBT /F2 10 Tf 220 680 Td (Ashish Vaswani, Noam Shazeer) Tj ET\nBT /F1 10 Tf 260 668 Td (Google Brain) Tj ET\nBT /F2 12 Tf 140 630 Td (Abstract) Tj ET\n");
    for k in 0..8 {
        c.push_str(&format!("BT /F1 10 Tf 72 {} Td (The dominant sequence models are complex.) Tj ET\n", 610 - 12 * k));
    }
    for k in 0..12 {
        c.push_str(&format!("BT /F1 10 Tf 330 {} Td (The second column starts beside it here.) Tj ET\n", 630 - 12 * k));
    }
    c.push_str("BT /F2 12 Tf 72 490 Td (1 Introduction) Tj ET\n");
    for k in 0..20 {
        c.push_str(&format!("BT /F1 10 Tf 72 {} Td (Recurrent neural networks have been firmly established as the state of the art.) Tj ET\n", 470 - 12 * k));
    }
    // Most headings numbered, so the title page's are cut.
    let mut more = String::new();
    for (k, head) in ["2 Background", "3 Model Architecture", "4 Why Self-Attention", "5 Training"].iter().enumerate() {
        let top = 740 - 170 * k as i32;
        more.push_str(&format!("BT /F2 12 Tf 72 {top} Td ({head}) Tj ET\n"));
        for j in 0..10 {
            more.push_str(&format!("BT /F1 10 Tf 72 {} Td (The encoder maps an input sequence of symbol representations to a sequence.) Tj ET\n", top - 20 - 12 * j));
        }
    }
    let f = pages_pdf(&d, &[c, more]);
    let out = ok(&["export", "--to", "md", s(&f), "-o", "-"]);
    assert!(out.lines().any(|l| l.starts_with('#') && l.ends_with(" Abstract")), "{out}");
    assert!(out.lines().any(|l| l.starts_with('#') && l.ends_with(" Introduction")), "{out}");
}

/// Two authors' addresses, one above the other with a name between them, aren't one code block:
/// attention.pdf's Gomez took Polosukhin's e-mail.
#[test]
fn addresses_with_a_name_between_stay_apart() {
    let d = tmp("addresses");
    let head = "BT /F2 10 Tf 200 720 Td (Aidan N. Gomez) Tj ET\nBT /F1 10 Tf 200 708 Td (University of Toronto) Tj ET\nBT /F4 9 Tf 200 696 Td (aidan@cs.toronto.edu) Tj ET\nBT /F2 10 Tf 200 676 Td (Illia Polosukhin) Tj ET\nBT /F4 9 Tf 200 664 Td (illia.polosukhin@gmail.com) Tj ET\n";
    let f = heading_page(&d, head, "", "", &[]);
    let out = ok(&["export", "--to", "md", s(&f), "-o", "-"]);
    let gomez = out.find("aidan@").unwrap();
    let name = out.find("Illia Polosukhin").unwrap();
    assert!(gomez < name && name < out.find("illia.polosukhin@").unwrap(), "{out}");
}

/// Code broken over a line at its own hyphen keeps it: the PostgreSQL manual's `--with-`
/// `systemd` read `--withsystemd`.
#[test]
fn code_broken_at_its_hyphen_keeps_it() {
    let d = tmp("code-hyphen");
    let head = "BT /F1 10 Tf 72 700 Td (To build with systemd support, configure the sources with ) Tj /F4 10 Tf (--with-) Tj ET\nBT /F4 10 Tf 72 688 Td (systemd) Tj /F1 10 Tf (, then build and install as before, as the rest describes.) Tj ET\n";
    let f = heading_page(&d, head, "", "", &[]);
    for to in ["md", "txt"] {
        let out = ok(&["export", "--to", to, s(&f), "-o", "-"]);
        assert!(out.contains("--with-systemd"), "{out}");
    }
}

/// A one-page PDF of `content` with F1 Helvetica, F4 Courier and F9 `name`, a Type0 font not
/// embedded (fixed pitch by its flags when `mono`) whose two-byte codes 1 on are `chars`, each
/// so many thousandths of an em wide; [`codes`] spells text in it.
fn unicode_font_page(d: &Path, content: &str, name: &str, mono: bool, chars: &[(char, u32)]) -> std::path::PathBuf {
    let widths: Vec<String> = chars.iter().map(|(_, w)| w.to_string()).collect();
    let map: Vec<String> = chars.iter().enumerate().map(|(k, (c, _))| format!("<{:04X}> <{:04X}>", k + 1, *c as u32)).collect();
    let cmap = format!("/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def /CMapName /Adobe-Identity-UCS def /CMapType 2 def 1 begincodespacerange <0000> <FFFF> endcodespacerange {} beginbfchar {} endbfchar endcmap CMapName currentdict /CMap defineresource pop end end", map.len(), map.join(" "));
    let objs = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R /F4 6 0 R /F9 7 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>".to_string(),
        format!("<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H /DescendantFonts [8 0 R] /ToUnicode 10 0 R >>"),
        format!("<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor 9 0 R /DW 1000 /W [1 [{}]] >>", widths.join(" ")),
        format!("<< /Type /FontDescriptor /FontName /{name} /Flags {} /FontBBox [0 -210 1000 900] /ItalicAngle 0 /Ascent 900 /Descent -210 /CapHeight 700 /StemV 80 >>", if mono { 33 } else { 32 }),
        format!("<< /Length {} >>\nstream\n{cmap}\nendstream", cmap.len()),
    ];
    write_pdf(d, &objs)
}

/// `text` in [`unicode_font_page`]'s F9 of `chars`, as a hex string.
fn codes(chars: &[(char, u32)], text: &str) -> String {
    let codes: Vec<String> = text.chars().map(|c| format!("{:04X}", chars.iter().position(|(k, _)| *k == c).expect("a character of the font") + 1)).collect();
    format!("<{}>", codes.join(""))
}

/// Blocks and spans the flow sets as code.
fn code_in(flow: &serde_json::Value) -> Vec<String> {
    let mut out = Vec::new();
    for b in flow["blocks"].as_array().unwrap() {
        if b["kind"] == "code" {
            out.push(b["lines"].to_string());
        }
        let items = b["items"].as_array().into_iter().flatten().flat_map(|i| i["spans"].as_array().unwrap());
        for s in b["spans"].as_array().into_iter().flatten().chain(items) {
            if s["code"] == true {
                out.push(s["text"].to_string());
            }
        }
    }
    out
}

/// Chinese in a font that says it's fixed pitch isn't code, nor its Latin letters when they're
/// as wide as they please: the Chinese UDHR's ArialUnicodeMS made its articles code blocks.
#[test]
fn chinese_in_a_font_flagged_fixed_pitch_is_not_code() {
    let d = tmp("cjk-mono");
    let han = "人人生而自由在尊严和权利上一律平等他们赋有理性和良心";
    let latin = "Adopted by the United Nations in 1948, with all its members";
    let mut chars: Vec<(char, u32)> = han.chars().map(|c| (c, 1000)).collect();
    for c in latin.chars() {
        if !chars.iter().any(|(k, _)| *k == c) {
            chars.push((c, match c { 'i' | 'l' | 't' | ' ' | ',' => 278, 'm' | 'w' | 'U' | 'N' => 833, '0'..='9' => 556, _ => 556 }));
        }
    }
    let content = format!("BT /F9 12 Tf 72 720 Td {} Tj ET\nBT /F9 12 Tf 72 700 Td {} Tj ET\nBT /F9 10 Tf 72 680 Td {} Tj ET\n", codes(&chars, han), codes(&chars, han), codes(&chars, latin));
    let f = unicode_font_page(&d, &content, "ArialUnicodeMS", true, &chars);
    let flow = json(&["export", "--to", "json", s(&f)]);
    assert!(flow.to_string().contains(han) && flow.to_string().contains("United Nations"), "{flow}");
    assert_eq!(code_in(&flow), Vec::<String>::new());
}

/// A scan's OCR layer, its words drawn invisibly in Courier over the image, reads as text, not
/// code: Harry Allen's scanned pages were 205 code blocks.
#[test]
fn an_ocr_layer_in_courier_is_not_code() {
    let d = tmp("ocr-courier");
    let mut head = String::from("q 540 0 0 720 36 36 cm BI /W 2 /H 2 /CS /G /BPC 8 /F /AHx ID 80FF80FF> EI Q\n");
    for (k, line) in ["SCENE III. Street or dark wood. Sign: Recruits Wanted.", "American flag. Stand, with rolls upon it. Captain", "Towne discovered, writing at the stand, as the squad"].iter().enumerate() {
        head.push_str(&format!("BT 3 Tr /F4 10 Tf 72 {} Td ({line}) Tj ET\n", 720 - 12 * k));
    }
    let f = heading_page(&d, &head, "", "", &[]);
    let flow = json(&["export", "--to", "json", s(&f)]);
    assert!(flow.to_string().contains("Recruits Wanted"), "{flow}");
    assert_eq!(code_in(&flow), Vec::<String>::new());
}

/// An Arabic run in an English line reads as written, a number in it left to right: the UN's
/// address read "يلاتلا ناونعلا" (its letters as they sit on the page).
#[test]
fn an_arabic_run_in_an_english_line_reads_as_written() {
    let d = tmp("rtl-run");
    let arabic = "العنوان التالي سنة 2015 مضت";
    let chars: Vec<(char, u32)> = arabic.chars().fold(Vec::new(), |mut v, c| {
        if !v.iter().any(|(k, _)| *k == c) {
            v.push((c, 500));
        }
        v
    });
    // On the page: the run's words right to left, its letters right to left, its digits left to right.
    let rev = |w: &str| w.chars().rev().collect::<String>();
    let visual = [rev("مضت"), "2015".into(), rev("سنة"), rev("التالي"), rev("العنوان")].join(" ");
    let content = format!("BT /F1 10 Tf 72 700 Td (Write to United Nations Publications at: ) Tj /F9 10 Tf {} Tj /F1 10 Tf ( in New York.) Tj ET\n", codes(&chars, &visual));
    let f = unicode_font_page(&d, &content, "ArialMT", false, &chars);
    let out = ok(&["export", "--to", "txt", s(&f), "-o", "-"]);
    assert!(out.contains("Publications at: العنوان التالي سنة 2015 مضت in New York."), "{out}");
    // A line all Arabic stays right to left.
    let content = format!("BT /F9 10 Tf 72 700 Td {} Tj ET\n", codes(&chars, &rev("العنوان التالي")));
    let f = unicode_font_page(&d, &content, "ArialMT", false, &chars);
    assert!(ok(&["export", "--to", "txt", s(&f), "-o", "-"]).contains("العنوان التالي"));
}

/// On an Arabic page, a line mostly English still reads right to left: udhr_ar's "العنوان التالي:"
/// at the right end of a line otherwise its address in English read after the address, and the
/// comma after "New York" (the address goes on in the next line) came before "United".
#[test]
fn an_english_run_on_an_arabic_page_reads_right_to_left() {
    let d = tmp("rtl-page");
    let arabic = "العنوان التالي سنة مضت";
    let chars: Vec<(char, u32)> = arabic.chars().fold(Vec::new(), |mut v, c| {
        if !v.iter().any(|(k, _)| *k == c) {
            v.push((c, 500));
        }
        v
    });
    // On the page, right to left: the whole of it reversed.
    let rev = |w: &str| w.chars().rev().collect::<String>();
    let content = format!(
        "BT /F9 10 Tf 72 720 Td {} Tj ET\nBT /F9 10 Tf 72 708 Td {} Tj ET\nBT /F1 10 Tf 72 696 Td (United Nations Publications, New York, :) Tj /F9 10 Tf {} Tj ET\n",
        codes(&chars, &rev("مضت سنة العنوان التالي")),
        codes(&chars, &rev("سنة العنوان التالي مضت")),
        codes(&chars, &rev(" العنوان التالي")),
    );
    let f = unicode_font_page(&d, &content, "ArialMT", false, &chars);
    let out = ok(&["export", "--to", "txt", s(&f), "-o", "-"]);
    assert!(out.contains("العنوان التالي: United Nations Publications, New York,"), "{out}");
}

/// Brackets in Arabic read the right way round however the PDF names their glyphs: by their shape
/// (Wikipedia's Cairo: the bracket drawn at the right of "مصر" is a ")", and read reversed it gave
/// "القاهرة )مصر("), or by what they mean (udhr_ar: it's the "(", already right).
#[test]
fn brackets_in_arabic_read_the_right_way_round() {
    let d = tmp("rtl-brackets");
    let logical = "القاهرة (مصر) مدينة";
    let chars: Vec<(char, u32)> = logical.chars().fold(Vec::new(), |mut v, c| {
        if !v.iter().any(|(k, _)| *k == c) {
            v.push((c, 500));
        }
        v
    });
    let drawn = logical.chars().rev().collect::<String>();
    let shapes: String = drawn.chars().map(|c| match c {
        '(' => ')',
        ')' => '(',
        c => c,
    }).collect();
    for (name, visual) in [("shapes", shapes), ("meanings", drawn)] {
        let content = format!("BT /F9 10 Tf 72 700 Td {} Tj ET\n", codes(&chars, &visual));
        let f = unicode_font_page(&d, &content, "ArialMT", false, &chars);
        let out = ok(&["export", "--to", "txt", s(&f), "-o", "-"]);
        assert!(out.contains(logical), "{name}: {out}");
    }
}

/// A sum in a line stays in it, its limits too: attention.pdf's footnote 4 (q · k = ∑ with dk over
/// i=1, then qiki) read as three lines, the ∑ (TeX's extension font hangs it from a baseline near
/// its top, 0.8 em above the line's) and dk one, i=1 and the rest of the line another.
#[test]
fn a_sum_and_its_limits_stay_in_their_line() {
    let d = tmp("sum-limits");
    let chars: Vec<(char, u32)> = "∑dki=1".chars().map(|c| (c, 500)).collect();
    // dk 1.5 pt up; i=1 2.5 pt down, kerned back under dk (its two glyphs, 6 pt).
    let content = format!(
        "BT /F1 9 Tf 72 700 Td (Then their dot product, q k = ) Tj /F9 9 Tf 7 Ts {} Tj /F9 6 Tf 1.5 Ts {} Tj -2.5 Ts [1000 {}] TJ /F1 9 Tf 0 Ts ( qiki, has mean 0 and variance dk.) Tj ET\n",
        codes(&chars, "∑"),
        codes(&chars, "dk"),
        codes(&chars, "i=1"),
    );
    let f = unicode_font_page(&d, &content, "CMEX10", false, &chars);
    let out = ok(&["export", "--to", "txt", s(&f), "-o", "-"]);
    let line = out.lines().find(|l| l.contains("dot product")).unwrap_or_default();
    assert!(line.contains("q k = ∑dk i=1 qiki, has mean 0"), "{out}");
}

/// A footnote set just under the page's text, which the text refers to, is a footnote, not more
/// of the text's paragraph: attention.pdf's footnote 4, 7.6 pt under the paragraph above it, read
/// as that paragraph's end.
#[test]
fn a_footnote_just_under_the_text_is_a_footnote() {
    let d = tmp("note-under");
    let mut content = String::new();
    // The text refers to it: "gradients" and a raised 4.
    for (k, t) in ["While for small values of d the two mechanisms perform similarly, additive attention", "outperforms dot product attention without scaling. We suspect the dot products grow", "large in magnitude, pushing the softmax function into regions with tiny gradients) Tj /F1 6 Tf 4 Ts (4) Tj /F1 10 Tf 0 Ts (.", "Instead of a single attention function, we project the queries and keys h times."].iter().enumerate() {
        content.push_str(&format!("BT /F1 10 Tf 72 {} Td ({t}) Tj ET\n", 160 - 12 * k));
    }
    content.push_str("BT /F1 6 Tf 3 Ts 72 108 Td (4) Tj /F1 9 Tf 0 Ts (To illustrate why the dot products get large, assume that the components are) Tj ET\n");
    content.push_str("BT /F1 9 Tf 72 97 Td (independent random variables with mean 0 and variance 1.) Tj ET\n");
    let f = pages_pdf(&d, &[content]);
    let flow: serde_json::Value = serde_json::from_str(&ok(&["export", "--to", "json", s(&f), "-o", "-"])).unwrap();
    let text = |b: &serde_json::Value| b["spans"].as_array().into_iter().flatten().map(|s| s["text"].as_str().unwrap_or("")).collect::<String>();
    let blocks = flow["blocks"].as_array().unwrap();
    let note = blocks.iter().find(|b| text(b).contains("To illustrate")).expect("the note");
    assert!(note["kind"] == "footnote" && !text(note).contains("tiny gradients"), "{flow}");
}

/// A word in capitals broken over a line is joined back like one in lower case: the Harry Allen
/// playbill's "MUSIC, SONGS, CHO-" "RUSES, SCENIC EFFECTS" read "CHO- RUSES".
#[test]
fn a_word_in_capitals_broken_over_a_line_is_joined() {
    let d = tmp("caps-hyphen");
    let content = "BT /F1 12 Tf 72 700 Td (WITH NEW AND ORIGINAL TABLEAUX, MUSIC, SONGS, CHO-) Tj ET\nBT /F1 12 Tf 72 686 Td (RUSES, SCENIC EFFECTS, AND SITUATIONS, NEVER BEFORE SEEN.) Tj ET\n".to_string();
    let f = pages_pdf(&d, &[content]);
    let out = ok(&["export", "--to", "md", s(&f), "-o", "-"]);
    assert!(out.contains("SONGS, CHORUSES, SCENIC"), "{out}");
}

/// A formula's stacked scripts stay in its line: attention.pdf's W with Q over i set Q and i
/// apart as lines of their own, and the rest of the formula as paragraphs.
#[test]
fn stacked_scripts_stay_in_their_line() {
    let d = tmp("scripts");
    // Q 4.5 pt up, i 2.8 pt down and kerned back under Q, as TeX sets W^Q_i.
    let w = |s: &str| format!("/F1 7 Tf 4.5 Ts [(Q)] TJ -2.8 Ts [850 (i)] TJ 0 Ts /F1 10 Tf ({s}) Tj");
    let head = format!("BT /F1 10 Tf 150 700 Td (where head = Attention\\(QW) Tj {} /F1 10 Tf (KW) Tj {} /F1 10 Tf (VW) Tj {} ET\n", w(", "), w(", "), w("\\)"));
    let f = heading_page(&d, &head, "", "", &[]);
    let out = ok(&["export", "--to", "txt", s(&f), "-o", "-"]);
    let line = out.lines().find(|l| l.contains("Attention(")).unwrap_or_default();
    assert!(line.contains("KW") && line.contains("VW") && line.ends_with(')'), "{out}");
    assert!(!out.lines().any(|l| l.trim() == "Q" || l.trim().starts_with("Q i")), "{out}");
}

/// Small type under a heading set beside it keeps its own lines: the 1040's 8-point question
/// beside its 10-point "Digital Assets", its lines eight points apart, ran together letter by letter.
#[test]
fn small_type_beside_a_heading_keeps_its_lines() {
    let d = tmp("beside-heading");
    let head = "BT /F2 10 Tf 36 740 Td (Digital Assets ) Tj ET\nBT /F1 8 Tf 97.6 741.5 Td (At any time during 2025, did you receive or sell ) Tj ET\nBT /F1 8 Tf 97.6 734.5 Td (exchange, or otherwise dispose of a digital asset?) Tj ET\n";
    let f = heading_page(&d, head, "", "", &[]);
    let out = ok(&["export", "--to", "txt", s(&f), "-o", "-"]);
    assert!(out.contains("any time during 2025, did you receive or sell") && out.contains("exchange, or otherwise dispose of a digital asset?"), "{out}");
}

/// An invoice's numbers and dates, each label and its value drawn as runs of their own, the value
/// first: a row each, the label with its value (coolblue's read as a column of labels, then one
/// of values). Words set in order beside a gap stay apart.
#[test]
fn label_and_value_drawn_apart_read_as_pairs() {
    let d = tmp("label-pairs");
    // Helvetica's widths (thousandths of an em) of the labels' letters: each value 2.5 points past its label.
    let width = |s: &str| s.chars().map(|c| match c { 'F' => 611, 'K' => 667, 'c' => 500, 't' => 278, 'r' => 333, 'm' => 833, ':' => 278, 'l' => 222, _ => 556 }).sum::<u32>() as f32 * 8.0 / 1000.0;
    let mut head = String::new();
    for (k, (label, value)) in [("Factuurnummer:", "993548900"), ("Klantnummer:", "6669263"), ("Factuurdatum:", "19 april 2014")].iter().enumerate() {
        let (y, at) = (740 - 14 * k, 45.0 + width(label) + 2.5);
        head.push_str(&format!("BT /F1 8 Tf {at} {y} Td ({value}) Tj ET\nBT /F1 8 Tf 45 {y} Td ({label}) Tj ET\n"));
    }
    let f = heading_page(&d, &head, "", "", &[]);
    let out = ok(&["export", "--to", "md", s(&f), "-o", "-"]);
    for pair in ["Factuurnummer: 993548900", "Klantnummer: 6669263", "Factuurdatum: 19 april 2014"] {
        assert!(out.lines().any(|l| l.trim() == pair), "{pair}: {out}");
    }
}

/// An OCR layer's word whose box took in the word before it ("things" drawn over "more", as an
/// iPhone's Vision boxes did on the owner's book page) reads in the order drawn, not interleaved by
/// place ("tmohreings"): an invisible line is the recogniser's, in reading order.
#[test]
fn an_ocr_layer_word_over_its_neighbour_reads_in_order() {
    let d = tmp("ocr-overlap");
    let head = "BT 3 Tr /F1 10 Tf 100 740 Td (There are more) Tj ET\nBT 3 Tr /F1 20 Tf 50 Tz 150 740 Td (things) Tj ET\nBT 3 Tr /F1 10 Tf 100 Tz 180 740 Td (I could do) Tj ET\n";
    let f = heading_page(&d, head, "", "", &[]);
    let out = ok(&["text", s(&f)]);
    assert!(out.contains("There are more things I could do"), "{out}");
}

/// A page that's a form to fill in (five fields or more) says it doesn't reflow, for apps to show
/// it as the page; one with a field or two doesn't.
#[test]
fn a_form_page_says_it_does_not_reflow() {
    let d = tmp("form-flag");
    let field = |k: usize| format!("<< /Type /Annot /Subtype /Widget /FT /Tx /T (f{k}) /Rect [300 {} 500 {}] /P 3 0 R >>", 700 - 30 * k, 718 - 30 * k);
    let flag = |n: usize| {
        let annots: Vec<String> = (0..n).map(|k| format!("{} 0 R", 8 + k)).collect();
        let more: Vec<String> = (0..n).map(field).collect();
        let more: Vec<&str> = more.iter().map(String::as_str).collect();
        let f = heading_page(&d, "BT /F2 14 Tf 72 740 Td (Employee's Withholding Certificate) Tj ET\n", "", &format!(" /Annots [{}]", annots.join(" ")), &more);
        let flow = json(&["export", "--to", "json", s(&f)]);
        flow["blocks"].as_array().unwrap().iter().find(|b| b["kind"] == "page").map(|b| b["reflows"].clone())
    };
    assert_eq!(flag(6), Some(serde_json::json!(false)));
    assert_eq!(flag(2), Some(serde_json::Value::Null));
}

/// A contents page's entries are a list, each title and its page number without the dot leader
/// between them, sections a level under their chapter: Pro Git's ran together as one paragraph.
#[test]
fn a_contents_page_is_a_list_of_entries() {
    let d = tmp("contents");
    let mut c = String::from("BT /F2 14 Tf 72 740 Td (Table of Contents) Tj ET\n");
    let leader = ". ".repeat(30);
    for (k, (x, title, page)) in [(72, "License", 1), (72, "Getting Started", 10), (90, "About Version Control", 10), (90, "A Short History of Git", 14), (72, "Git Basics", 26), (90, "Getting a Git Repository", 26)].iter().enumerate() {
        c.push_str(&format!("BT /F1 10 Tf {x} {} Td ({title} {leader}{page}) Tj ET\n", 710 - 14 * k));
    }
    let f = pages_pdf(&d, &[c]);
    let out = ok(&["export", "--to", "md", s(&f), "-o", "-"]);
    assert!(out.contains("\n- Getting Started … 10\n  - About Version Control … 10\n"), "{out}");
    assert!(!out.contains(". . . ."), "{out}");
}

/// A grid of ruled boxes, mostly empty, `size` cells a side at `(x, y)`, with `labels` down its
/// diagonal (as a diagram's boxes spread over the grid its lines make).
fn boxes(x: f32, y: f32, size: usize, labels: &[&str]) -> String {
    let (w, h) = (80.0, 30.0);
    let mut c = String::from("0.8 w\n");
    for k in 0..=size {
        let k = k as f32;
        c.push_str(&format!("{x} {} m {} {} l S\n{} {y} m {} {} l S\n", y + k * h, x + size as f32 * w, y + k * h, x + k * w, x + k * w, y + size as f32 * h));
    }
    for (k, l) in labels.iter().enumerate() {
        c.push_str(&format!("BT /F1 9 Tf {} {} Td ({l}) Tj ET\n", x + 6.0 + k as f32 * w, y + 10.0 + k as f32 * h));
    }
    c
}

/// A diagram drawn as ruled boxes, mostly empty, over a figure's caption is a figure, not a table
/// (the PDF Reference's Figures 3.5, 3.6 and 6.4); the same grid over a table's caption stays a
/// table.
#[test]
fn ruled_boxes_over_a_figures_caption_are_a_figure() {
    let d = tmp("drawn");
    let kinds = |caption: &str| {
        let c = format!("{}BT /F2 9 Tf 72 300 Td ({caption}) Tj ET\n", boxes(72.0, 320.0, 5, &["Catalog", "Pages", "Page", "Contents", "Thumbnail"]));
        let f = heading_page(&d, &c, "", "", &[]);
        let flow = json(&["export", "--to", "json", s(&f)]);
        flow["blocks"].as_array().unwrap().iter().map(|b| b["kind"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    let figure = kinds("FIGURE 3.5 Structure of a PDF document");
    assert!(figure.contains(&"figure".to_string()) && !figure.contains(&"table".to_string()), "{figure:?}");
    let table = kinds("TABLE 3.5 Entries in a page tree");
    assert!(table.contains(&"table".to_string()), "{table:?}");
}

/// Small lines low on a page that start with a number are notes only when they read as notes: a
/// code example's or a hex dump's are not (the PDF Reference had 74 such "footnotes", PDF 32000
/// 125); a note no superscript refers to still is (the PostgreSQL manual's).
#[test]
fn a_listing_low_on_the_page_is_not_footnotes() {
    let d = tmp("not-notes");
    let head = "BT /F4 8 Tf 72 150 Td (12 0 obj << /Type /FontDescriptor /Ascent 891 >>) Tj ET\nBT /F4 8 Tf 72 140 Td (13 0 obj << /Type /Font /Subtype /Type0 >>) Tj ET\nBT /F1 8 Tf 72 100 Td (00 00 01 30 00 01 00 00 00 13) Tj ET\n";
    let f = heading_page(&d, head, "", "", &[]);
    let flow = json(&["export", "--to", "json", s(&f)]);
    let notes: Vec<&serde_json::Value> = flow["blocks"].as_array().unwrap().iter().filter(|b| b["kind"] == "footnote").collect();
    assert!(notes.is_empty(), "{notes:?}");
    let f = heading_page(&d, "0.5 w 72 112 m 200 112 l S\nBT /F1 8 Tf 72 100 Td (1 See the appendix for how the tables are laid out.) Tj ET\n", "", "", &[]);
    let flow = json(&["export", "--to", "json", s(&f)]);
    assert!(flow["blocks"].as_array().unwrap().iter().any(|b| b["kind"] == "footnote"), "{flow}");
}

/// In two columns the first column's footnotes come after the page's text, not between the
/// columns (paper_gqa_2col.pdf).
#[test]
fn a_first_columns_footnotes_come_after_the_page() {
    let d = tmp("column-notes");
    // Drawn as LaTeX does: the left column, its note at its foot, then the right column, which runs
    // past the note.
    let mut c = String::new();
    for k in 0..40 {
        c.push_str(&format!("BT /F1 10 Tf 72 {} Td (The left column runs on this line here.) Tj ET\n", 700 - 12 * k));
    }
    c.push_str("BT /F1 10 Tf 72 220 Td (Grouped queries help.) Tj /F1 7 Tf 3 Ts (1) Tj ET\n");
    c.push_str("0.5 w 72 182 m 200 182 l S\nBT /F1 5.5 Tf 72 170 Td 3 Ts (1) Tj /F1 8 Tf 0 Ts ( Work done at Google Research.) Tj ET\n");
    for k in 0..44 {
        c.push_str(&format!("BT /F1 10 Tf 330 {} Td (The right column runs on this line too.) Tj ET\n", 700 - 12 * k));
    }
    let f = pages_pdf(&d, &[c]);
    let flow = json(&["export", "--to", "json", s(&f)]);
    let texts: Vec<(String, String)> = flow["blocks"].as_array().unwrap().iter().map(|b| (b["kind"].as_str().unwrap().to_string(), b["spans"].as_array().map(|s| s.iter().map(|s| s["text"].as_str().unwrap_or("")).collect::<String>()).unwrap_or_default())).collect();
    let note = texts.iter().position(|(k, _)| k == "footnote").expect("a footnote");
    let right = texts.iter().rposition(|(_, t)| t.contains("right column")).unwrap();
    assert!(note > right, "{texts:?}");
}

/// A one-page PDF with `head`'s text (fonts F1 Helvetica, F2 Helvetica-Bold, F3 Times-Bold,
/// F4 Courier) above a dozen lines of body text; `catalog` and `page` add to those dictionaries,
/// `more` are objects 8 on.
fn heading_page(d: &Path, head: &str, catalog: &str, page: &str, more: &[&str]) -> std::path::PathBuf {
    let mut content = head.to_string();
    for k in 0..12 {
        content.push_str(&format!("BT /F1 9 Tf 72 {} Td (Body text of the form runs on this line, as forms say what each box is for.) Tj ET\n", 600 - 12 * k));
    }
    let mut objs = vec![
        format!("<< /Type /Catalog /Pages 2 0 R{catalog} >>"),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R /F2 6 0 R /F3 7 0 R /F4 << /Type /Font /Subtype /Type1 /BaseFont /Courier >> >> >>{page} >>"),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Bold >>".to_string(),
    ];
    objs.extend(more.iter().map(|o| o.to_string()));
    write_pdf(d, &objs)
}

/// A PDF of `contents`' pages (US Letter, fonts F1 Helvetica, F2 Helvetica-Bold, F4 Courier).
fn pages_pdf(d: &Path, contents: &[String]) -> std::path::PathBuf {
    let n = contents.len();
    let kids: Vec<String> = (0..n).map(|p| format!("{} 0 R", 3 + 2 * p)).collect();
    let font = 3 + 2 * n;
    let fonts = format!("/F1 {} 0 R /F2 {} 0 R /F4 {} 0 R", font, font + 1, font + 2);
    let mut objs = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_string(), format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" "))];
    for (p, c) in contents.iter().enumerate() {
        objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R /Resources << /Font << {fonts} >> >> >>", 4 + 2 * p));
        objs.push(format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len()));
    }
    for base in ["Helvetica", "Helvetica-Bold", "Courier"] {
        objs.push(format!("<< /Type /Font /Subtype /Type1 /BaseFont /{base} >>"));
    }
    write_pdf(d, &objs)
}

/// `objs` (object 1 the catalog) as `page.pdf` in `d`.
fn write_pdf(d: &Path, objs: &[String]) -> std::path::PathBuf {
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut at = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        at.push(pdf.len());
        pdf.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let x = pdf.len();
    pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in at {
        pdf.extend(format!("{o:010} 00000 n \n").as_bytes());
    }
    pdf.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    let f = d.join("page.pdf");
    std::fs::write(&f, pdf).unwrap();
    f
}

/// Word's round trip: the fixture as .docx holds the paragraphs the text export has, in order,
/// its headings in Word's heading styles, the link to page two going to that heading's bookmark,
/// and the document's title in its properties.
#[test]
fn export_docx_holds_the_text_export() {
    let d = tmp("export-docx");
    let f = fixture(&d);
    let out = d.join("fixture.docx");
    ok(&["export", "--to", "docx", s(&f), "-o", s(&out)]);
    let mut z = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
    let mut part = |name: &str| {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut z.by_name(name).unwrap(), &mut s).unwrap();
        s
    };
    let (doc, core) = (part("word/document.xml"), part("docProps/core.xml"));
    let paras: Vec<&str> = doc.split("<w:p>").skip(1).collect();
    let text = |p: &str| p.split("<w:t xml:space=\"preserve\">").skip(1).map(|t| t.split("</w:t>").next().unwrap()).collect::<String>().trim().to_string();
    let txt = ok(&["export", "--to", "txt", s(&f)]);
    assert_eq!(paras.iter().map(|p| text(p)).collect::<Vec<_>>(), txt.split("\n\n").map(|p| p.trim().to_string()).collect::<Vec<_>>(), "{doc}");
    let style = |t: &str| paras.iter().find(|p| text(p) == t).and_then(|p| p.split("<w:pStyle w:val=\"").nth(1)).map(|s| s.split('"').next().unwrap().to_string());
    assert_eq!((style("Hello World").as_deref(), style("Page two").as_deref()), (Some("Heading1"), Some("Heading2")));
    let link = paras.iter().find(|p| text(p).ends_with("Go to page two")).unwrap();
    let mark = link.split("w:anchor=\"").nth(1).unwrap().split('"').next().unwrap();
    assert!(paras.iter().any(|p| text(p) == "Page two" && p.contains(&format!("w:name=\"{mark}\""))), "{doc}");
    assert!(core.contains("<dc:title>Fixture</dc:title>"), "{core}");
}

/// Excel's round trip: a ruled table exported as .xlsx is its own sheet, its numbers stored as
/// numbers (thousands separators, a currency sign and parentheses read), a code with leading
/// zeros kept as text, and its header row frozen.
#[test]
fn export_xlsx_types_a_tables_numbers() {
    let d = tmp("export-xlsx");
    let mut head = String::from("0.5 w\n");
    for y in [700, 680, 660, 640] {
        head.push_str(&format!("72 {y} m 400 {y} l S\n"));
    }
    for x in [72, 200, 300, 400] {
        head.push_str(&format!("{x} 640 m {x} 700 l S\n"));
    }
    for (y, row) in [(686, ["Item", "Count", "Price"]), (666, ["Apples", "1,200", "$3.50"]), (646, ["Pears", "007", "(2.25)"])] {
        for (x, cell) in [76, 204, 304].into_iter().zip(row) {
            head.push_str(&format!("BT /F1 10 Tf {x} {y} Td ({cell}) Tj ET\n"));
        }
    }
    let f = heading_page(&d, &head, "", "", &[]);
    let out = d.join("table.xlsx");
    ok(&["export", "--to", "xlsx", s(&f), "-o", s(&out)]);
    let mut z = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
    let mut part = |name: &str| {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut z.by_name(name).unwrap(), &mut s).unwrap();
        s
    };
    let (book, sheet, strings) = (part("xl/workbook.xml"), part("xl/worksheets/sheet1.xml"), part("xl/sharedStrings.xml"));
    assert!(book.contains("name=\"p1-t1\""), "{book}");
    let cell = |r: &str| sheet.split(&format!("<c r=\"{r}\"")).nth(1).and_then(|c| c.split("</c>").next()).unwrap_or_default().to_string();
    let value = |r: &str| cell(r).split("<v>").nth(1).and_then(|v| v.split("</v>").next()).unwrap_or_default().to_string();
    for (r, v) in [("B2", "1200"), ("C2", "3.5"), ("C3", "-2.25")] {
        assert!(!cell(r).contains("t=\"s\"") && value(r) == v, "{r}: {}", cell(r));
    }
    let string = |r: &str| value(r).parse::<usize>().ok().and_then(|i| strings.split("<si>").nth(i + 1)).unwrap_or_default().to_string();
    assert!(cell("B3").contains("t=\"s\"") && string("B3").contains(">007<"), "B3: {}", cell("B3"));
    assert!(sheet.contains("ySplit=\"1\"") && sheet.contains("state=\"frozen\""), "{sheet}");
}

/// A table column narrower than its longest word had Word break it across lines (Coolblue's VAT
/// column, drawn narrow on the page, came out "2 / 1 / %"): each column is at least its longest
/// word and the cells' margins wide.
#[test]
fn export_docx_breaks_no_table_word() {
    let d = tmp("export-docx-widths");
    let mut head = String::from("0.5 w\n");
    for y in [700, 680, 660, 640] {
        head.push_str(&format!("72 {y} m 590 {y} l S\n"));
    }
    for x in [72, 500, 520, 590] {
        head.push_str(&format!("{x} 640 m {x} 700 l S\n"));
    }
    for (y, row) in [(686, ["Article", "VAT", "Total"]), (666, ["Decoded Leather Slim Cover", "21%", "69,99"]), (646, ["Mario Kart 7 3DS", "21%", "44,99"])] {
        for (x, cell) in [76, 502, 524].into_iter().zip(row) {
            head.push_str(&format!("BT /F1 8 Tf {x} {y} Td ({cell}) Tj ET\n"));
        }
    }
    let f = heading_page(&d, &head, "", "", &[]);
    let out = d.join("table.docx");
    ok(&["export", "--to", "docx", s(&f), "-o", s(&out)]);
    let mut z = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
    let mut part = |name: &str| {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut z.by_name(name).unwrap(), &mut s).unwrap();
        s
    };
    let (doc, styles) = (part("word/document.xml"), part("word/styles.xml"));
    let size = styles.split("<w:rPrDefault>").nth(1).and_then(|s| s.split("<w:sz w:val=\"").nth(1)).and_then(|s| s.split('"').next()).unwrap().parse::<f32>().unwrap() / 2.0;
    let cols: Vec<f32> = doc.split("<w:gridCol w:w=\"").skip(1).map(|c| c.split('"').next().unwrap().parse::<f32>().unwrap() / 20.0).collect();
    assert_eq!(cols.len(), 3, "{doc}");
    // "21%" as Arial sets it (2 em), and 5.4 points of margin each side.
    assert!(cols[1] >= 2.0 * size + 10.8, "{cols:?} at {size} pt");
}

/// A soft hyphen drawn inside a heading is a hyphen there too (TeX's fonts map theirs to U+00AD):
/// "2022 - AWS Community Builder", not the raw character.
#[test]
fn a_headings_drawn_soft_hyphen_is_a_hyphen() {
    let d = tmp("heading-soft-hyphen");
    let mut c = "BT /F2 16 Tf 72 720 Td (2022 \\255 AWS Community Builder) Tj ET\n".to_string();
    for k in 0..20 {
        c.push_str(&format!("BT /F1 10 Tf 72 {} Td (The body runs on under the heading in its own type, line after line.) Tj ET\n", 690 - 14 * k));
    }
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R /F2 6 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".to_string(),
    ];
    let f = write_pdf(&d, &objs);
    let md = ok(&["export", "--to", "md", s(&f)]);
    assert!(md.contains("# 2022 - AWS Community Builder") && !md.contains('\u{00AD}'), "{md}");
}

/// Running heads and feet leave reading mode and every export, titles set like them stay: the cover's
/// title repeated small as the other pages' foot (the census's sideways pages), a section's label
/// set large on its first page and small elsewhere after (Full Circle's "NEWS"), an account block
/// at one place on every page, and "Seite 1 von 6".
#[test]
fn running_heads_leave_the_flow_and_titles_stay() {
    let d = tmp("running-heads");
    let mut objs = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_string(), String::new()];
    let mut kids = Vec::new();
    for p in 1..=6 {
        let mut c = String::new();
        if p == 1 {
            c.push_str("BT /F2 24 Tf 72 730 Td (Annual Report 2023) Tj ET\n");
        } else {
            c.push_str("BT /F1 9 Tf 400 30 Td (Annual Report 2023) Tj ET\n");
        }
        match p {
            3 => c.push_str("BT /F2 24 Tf 150 745 Td (NEWS) Tj ET\n"),
            4..=6 => c.push_str("BT /F2 12 Tf 20 770 Td (NEWS) Tj ET\n"),
            _ => {}
        }
        c.push_str(&format!("BT /F1 9 Tf 300 690 Td (Account 1234-5678) Tj ET\nBT /F1 9 Tf 72 30 Td (Seite {p} von 6) Tj ET\n"));
        for k in 0..20 {
            c.push_str(&format!("BT /F1 10 Tf 72 {} Td (Body text {p} runs on down the page in its own type, line after line.) Tj ET\n", 640 - 14 * k));
        }
        kids.push(format!("{} 0 R", objs.len() + 1));
        objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R /Resources << /Font << /F1 15 0 R /F2 16 0 R >> >> >>", objs.len() + 2));
        objs.push(format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len()));
    }
    objs[1] = format!("<< /Type /Pages /Kids [{}] /Count 6 >>", kids.join(" "));
    objs.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string());
    objs.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".to_string());
    let f = write_pdf(&d, &objs);
    let md = ok(&["export", "--to", "md", s(&f)]);
    assert_eq!((md.matches("Annual Report 2023").count(), md.matches("NEWS").count()), (1, 1), "{md}");
    assert!(!md.contains("Account") && !md.contains("Seite"), "{md}");
}

/// A statement's account with one transaction is still a table (its header over one row: its
/// headings were ten paragraphs), and blocks side by side in different sizes aren't (a calendar
/// in 6 points beside the amount due in 11 and the points in 7 read as a 3×6 table).
#[test]
fn a_header_over_one_row_is_a_table_and_blocks_side_by_side_are_not() {
    let d = tmp("tables-one-row");
    let mut c = String::new();
    let at = |c: &mut String, size: f32, x: f32, y: f32, t: &str| c.push_str(&format!("BT /F1 {size} Tf {x} {y} Td ({t}) Tj ET\n"));
    for (x, t) in [(72.0, "Date"), (130.0, "Details"), (330.0, "Deposit"), (400.0, "Withdrawal"), (490.0, "Balance")] {
        at(&mut c, 8.0, x, 720.0, t);
    }
    for (x, t) in [(72.0, "20 Sep"), (130.0, "Transfer to Mannings"), (400.0, "181.04"), (490.0, "149,818.96")] {
        at(&mut c, 8.0, x, 706.0, t);
    }
    at(&mut c, 10.0, 72.0, 600.0, "Your minimum payment is due by the date below; interest is charged on any amount left unpaid.");
    for (k, row) in ["1 2 3 4", "5 6 7 8 9 10 11", "12 13 14 15 16 17 18"].iter().enumerate() {
        at(&mut c, 6.0, 72.0, 500.0 - 12.0 * k as f32, row);
    }
    at(&mut c, 11.0, 160.0, 499.0, "95.33");
    at(&mut c, 6.5, 160.0, 488.0, "Payment Due Date");
    at(&mut c, 11.0, 160.0, 476.0, "10/24/2025");
    for (k, (t, n)) in [("+ 2 Points per $1 on travel", "1,154"), ("+ 1 Point per $1 on all purchases", "7,699"), ("- Points redeemed this period", "744")].iter().enumerate() {
        at(&mut c, 7.0, 270.0, 500.0 - 12.0 * k as f32, t);
        at(&mut c, 7.0, 470.0, 500.0 - 12.0 * k as f32, n);
    }
    for k in 0..12 {
        at(&mut c, 10.0, 72.0, 400.0 - 14.0 * k as f32, &format!("Body text {k} of the statement runs on this line, as statements explain their terms."));
    }
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let f = write_pdf(&d, &objs);
    let md = ok(&["export", "--to", "md", s(&f)]);
    let rows: Vec<&str> = md.lines().filter(|l| l.starts_with('|')).collect();
    assert!(rows.iter().any(|l| l.contains("Date") && l.contains("Balance")) && rows.iter().any(|l| l.contains("20 Sep") && l.contains("149,818.96")), "{md}");
    assert!(!rows.iter().any(|l| l.contains("Points") || l.contains("95.33")), "{md}");
}

/// A ruled table's merged cells as attention's Table 3 has them: a band's label centred over its
/// two rows spans them (its "(B)" didn't, as its "(A)" over four did), and a phrase across columns,
/// its words a word space apart, is one cell over the columns it's centred on ("(E) positional
/// embedding instead of sinusoids" was four cells).
#[test]
fn a_band_label_and_a_phrase_across_columns_span_their_cells() {
    let d = tmp("table-spans-bands");
    let mut c = String::from("0.5 w\n");
    for y in [700, 680, 662, 630, 612, 595] {
        c.push_str(&format!("72 {y} m 340 {y} l S\n"));
    }
    let at = |c: &mut String, x: f32, y: f32, t: &str| c.push_str(&format!("BT /F1 8 Tf {x} {y} Td ({t}) Tj ET\n"));
    for (x, t) in [(120.0, "N"), (170.0, "d"), (220.0, "h"), (300.0, "PPL")] {
        at(&mut c, x, 686.0, t);
    }
    for (x, t) in [(76.0, "base"), (120.0, "6"), (170.0, "512"), (220.0, "8"), (300.0, "4.92")] {
        at(&mut c, x, 668.0, t);
    }
    at(&mut c, 76.0, 643.5, "(B)");
    for (y, h, ppl) in [(648.0, "16", "5.16"), (639.0, "32", "5.01")] {
        at(&mut c, 220.0, y, h);
        at(&mut c, 300.0, y, ppl);
    }
    at(&mut c, 76.0, 617.0, "(E)");
    at(&mut c, 112.0, 617.0, "positional embedding instead of sinusoids");
    at(&mut c, 300.0, 617.0, "4.92");
    for (x, t) in [(76.0, "big"), (120.0, "6"), (170.0, "1024"), (220.0, "16"), (300.0, "4.33")] {
        at(&mut c, x, 600.0, t);
    }
    for k in 0..12 {
        at(&mut c, 72.0, 560.0 - 14.0 * k as f32, "Body text of the paper runs on below its table, line after line, as papers do.");
    }
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let f = write_pdf(&d, &objs);
    let flow = json(&["export", "--to", "json", s(&f)]);
    let table = flow["blocks"].as_array().unwrap().iter().find(|b| b["kind"] == "table").unwrap_or_else(|| panic!("{flow}"));
    let rows: Vec<Vec<String>> = table["rows"].as_array().unwrap().iter().map(|r| r.as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_string()).collect()).collect();
    let merged: Vec<Vec<u64>> = table["merged"].as_array().map(|m| m.iter().map(|s| s.as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect()).collect()).unwrap_or_default();
    let row = |label: &str| rows.iter().position(|r| r[0] == label).unwrap_or_else(|| panic!("{rows:?}")) as u64;
    assert!(merged.contains(&vec![row("(B)"), 0, 2, 1]), "{merged:?} {rows:?}");
    let e = row("(E)");
    assert_eq!(rows[e as usize][1], "positional embedding instead of sinusoids", "{rows:?}");
    assert!(merged.contains(&vec![e, 1, 1, 3]), "{merged:?} {rows:?}");
}

/// A line across a table's edge gives the table only its words inside, the rest staying in the
/// text: each word once (the 1040's "must sign" and "Date" were a cell's and a paragraph's both).
#[test]
fn a_line_across_a_tables_edge_is_read_once() {
    let d = tmp("table-edge-line");
    let mut c = String::from("0.5 w\n");
    for y in [700, 680, 636] {
        c.push_str(&format!("72 {y} m 300 {y} l S\n"));
    }
    let at = |c: &mut String, x: f32, y: f32, t: &str| c.push_str(&format!("BT /F1 9 Tf {x} {y} Td ({t}) Tj ET\n"));
    for (x, y, t) in [(76.0, 686.0, "Item"), (200.0, 686.0, "Count"), (76.0, 666.0, "Apples"), (200.0, 666.0, "3"), (76.0, 652.0, "Pears"), (200.0, 652.0, "5"), (76.0, 640.0, "Plums"), (200.0, 640.0, "8")] {
        at(&mut c, x, y, t);
    }
    at(&mut c, 262.0, 652.0, "Cherries are counted on the back of the sheet, by the grower.");
    for k in 0..12 {
        at(&mut c, 72.0, 600.0 - 13.0 * k as f32, "Body text of the inventory runs on below the table, line after line, as notes do.");
    }
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let f = write_pdf(&d, &objs);
    let md = ok(&["export", "--to", "md", s(&f)]);
    assert!(md.lines().any(|l| l.starts_with("| Item")), "{md}");
    for word in ["Cherries", "grower"] {
        assert_eq!(md.matches(word).count(), 1, "{word}: {md}");
    }
}

/// A line a title goes on from is the title's even when slides repeat it (a deck's titles in two
/// lines, the first the same on three slides, read as a running head: "System - Part 1" alone);
/// a running foot on a line of its own still leaves the flow.
#[test]
fn a_titles_repeated_first_line_stays_in_the_title() {
    let d = tmp("repeated-title-line");
    let mut objs = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_string(), String::new()];
    let mut kids = Vec::new();
    for p in 1..=4 {
        let mut c = String::new();
        if p == 1 {
            c.push_str("BT /F2 28 Tf 72 470 Td (Overview of the challenge) Tj ET\n");
        } else {
            c.push_str(&format!("BT /F2 28 Tf 72 490 Td (Designing the Lunar Rescue) Tj ET\nBT /F2 28 Tf 72 460 Td (System - Part {}) Tj ET\n", p - 1));
        }
        for k in 0..6 {
            c.push_str(&format!("BT /F1 18 Tf 72 {} Td (Point {k} of slide {p} goes on this line of the slide.) Tj ET\n", 400 - 30 * k));
        }
        c.push_str("BT /F1 10 Tf 300 20 Td (Lunar Webinar) Tj ET\n");
        kids.push(format!("{} 0 R", objs.len() + 1));
        objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 720 540] /Contents {} 0 R /Resources << /Font << /F1 11 0 R /F2 12 0 R >> >> >>", objs.len() + 2));
        objs.push(format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len()));
    }
    objs[1] = format!("<< /Type /Pages /Kids [{}] /Count 4 >>", kids.join(" "));
    objs.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string());
    objs.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".to_string());
    let f = write_pdf(&d, &objs);
    let flow = json(&["export", "--to", "json", s(&f)]);
    let text = |b: &serde_json::Value| b["spans"].as_array().map(|s| s.iter().filter_map(|x| x["text"].as_str()).collect::<String>()).unwrap_or_default();
    let blocks = flow["blocks"].as_array().unwrap();
    let heads: Vec<String> = blocks.iter().filter(|b| b["kind"] == "heading" || b["kind"] == "title").map(text).collect();
    for k in 1..=3 {
        assert!(heads.iter().any(|h| h == &format!("Designing the Lunar Rescue System - Part {k}")), "{heads:?}");
    }
    assert!(!blocks.iter().any(|b| text(b).contains("Lunar Webinar")), "{heads:?}");
}

/// One page of `content` (Helvetica as F1) as a PDF in `d`.
fn one_page(d: &Path, content: &str) -> std::path::PathBuf {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    write_pdf(d, &objs)
}

/// The flow's tables (rows of cells) and its text, of `export --to json`.
fn tables_and_text(f: &Path) -> (Vec<Vec<Vec<String>>>, String) {
    let flow = json(&["export", "--to", "json", s(f)]);
    let mut tables = Vec::new();
    let mut text = String::new();
    for b in flow["blocks"].as_array().unwrap() {
        if b["kind"] == "table" {
            tables.push(b["rows"].as_array().unwrap().iter().map(|r| r.as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_string()).collect()).collect());
        }
        for sp in b["spans"].as_array().into_iter().flatten() {
            text.push_str(sp["text"].as_str().unwrap_or(""));
            text.push(' ');
        }
    }
    (tables, text)
}

/// A list of short phrases set justified in a narrow column, each line underlined as a link, is
/// text, not a table: Cairo's mosques ("Mosque Qaytbay,"...) split into a borderless table and a
/// ruled one around a photo.
#[test]
fn a_justified_list_under_link_rules_is_text() {
    let d = tmp("justified-list");
    let mut c = String::from("0.5 w\n");
    let names = ["Qaytbay,", "Qalawun,", "Ghuri,", "Sarghatmish,", "Rifai,", "Hussein,", "Zainab,", "Ruqayya,", "Aisha,", "Fatima,"];
    for (k, name) in names.iter().enumerate() {
        let y = 700.0 - 16.0 * k as f32;
        c.push_str(&format!("BT /F1 10 Tf 72 {y} Td (Mosque) Tj ET\nBT /F1 10 Tf {} {y} Td ({name}) Tj ET\n72 {} m 180 {} l S\n", 180.0 - 5.0 * name.len() as f32, y - 3.0, y - 3.0));
    }
    let (tables, text) = tables_and_text(&one_page(&d, &c));
    assert!(tables.is_empty(), "{tables:?}");
    assert!(text.contains("Mosque Qaytbay,") && text.contains("Mosque Fatima,"), "{text}");
}

/// Columns of running text between two rules are prose, not a table of a line a cell: census
/// page 9's three columns under its chart, their words cut at the line ends.
#[test]
fn prose_columns_between_rules_are_text() {
    let d = tmp("prose-columns");
    let mut c = String::from("0.5 w\n72 720 m 540 720 l S\n72 590 m 540 590 l S\n");
    for col in 0..3 {
        for k in 0..8 {
            c.push_str(&format!("BT /F1 9 Tf {} {} Td (household income rose in most of the) Tj ET\n", 72 + 160 * col, 705 - 14 * k));
        }
    }
    let (tables, text) = tables_and_text(&one_page(&d, &c));
    assert!(tables.is_empty(), "{tables:?}");
    assert_eq!(text.matches("household income rose").count(), 24, "{text}");
}

/// A grid ruled only round its header, its columns ruled down the body, has a row for each line
/// of the body where the lines line up across the columns: census Table A-1's body came out as one
/// row holding every line.
#[test]
fn a_table_ruled_only_round_its_header_has_a_row_a_line() {
    let d = tmp("header-ruled");
    let mut c = String::from("0.5 w\n");
    for y in [720, 700, 600] {
        c.push_str(&format!("72 {y} m 472 {y} l S\n"));
    }
    for x in [72, 172, 272, 372, 472] {
        c.push_str(&format!("{x} 600 m {x} 720 l S\n"));
    }
    for (x, t) in [(76, "Group"), (176, "Number"), (276, "Median"), (376, "Error")] {
        c.push_str(&format!("BT /F1 9 Tf {x} 706 Td ({t}) Tj ET\n"));
    }
    for (k, g) in ["All", "Family", "Married", "Female", "Male"].iter().enumerate() {
        let y = 684 - 16 * k as i32;
        for (x, t) in [(76, g.to_string()), (176, format!("{},400", 131 - k)), (276, format!("{},540", 77 + k)), (376, format!("{}", 1006 - k))] {
            c.push_str(&format!("BT /F1 9 Tf {x} {y} Td ({t}) Tj ET\n"));
        }
    }
    let (tables, _) = tables_and_text(&one_page(&d, &c));
    assert_eq!(tables.len(), 1, "{tables:?}");
    assert_eq!(tables[0].len(), 6, "{:?}", tables[0]);
    assert_eq!(tables[0][3], ["Married", "129,400", "79,540", "1004"], "{:?}", tables[0]);
}

/// Every cell of a table is in its sheet's row, empty and covered ones too: a reader that goes by
/// the cells' order (not their references) put attention's Table 3 "(A)" row's values under the
/// wrong columns, its empty cells not written.
#[test]
fn xlsx_rows_hold_every_cell() {
    let d = tmp("xlsx-blanks");
    let mut c = String::from("0.5 w\n");
    let (xs, top) = ([72, 172, 272, 372, 472], 720);
    for k in 0..=3 {
        c.push_str(&format!("72 {y} m 472 {y} l S\n", y = top - 20 * k));
    }
    for x in xs {
        // The rule between the middle columns stops above the last row: a cell over two columns.
        let foot = if x == 272 { top - 40 } else { top - 60 };
        c.push_str(&format!("{x} {top} m {x} {foot} l S\n"));
    }
    let rows = [vec![(76, "Model"), (176, "Layers"), (276, "Heads"), (376, "Score")], vec![(76, "base"), (376, "4.92")], vec![(76, "big"), (230, "shared setting"), (376, "5.29")]];
    for (k, row) in rows.iter().enumerate() {
        for (x, t) in row {
            c.push_str(&format!("BT /F1 9 Tf {x} {} Td ({t}) Tj ET\n", top - 14 - 20 * k as i32));
        }
    }
    let f = one_page(&d, &c);
    let out = d.join("t.xlsx");
    ok(&["export", "--to", "xlsx", s(&f), "-o", s(&out)]);
    let mut z = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
    let mut sheet = String::new();
    std::io::Read::read_to_string(&mut z.by_name("xl/worksheets/sheet1.xml").unwrap(), &mut sheet).unwrap();
    let rows: Vec<&str> = sheet.split("<row ").skip(1).collect();
    assert_eq!(rows.len(), 3, "{sheet}");
    for (k, row) in rows.iter().enumerate() {
        let refs: Vec<String> = row.split("<c r=\"").skip(1).map(|c| c.chars().take_while(|ch| ch.is_ascii_uppercase()).collect()).collect();
        assert_eq!(refs, ["A", "B", "C", "D"], "row {k}: {row}");
    }
}

/// A row of a ruled table whose column rules the drawing left out has its cells all the same,
/// where the rules run on above and below it: ISO 32000's Table D.2 row 149 (its glyph missing too)
/// came out as one cell holding the row.
#[test]
fn a_row_its_rules_left_out_of_keeps_its_cells() {
    let d = tmp("rules-left-out");
    let mut c = String::from("0.5 w\n");
    let (xs, top) = ([72, 152, 232, 312, 472], 720);
    for k in 0..=4 {
        let y = top - 20 * k;
        c.push_str(&format!("72 {y} m 472 {y} l S\n"));
    }
    for x in xs {
        if x == 72 || x == 472 {
            c.push_str(&format!("{x} {top} m {x} {} l S\n", top - 80));
        } else {
            // The columns down every row but the third: they stop at its top, start at its foot.
            c.push_str(&format!("{x} {top} m {x} {} l S\n{x} {} m {x} {} l S\n", top - 40, top - 60, top - 80));
        }
    }
    let rows = [["Glyph", "Dec", "Hex", "Name"], ["fi", "147", "0x93", "SMALL LIGATURE FI"], ["", "149", "0x95", "CAPITAL L WITH STROKE"], ["OE", "150", "0x96", "CAPITAL LIGATURE OE"]];
    for (k, row) in rows.iter().enumerate() {
        for (x, t) in xs.iter().zip(row) {
            c.push_str(&format!("BT /F1 9 Tf {} {} Td ({t}) Tj ET\n", x + 4, top - 14 - 20 * k as i32));
        }
    }
    let (tables, _) = tables_and_text(&one_page(&d, &c));
    assert_eq!(tables.len(), 1, "{tables:?}");
    assert_eq!(tables[0][2], ["", "149", "0x95", "CAPITAL L WITH STROKE"], "{:?}", tables[0]);
}

/// A label of the document's on a line of its own ("Article 2") starts a paragraph, even after a
/// paragraph whose last line fills the column: UDHR's articles 2, 3 and 9 in Arabic, 11, 18 and 22
/// in English, ran on from the paragraph before them.
#[test]
fn an_article_label_after_a_full_line_starts_a_paragraph() {
    let d = tmp("article-labels");
    let mut c = String::new();
    let mut y = 740;
    for k in 1..=4 {
        c.push_str(&format!("BT /F1 10 Tf 72 {y} Td (Article {k}) Tj ET\n"));
        y -= 14;
        for line in ["Everyone has the right to life, liberty and security of person, and to", "the equal protection of the law against any discrimination whatsoever."] {
            c.push_str(&format!("BT /F1 10 Tf 72 {y} Td ({line}) Tj ET\n"));
            y -= 14;
        }
        y -= 6;
    }
    let md = ok(&["export", "--to", "md", s(&one_page(&d, &c)), "-o", "-"]);
    let blocks: Vec<&str> = md.split("\n\n").map(str::trim).collect();
    for k in 1..=4 {
        assert!(blocks.contains(&format!("Article {k}").as_str()), "{md}");
    }
    assert_eq!(md.matches("whatsoever.").count(), 4, "{md}");
}

/// An article's label that ends a page, above its foot, is the article's heading, not a running
/// foot: the Grundgesetz's "Art 28", "Art 41" and seven more were left out of every format, "Art N"
/// at its place on several pages taken for a foot. The page's own foot still goes.
#[test]
fn an_article_label_at_a_pages_foot_is_kept() {
    let d = tmp("label-feet");
    let mut n = 0;
    let pages: Vec<String> = (0..8)
        .map(|p| {
            let mut c = format!("BT /F1 8 Tf 260 30 Td (- Seite {} von 8 -) Tj ET\n", p + 1);
            let mut y = 740;
            while y > 60 {
                // An article in the middle of the odd pages; one ending pages 1, 3 and 6.
                let text = if (p % 2 == 1 && y == 502) || ([0, 2, 5].contains(&p) && y < 74) {
                    n += 1;
                    format!("Art {n}")
                } else {
                    format!("(1) Text of the article on page {} runs on, line at {y}, as statutes do.", p + 1)
                };
                c.push_str(&format!("BT /F1 10 Tf 72 {y} Td ({text}) Tj ET\n"));
                y -= 14;
            }
            c
        })
        .collect();
    let md = ok(&["export", "--to", "md", s(&pages_pdf(&d, &pages)), "-o", "-"]);
    for k in 1..=n {
        assert!(md.lines().any(|l| l.trim_matches('*').trim() == format!("Art {k}")), "Art {k}: {md}");
    }
    assert!(!md.contains("Seite"), "{md}");
}

/// What a running head or foot is has copies: the same text at its height on other pages, or a
/// page number moving with them. Dates under articles' titles, a day apart and at their own
/// heights (Full Circle's news), and a chart's source note on the page number's row (the
/// Treasury statement's "Source data: Table 1") are the pages' text; the running head and the
/// page numbers still go.
#[test]
fn dates_and_source_notes_are_not_running_heads() {
    let d = tmp("not-heads");
    let pages: Vec<String> = (0..8)
        .map(|p| {
            let mut c = format!("BT /F1 8 Tf 72 760 Td (Monthly Report of the Survey) Tj ET\nBT /F1 9 Tf 300 30 Td ({}) Tj ET\n", p + 1);
            if (1..=3).contains(&p) {
                c.push_str(&format!("BT /F1 9 Tf 72 {} Td (0{}/07/2026) Tj ET\n", 736 - 6 * p, p + 4));
            }
            if p == 5 || p == 6 {
                c.push_str(&format!("BT /F1 9 Tf 430 30 Td (Source data: Table {}) Tj ET\n", p - 4));
            }
            for k in 0..30 {
                c.push_str(&format!("BT /F1 10 Tf 72 {} Td (Text of page {} runs on here, line {k} of the survey's report.) Tj ET\n", 690 - 18 * k, p + 1));
            }
            c
        })
        .collect();
    let md = ok(&["export", "--to", "md", s(&pages_pdf(&d, &pages)), "-o", "-"]);
    for t in ["05/07/2026", "06/07/2026", "07/07/2026", "Source data: Table 1", "Source data: Table 2"] {
        assert!(md.contains(t), "{t}: {md}");
    }
    assert!(!md.contains("Monthly Report"), "{md}");
}

/// A figure's label on a line of its own over its title set bold is one caption: the census's
/// "Figure 1." over "Median Household Income and Percent Change…" (checked when `corpus/` is
/// there: the census's own bold paragraphs keep its titles from being taken for headings).
#[test]
fn a_figures_label_and_bold_title_are_one_caption() {
    let census = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/fidelity/report-census.pdf");
    if !census.exists() {
        return;
    }
    let md = ok(&["export", "--to", "md", "-p", "8", s(&census), "-o", "-"]);
    assert!(md.lines().any(|l| l == "Figure 1. **Median Household Income and Percent Change by Selected Characteristics**"), "{md}");
}

/// Text an opaque fill is drawn over is left out: PLOS ONE's "Check for updates" badge, a gradient
/// in strips, over its placeholder "a1111111111" lines, which ran on from a paragraph as a link's
/// text. What's drawn on the badge after it stays, and so does text a strike is drawn through.
#[test]
fn text_painted_over_is_left_out() {
    let d = tmp("painted-over");
    let mut c = String::new();
    for k in 0..3 {
        c.push_str(&format!("BT /F1 10 Tf 72 {} Td (a1111111111) Tj ET\n", 640 - 12 * k));
    }
    // The badge in strips, as a gradient is drawn, then its own words on it.
    for k in 0..56 {
        c.push_str(&format!("0.{} g 68 {} 70 1 re f\n", 5 + k % 4, 600 + k));
    }
    c.push_str("0 g BT /F1 9 Tf 74 615 Td (Check for updates) Tj ET\n");
    c.push_str("BT /F1 10 Tf 72 500 Td (Struck through text stays in.) Tj ET\n0 g 72 503 140 0.8 re f\n");
    for k in 0..8 {
        c.push_str(&format!("BT /F1 10 Tf 220 {} Td (The paper's own text runs on in its column, line after line.) Tj ET\n", 640 - 14 * k));
    }
    let md = ok(&["export", "--to", "md", s(&pages_pdf(&d, &[c])), "-o", "-"]);
    assert!(!md.contains("a1111111111"), "{md}");
    assert!(md.contains("Check for updates") && md.contains("Struck through text stays in."), "{md}");
}

/// A masthead over the first page, larger than the running heads that repeat it, is read first
/// and kept, though the page draws it after its text: PLOS ONE's name came after the paper's first
/// column, or not at all.
#[test]
fn a_masthead_is_read_first() {
    let d = tmp("masthead");
    let pages: Vec<String> = (0..3)
        .map(|p| {
            let mut c = String::new();
            for k in 0..20 {
                c.push_str(&format!("BT /F1 10 Tf 72 {} Td (Text of page {} in the journal, line {k}, as papers run on.) Tj ET\n", 700 - 14 * k, p + 1));
            }
            c.push_str(if p == 0 { "BT /F1 24 Tf 72 740 Td (Journal of Things) Tj ET\n" } else { "BT /F1 9 Tf 72 760 Td (Journal of Things) Tj ET\n" });
            c
        })
        .collect();
    let md = ok(&["export", "--to", "md", s(&pages_pdf(&d, &pages)), "-o", "-"]);
    assert_eq!(md.lines().find(|l| !l.trim().is_empty()).map(|l| l.trim_matches('*').trim_start_matches('#').trim()), Some("Journal of Things"), "{md}");
    assert_eq!(md.matches("Journal of Things").count(), 1, "{md}");
}

/// A line beside a page's foot of words, printed once, is its own line after the page's text: the
/// W-9's "Cat. No. 10231X" beside its name, which the reading order put in the middle of a
/// paragraph. The paragraph running on to the next page stays one.
#[test]
fn a_foot_rows_line_comes_after_the_page() {
    let d = tmp("foot-row");
    let pages: Vec<String> = (0..3)
        .map(|p| {
            let mut c = String::from("BT /F1 8 Tf 420 30 Td (Form X-1 \\(Rev. 2024\\)) Tj ET\n");
            if p == 0 {
                c.push_str("BT /F1 8 Tf 250 30 Td (Cat. No. 12345A) Tj ET\n");
            }
            for k in 0..30 {
                let t = match (p, k) {
                    (0, 29) => "and so this paragraph runs on, set to the foot of the page and over".to_string(),
                    (1, 0) => "to the next one, where it ends.".to_string(),
                    _ => format!("Line {k} of page {} of the form's instructions, which run on here.", p + 1),
                };
                c.push_str(&format!("BT /F1 10 Tf 72 {} Td ({t}) Tj ET\n", 740 - 22 * k));
            }
            c
        })
        .collect();
    let md = ok(&["export", "--to", "md", s(&pages_pdf(&d, &pages)), "-o", "-"]);
    assert!(md.lines().any(|l| l.trim() == "Cat. No. 12345A"), "{md}");
    assert!(md.contains("set to the foot of the page and over to the next one, where it ends."), "{md}");
    assert!(!md.contains("Form X-1"), "{md}");
}

/// Word gaps against each line's own letter spacing: a title tracked 2.4 points at 12 (0.2 em, its
/// spaces drawn) stays whole, "DEPARTMENT" not "DEP AR TMEN T", and found by search; a heading set
/// as TeX does, words 0.2 em apart and no space drawn, keeps its space, in the text and as a heading.
#[test]
fn word_gaps_follow_the_lines_letter_spacing() {
    let d = tmp("word-gaps");
    let head = "BT /F1 12 Tf 2.4 Tc 72 740 Td (U.S. DEPARTMENT OF THE TREASURY) Tj ET\nBT /F2 16 Tf 0 Tc 72 700 Td [(Work) -200 (Experience)] TJ ET\n";
    let f = heading_page(&d, head, "", "", &[]);
    let text = ok(&["text", s(&f)]);
    assert!(text.contains("U.S. DEPARTMENT OF THE TREASURY") && text.contains("Work Experience"), "{text}");
    let hits = json(&["search", s(&f), "DEPARTMENT"]);
    assert_eq!(hits["hit_count"], 1, "{hits}");
    let md = ok(&["export", "--to", "md", s(&f)]);
    assert!(md.contains("# Work Experience"), "{md}");
}

/// A ruled form's merged cells (the rules between them not drawn) span their rows and columns, and
/// its columns are as wide as on the page: Word's gridSpan, vMerge and grid, Excel's merged
/// ranges, the JSON's "merged" and "widths"; Markdown flat. A checkbox's square makes no column.
#[test]
fn a_forms_merged_cells_span_in_word_and_excel() {
    let d = tmp("form-spans");
    let mut head = String::from("0.5 w\n");
    for y in [700, 660, 640] {
        head.push_str(&format!("72 {y} m 472 {y} l S\n"));
    }
    // The second row's top rule stops at the right column, which spans the first two rows.
    head.push_str("72 680 m 272 680 l S\n");
    for x in [72, 272, 472] {
        head.push_str(&format!("{x} 640 m {x} 700 l S\n"));
    }
    // The middle rule only in the bottom row: the first two rows' left cells span two columns.
    head.push_str("172 640 m 172 660 l S\n76 643 8 8 re S\n");
    for (x, y, t) in [(76, 686, "Name of the taxpayer as on the return"), (276, 686, "Office use only"), (76, 666, "Street address"), (90, 646, "City"), (176, 646, "State"), (276, 646, "ZIP code")] {
        head.push_str(&format!("BT /F1 9 Tf {x} {y} Td ({t}) Tj ET\n"));
    }
    let f = heading_page(&d, &head, "", "", &[]);
    let md = ok(&["export", "--to", "md", s(&f)]);
    assert!(md.contains("| Name of the taxpayer as on the return |  | Office use only |") && md.contains("| City | State | ZIP code |"), "{md}");
    let j: serde_json::Value = serde_json::from_str(&ok(&["export", "--to", "json", s(&f)])).unwrap();
    let t = j["blocks"].as_array().unwrap().iter().find(|b| b["kind"] == "table").unwrap();
    assert_eq!(t["merged"], serde_json::json!([[0, 0, 1, 2], [0, 2, 2, 1], [1, 0, 1, 2]]), "{t}");
    assert_eq!(t["widths"], serde_json::json!([0.25, 0.25, 0.5]), "{t}");
    let out = d.join("form.docx");
    ok(&["export", "--to", "docx", s(&f), "-o", s(&out)]);
    let mut z = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
    let mut doc = String::new();
    std::io::Read::read_to_string(&mut z.by_name("word/document.xml").unwrap(), &mut doc).unwrap();
    let grid: Vec<u32> = doc.split("<w:gridCol w:w=\"").skip(1).map(|g| g.split('"').next().unwrap().parse().unwrap()).collect();
    assert!(grid.len() == 3 && grid[2].abs_diff(2 * grid[0]) <= 2 && grid[0].abs_diff(grid[1]) <= 1, "{grid:?}");
    assert!(doc.matches(r#"<w:gridSpan w:val="2"/>"#).count() == 2 && doc.contains(r#"<w:vMerge w:val="restart"/>"#) && doc.contains("<w:vMerge/>"), "{doc}");
    let out = d.join("form.xlsx");
    ok(&["export", "--to", "xlsx", s(&f), "-o", s(&out)]);
    let mut z = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
    let mut sheet = String::new();
    std::io::Read::read_to_string(&mut z.by_name("xl/worksheets/sheet1.xml").unwrap(), &mut sheet).unwrap();
    for range in ["A1:B1", "C1:C2", "A2:B2"] {
        assert!(sheet.contains(&format!(r#"<mergeCell ref="{range}"/>"#)), "{range}: {sheet}");
    }
}

/// A borderless table's header cell whose text reaches over the next column, empty in the header,
/// spans it ("Price before and after tax" over both prices).
#[test]
fn a_header_over_two_columns_spans_them() {
    let d = tmp("header-span");
    let mut head = String::new();
    for (y, row) in [(700, ["Fruit", "Price before and after tax", ""]), (684, ["Apples", "1.00", "1.19"]), (668, ["Pears", "2.00", "2.38"]), (652, ["Plums", "3.00", "3.57"])] {
        for (x, cell) in [72, 300, 380].into_iter().zip(row) {
            if !cell.is_empty() {
                head.push_str(&format!("BT /F1 10 Tf {x} {y} Td ({cell}) Tj ET\n"));
            }
        }
    }
    let f = heading_page(&d, &head, "", "", &[]);
    let j: serde_json::Value = serde_json::from_str(&ok(&["export", "--to", "json", s(&f)])).unwrap();
    let t = j["blocks"].as_array().unwrap().iter().find(|b| b["kind"] == "table").unwrap();
    assert_eq!(t["merged"], serde_json::json!([[0, 1, 1, 2]]), "{t}");
    assert!(t.get("widths").is_none(), "{t}");
}

/// A header that rules close alone heads the unruled body under it (the PDF Reference's tables:
/// their rows came out as paragraphs), a row from each key, its value's wrapped lines one cell.
#[test]
fn a_ruled_off_header_heads_the_rows_under_it() {
    let d = tmp("header-rows");
    let mut head = String::from("0.5 w\n72 712 m 540 712 l S\n72 696 m 540 696 l S\nBT /F2 9 Tf 76 701 Td (KEY) Tj ET\nBT /F2 9 Tf 180 701 Td (TYPE) Tj ET\nBT /F2 9 Tf 300 701 Td (VALUE) Tj ET\n");
    for (k, (key, ty, value)) in [("Length", "integer", ["The number of bytes in the stream,", "after the keyword stream."]), ("Filter", "name", ["The filter applied to the data,", "or an array of them."])].iter().enumerate() {
        let y = 684 - 30 * k as i32;
        head.push_str(&format!("BT /F1 9 Tf 76 {y} Td ({key}) Tj ET\nBT /F1 9 Tf 180 {y} Td ({ty}) Tj ET\nBT /F1 9 Tf 300 {y} Td ({}) Tj ET\nBT /F1 9 Tf 300 {} Td ({}) Tj ET\n", value[0], y - 11, value[1]));
    }
    let f = heading_page(&d, &head, "", "", &[]);
    let md = ok(&["export", "--to", "md", s(&f)]);
    assert!(md.contains("| KEY | TYPE | VALUE |"), "{md}");
    assert!(md.contains("| Length | integer | The number of bytes in the stream, after the keyword stream. |"), "{md}");
    assert!(md.contains("| Filter | name | The filter applied to the data, or an array of them. |"), "{md}");
}

/// Word's styles in the document's body type: the size most of its letters are set in and a font
/// of their family every word processor has (Times New Roman for a serif, Arial for a sans; a
/// font flagged fixed pitch but named Sans is a sans, as generators flag DejaVu Sans).
#[test]
fn word_keeps_the_bodys_font_and_size() {
    let d = tmp("word-type");
    for (base, size, flagged, font, half_points) in [("Helvetica", 9, false, "Arial", 18), ("Times-Roman", 12, false, "Times New Roman", 24), ("DejaVuSans", 10, true, "Arial", 20)] {
        let mut c = String::new();
        for k in 0..20 {
            c.push_str(&format!("BT /F1 {size} Tf 72 {} Td (The body of the letter runs on in its own type, line after line.) Tj ET\n", 720 - 16 * k));
        }
        let descriptor = if flagged { " /FontDescriptor 6 0 R" } else { "" };
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
            format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len()),
            format!("<< /Type /Font /Subtype /Type1 /BaseFont /{base}{descriptor} >>"),
            format!("<< /Type /FontDescriptor /FontName /{base} /Flags 33 /FontBBox [0 -200 1000 900] /ItalicAngle 0 /Ascent 900 /Descent -200 /CapHeight 700 /StemV 80 >>"),
        ];
        let f = write_pdf(&d, &objs);
        let out = d.join("type.docx");
        ok(&["export", "--to", "docx", s(&f), "-o", s(&out)]);
        let mut z = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
        let mut styles = String::new();
        std::io::Read::read_to_string(&mut z.by_name("word/styles.xml").unwrap(), &mut styles).unwrap();
        let defaults = styles.split("<w:rPrDefault>").nth(1).and_then(|s| s.split("</w:rPrDefault>").next()).unwrap_or_default();
        assert!(defaults.contains(&format!("w:ascii=\"{font}\"")) && defaults.contains(&format!("<w:sz w:val=\"{half_points}\"/>")), "{base}: {defaults}");
    }
}

/// A table's cells keep their superscripts and subscripts (Unicode's), as on the page: "O(n²·d)" and
/// "H₂O", not "O(n2·d)"; a figure with a raised footnote mark is no other number in Excel ("1,234¹",
/// not 12341).
#[test]
fn table_cells_keep_their_superscripts() {
    let d = tmp("cell-scripts");
    let mut head = String::from("0.5 w\n");
    for y in [700, 680, 660, 640] {
        head.push_str(&format!("72 {y} m 400 {y} l S\n"));
    }
    for x in [72, 200, 300, 400] {
        head.push_str(&format!("{x} 640 m {x} 700 l S\n"));
    }
    let raised = |x: i32, y: i32, base: &str, up: &str, rest: &str, rise: i32| format!("BT /F1 10 Tf {x} {y} Td ({base}) Tj /F1 7 Tf {rise} Ts ({up}) Tj /F1 10 Tf 0 Ts ({rest}) Tj ET\n");
    for (x, y, t) in [(76, 686, "Layer"), (204, 686, "Cost"), (304, 686, "Count"), (76, 666, "Attention"), (76, 646, "Water")] {
        head.push_str(&format!("BT /F1 10 Tf {x} {y} Td ({t}) Tj ET\n"));
    }
    head.push_str(&raised(204, 666, "O\\(n", "2", "\\264d\\)", 3));
    head.push_str(&raised(304, 666, "1,234", "1", "", 3));
    head.push_str(&raised(204, 646, "H", "2", "O", -2));
    head.push_str("BT /F1 10 Tf 304 646 Td (17) Tj ET\n");
    let f = heading_page(&d, &head, "", "", &[]);
    let md = ok(&["export", "--to", "md", s(&f)]);
    assert!(md.contains("| Attention | O(n²·d) | 1,234¹ |") && md.contains("| Water | H₂O | 17 |"), "{md}");
    let out = d.join("scripts.xlsx");
    ok(&["export", "--to", "xlsx", s(&f), "-o", s(&out)]);
    let mut z = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
    let mut sheet = String::new();
    std::io::Read::read_to_string(&mut z.by_name("xl/worksheets/sheet1.xml").unwrap(), &mut sheet).unwrap();
    assert!(!sheet.contains("<v>12341</v>"), "{sheet}");
}

/// A letterhead's logo, a small image beside the running head on every page, is in Word's header
/// with it (the header's own relationship to its picture), not in the body.
#[test]
fn word_puts_a_letterheads_logo_in_its_header() {
    let d = tmp("word-logo");
    let n = 3;
    let kids: Vec<String> = (0..n).map(|p| format!("{} 0 R", 3 + 2 * p)).collect();
    let (font, logo) = (3 + 2 * n, 4 + 2 * n);
    let mut objs = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_string(), format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" "))];
    for p in 0..n {
        let mut c = String::from("q 30 0 0 30 40 740 cm /Logo Do Q\nBT /F1 14 Tf 80 752 Td (Acme Savings Bank) Tj ET\n");
        for k in 0..20 {
            c.push_str(&format!("BT /F1 11 Tf 72 {} Td (Statement page {} goes on with its entries, line {k} of twenty.) Tj ET\n", 690 - 16 * k, p + 1));
        }
        objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R /Resources << /Font << /F1 {font} 0 R >> /XObject << /Logo {logo} 0 R >> >> >>", 4 + 2 * p));
        objs.push(format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len()));
    }
    objs.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string());
    let hex: String = (0..16 * 16).map(|i| format!("{:02x}", (i * 7 % 256) as u8)).collect::<String>() + ">";
    objs.push(format!("<< /Type /XObject /Subtype /Image /Width 16 /Height 16 /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length {} >>\nstream\n{hex}\nendstream", hex.len()));
    let f = write_pdf(&d, &objs);
    let out = d.join("logo.docx");
    ok(&["export", "--to", "docx", s(&f), "-o", s(&out)]);
    let mut z = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
    let mut part = |name: &str| {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut z.by_name(name).unwrap(), &mut s).unwrap();
        s
    };
    let (doc, header, rels) = (part("word/document.xml"), part("word/header1.xml"), part("word/_rels/header1.xml.rels"));
    let id = header.split("r:embed=\"").nth(1).and_then(|s| s.split('"').next()).unwrap_or_default().to_string();
    assert!(header.contains("<w:drawing>") && header.contains(">Acme Savings Bank<") && rels.contains(&format!(r#"Id="{id}""#)), "{header}\n{rels}");
    assert!(!doc.contains("<w:drawing>") && !doc.contains("Acme Savings"), "{doc}");
}

/// Running heads and feet, left out of the text, are Word's own header and footer: the head every
/// page repeats, and its page number a PAGE field and the count a NUMPAGES one, not "Page 1 of 3".
#[test]
fn word_writes_running_heads_and_feet_as_header_and_footer() {
    let d = tmp("word-furniture");
    let pages: Vec<String> = (1..=3)
        .map(|p| {
            let mut c = String::from("BT /F1 9 Tf 72 760 Td (Acme Quarterly Report) Tj ET\n");
            for k in 0..20 {
                c.push_str(&format!("BT /F1 11 Tf 72 {} Td (Page {p} of the report goes on with its findings, line {k} of twenty.) Tj ET\n", 700 - 16 * k));
            }
            c + &format!("BT /F1 9 Tf 280 40 Td (Page {p} of 3) Tj ET\n")
        })
        .collect();
    let f = pages_pdf(&d, &pages);
    let out = d.join("furniture.docx");
    ok(&["export", "--to", "docx", s(&f), "-o", s(&out)]);
    let mut z = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
    let mut part = |name: &str| {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut z.by_name(name).unwrap(), &mut s).unwrap();
        s
    };
    let (doc, header, footer, rels) = (part("word/document.xml"), part("word/header1.xml"), part("word/footer1.xml"), part("word/_rels/document.xml.rels"));
    assert!(header.contains(">Acme Quarterly Report<") && !doc.contains("Acme Quarterly"), "{header}");
    assert!(footer.contains(r#"<w:fldSimple w:instr=" PAGE ">"#) && footer.contains(r#"<w:fldSimple w:instr=" NUMPAGES ">"#) && footer.contains(">Page <"), "{footer}");
    assert!(doc.contains(r#"<w:headerReference w:type="default" r:id="rIdHeader"/>"#) && rels.contains(r#"Target="footer1.xml""#), "{rels}");
}

/// A soft hyphen drawn inside a line is a hyphen the reader sees (TeX's fonts map theirs to
/// U+00AD): "high-impact", not "highimpact".
#[test]
fn a_drawn_soft_hyphen_is_a_hyphen() {
    let d = tmp("soft-hyphen");
    let c = "BT /F1 11 Tf 72 700 Td (Seeking high\\255impact work in fast\\255growing teams.) Tj ET".to_string();
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string(),
    ];
    let f = write_pdf(&d, &objs);
    let md = ok(&["export", "--to", "md", s(&f)]);
    assert!(md.contains("Seeking high-impact work in fast-growing teams."), "{md}");
}

/// A statement's transactions: each a row, its details wrapped over the lines under it in their
/// column; a deposit in the header's Deposit column though only one row has one; amounts set
/// right-aligned in one column whatever their widths; the totals under them not in the rows; after
/// the heading above, with the watermark across the rows (at an angle, it chained them into one)
/// left out of the table, once.
#[test]
fn a_statements_wrapped_rows_are_one_row_each() {
    let d = tmp("statement-rows");
    // The watermark first, as the statement draws it.
    let mut c = String::from("BT /F2 28 Tf 0.866 0.5 -0.5 0.866 120 470 Tm (SAMPLE STATEMENT) Tj ET\nBT /F2 14 Tf 40 740 Td (Account Activities) Tj ET\n");
    for (x, h) in [(40, "Date"), (90, "Transaction Details"), (300, "Deposit"), (380, "Withdrawal"), (500, "Balance")] {
        c.push_str(&format!("BT /F2 9 Tf {x} 715 Td ({h}) Tj ET\n"));
    }
    let rows = [
        ("1 Sep", "Faster payment", "FASTER PAYMENT 8742522", "TO: Deliveroo", "", "12,345.00", "42,426.99"),
        ("2 Sep", "Fps payment", "FPS TRANSFER 4317616", "TO: Watsons HK", "", "8.50", "42,418.49"),
        ("3 Sep", "Fps transfer", "FASTER PAYMENT 1105321", "TO: Deliveroo", "", "23,456.00", "40,486.49"),
        ("5 Sep", "Fps received", "FPS TRANSFER 4035786", "TO: MPF", "298.25", "", "40,784.74"),
        ("6 Sep", "Chats payment", "FPS PAYMENT 4665823", "TO: MTR", "", "9.99", "40,774.75"),
        ("7 Sep", "Chats payment", "FPS PAYMENT 4342274", "TO: Fortress", "", "10,000.00", "38,674.75"),
        ("9 Sep", "Fps payment", "FPS TRANSFER 5098032", "TO: Deliveroo", "", "7.25", "38,667.50"),
    ];
    let mut y = 695;
    for (date, what, more, to, deposit, withdrawal, balance) in rows {
        c.push_str(&format!("BT /F1 9 Tf 40 {y} Td ({date}) Tj ET\nBT /F1 9 Tf 90 {y} Td ({what}) Tj ET\n"));
        c.push_str(&format!("BT /F1 9 Tf 90 {} Td ({more}) Tj ET\nBT /F1 9 Tf 90 {} Td ({to}) Tj ET\n", y - 11, y - 22));
        // Each amount ends at its column's right edge (Helvetica's figures are 0.556 em wide, its
        // point and comma 0.278).
        for (right, amount) in [(350.0, deposit), (440.0, withdrawal), (560.0, balance)] {
            let width: f32 = amount.chars().map(|ch| if ch.is_ascii_digit() { 0.556 * 9.0 } else { 0.278 * 9.0 }).sum();
            if !amount.is_empty() {
                c.push_str(&format!("BT /F1 9 Tf {:.2} {y} Td ({amount}) Tj ET\n", right - width));
            }
        }
        y -= 37;
    }
    // The totals under them, keyed by long labels: not the last transaction's.
    for (x, t) in [(40, "Total No. of Deposits:"), (169, "1"), (298, "Total No. of Withdrawals:"), (426, "6")] {
        c.push_str(&format!("BT /F1 9 Tf {x} {y} Td ({t}) Tj ET\n"));
    }
    for (x, t) in [(40, "Total Deposit Amount:"), (169, "298.25"), (298, "Total Withdrawal Amount:"), (426, "56,126.74")] {
        c.push_str(&format!("BT /F1 9 Tf {x} {} Td ({t}) Tj ET\n", y - 14));
    }
    let f = pages_pdf(&d, &[c]);
    let md = ok(&["export", "--to", "md", s(&f)]);
    for row in [
        "| Date | Transaction Details | Deposit | Withdrawal | Balance |",
        "| 1 Sep | Faster payment FASTER PAYMENT 8742522 TO: Deliveroo |  | 12,345.00 | 42,426.99 |",
        "| 2 Sep | Fps payment FPS TRANSFER 4317616 TO: Watsons HK |  | 8.50 | 42,418.49 |",
        "| 5 Sep | Fps received FPS TRANSFER 4035786 TO: MPF | 298.25 |  | 40,784.74 |",
        "| 9 Sep | Fps payment FPS TRANSFER 5098032 TO: Deliveroo |  | 7.25 | 38,667.50 |",
    ] {
        assert!(md.contains(row), "{row}\n{md}");
    }
    assert!(md.find("Account Activities") < md.find("| Date |") && md.contains("Total No. of Deposits") && md.lines().all(|l| !(l.starts_with('|') && l.contains("Total"))), "{md}");
    assert!(md.matches("SAMPLE STATEMENT").count() == 1 && md.lines().all(|l| !(l.starts_with('|') && l.contains("SAMPLE"))), "{md}");
}

/// Figures' images are named by the image, not by whichever page (read in parallel) got to it
/// first: the same names each run, one file for an image on every page, and every page's figure
/// linked to it (one could find it not yet saved and go without).
#[test]
fn exported_images_are_named_the_same_each_run() {
    let d = tmp("image-names");
    let n = 6;
    let kids: Vec<String> = (0..n).map(|p| format!("{} 0 R", 3 + 2 * p)).collect();
    let (font, image) = (3 + 2 * n, 4 + 2 * n);
    let mut objs = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_string(), format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" "))];
    for p in 0..n {
        let c = format!("BT /F1 12 Tf 72 720 Td (Page {} of the report, with its chart below.) Tj ET\nq 300 0 0 200 72 450 cm /Im1 Do Q\nBT /F1 10 Tf 72 420 Td (Figure {}: the same chart again.) Tj ET\n", p + 1, p + 1);
        objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R /Resources << /Font << /F1 {font} 0 R >> /XObject << /Im1 {image} 0 R >> >> >>", 4 + 2 * p));
        objs.push(format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len()));
    }
    objs.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string());
    let hex: String = (0..64 * 64).map(|i| format!("{:02x}", (i % 64 * 4) as u8)).collect::<String>() + ">";
    objs.push(format!("<< /Type /XObject /Subtype /Image /Width 64 /Height 64 /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length {} >>\nstream\n{hex}\nendstream", hex.len()));
    let f = write_pdf(&d, &objs);
    let out = d.join("report.md");
    let mut runs = Vec::new();
    for _ in 0..3 {
        let _ = std::fs::remove_dir_all(d.join("report_images"));
        ok(&["export", "--to", "md", s(&f), "-o", s(&out)]);
        let files: Vec<String> = std::fs::read_dir(d.join("report_images")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        runs.push((std::fs::read_to_string(&out).unwrap(), files));
    }
    let (md, files) = &runs[0];
    assert_eq!(files, &vec![format!("image-{image}.png")], "{md}");
    assert_eq!(md.matches(&format!("](report_images/image-{image}.png)")).count(), n, "{md}");
    assert!(runs.iter().all(|r| r == &runs[0]), "{runs:?}");
}

/// A form's grid reaches as far as its rules: rows ruled across the page and columns only inside
/// keep the labels beside the columns in its cells (the W-4's "Step 1": its picture was cropped
/// and the labels made a second table over it), but not a label the grid's edge runs through
/// (the 1040's "Third Party / Designee"), which stays text, once.
#[test]
fn a_forms_grid_reaches_as_far_as_its_rules() {
    let d = tmp("form-grid");
    let grid = |label: &str| {
        let mut s = String::from("0.5 w\n");
        for y in [700, 680, 660, 640] {
            s.push_str(&format!("72 {y} m 540 {y} l S\n"));
        }
        for x in [200, 300, 400] {
            s.push_str(&format!("{x} 640 m {x} 700 l S\n"));
        }
        for (y, row) in [(686, ["Name", "Last", "Number"]), (666, ["Address", "Apt", "Phone"]), (646, ["City", "State", "ZIP"])] {
            for (x, cell) in [204, 304, 404].into_iter().zip(row) {
                s.push_str(&format!("BT /F1 10 Tf {x} {y} Td ({cell}) Tj ET\n"));
            }
        }
        s + label
    };
    let f = heading_page(&d, &grid("BT /F2 10 Tf 76 686 Td (Step 1:) Tj ET\n"), "", "", &[]);
    let md = ok(&["export", "--to", "md", s(&f)]);
    assert!(md.contains("| Step 1: | Name | Last | Number |") && md.matches("Step 1:").count() == 1, "{md}");
    std::fs::remove_file(&f).unwrap();
    let f = heading_page(&d, &grid("BT /F2 10 Tf 76 638 Td (Third Party) Tj ET\nBT /F2 10 Tf 76 627 Td (Designee) Tj ET\n"), "", "", &[]);
    let md = ok(&["export", "--to", "md", s(&f)]);
    assert!(md.contains("| Name | Last | Number |") && md.matches("Third Party").count() == 1 && md.lines().all(|l| !(l.starts_with('|') && l.contains("Third"))), "{md}");
}

/// Placeholders made of dots ("......", a statement's nothing) don't vote for the decimal mark:
/// they made a column's 3,192 read 3.192.
#[test]
fn dot_placeholders_dont_make_thousands_decimals() {
    let d = tmp("dot-votes");
    let mut head = String::from("0.5 w\n");
    for y in [700, 680, 660, 640, 620] {
        head.push_str(&format!("72 {y} m 400 {y} l S\n"));
    }
    for x in [72, 200, 300, 400] {
        head.push_str(&format!("{x} 620 m {x} 700 l S\n"));
    }
    for (y, row) in [(686, ["Item", "Gross", "Refunds"]), (666, ["Senate", "3,192", "......"]), (646, ["House", "26", "......"]), (626, ["Courts", "1,021", "......"])] {
        for (x, cell) in [76, 204, 304].into_iter().zip(row) {
            head.push_str(&format!("BT /F1 10 Tf {x} {y} Td ({cell}) Tj ET\n"));
        }
    }
    let f = heading_page(&d, &head, "", "", &[]);
    let out = d.join("t.xlsx");
    ok(&["export", "--to", "xlsx", s(&f), "-o", s(&out)]);
    let mut z = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
    let mut sheet = String::new();
    std::io::Read::read_to_string(&mut z.by_name("xl/worksheets/sheet1.xml").unwrap(), &mut sheet).unwrap();
    for (r, v) in [("B2", "3192"), ("B4", "1021")] {
        let cell = sheet.split(&format!("<c r=\"{r}\"")).nth(1).and_then(|c| c.split("</c>").next()).unwrap_or_default();
        assert!(cell.contains(&format!("<v>{v}</v>")), "{r}: {cell}");
    }
}

/// The flow's blocks as (kind, text) pairs.
fn flow_texts(f: &Path) -> Vec<(String, String)> {
    let flow = json(&["export", "--to", "json", s(f)]);
    let text = |b: &serde_json::Value| -> String {
        if let Some(sp) = b["spans"].as_array() {
            return sp.iter().map(|s| s["text"].as_str().unwrap_or("")).collect();
        }
        b["items"].as_array().map(|it| it.iter().map(|i| i["spans"].as_array().map(|sp| sp.iter().map(|s| s["text"].as_str().unwrap_or("")).collect::<String>()).unwrap_or_default()).collect::<Vec<_>>().join(" | ")).unwrap_or_default()
    };
    flow["blocks"].as_array().unwrap().iter().map(|b| (b["kind"].as_str().unwrap_or("").to_string(), text(b))).collect()
}

/// A law's articles, "Artikel 3" in bold over its paragraphs, four or five to a page: headings on every
/// page. Read as a contents page's entries (lines ending in a number) or as emphasis (one style on
/// every page), the Grundgesetz's "Art 1" and "Art 2" were headings and "Art 3" to "Art 12" text.
#[test]
fn a_laws_articles_are_headings_on_every_page() {
    let d = tmp("articles");
    let mut pages = Vec::new();
    for p in 0..3 {
        let mut c = String::new();
        for k in 0..5 {
            let y = 680 - 125 * k;
            c.push_str(&format!("BT /F2 10 Tf 72 {y} Td (Artikel {}) Tj ET\n", 1 + 5 * p + k));
            for j in 0..3 {
                c.push_str(&format!("BT /F1 10 Tf 72 {} Td (\\({}\\) Every article has paragraphs of its own, numbered, set in the body's size.) Tj ET\n", y - 24 - 14 * j, j + 1));
            }
        }
        pages.push(c);
    }
    let f = pages_pdf(&d, &pages);
    let texts = flow_texts(&f);
    let arts: Vec<&(String, String)> = texts.iter().filter(|(_, t)| t.starts_with("Artikel ")).collect();
    assert_eq!(arts.len(), 15, "{texts:?}");
    assert!(arts.iter().all(|(k, _)| k == "heading"), "{texts:?}");
}

/// An address set a little larger than the body, its lines one under another, is text, not a
/// heading (the Coolblue invoice's "Sessamestreet 32", the AWS invoice's "ATTN: …" over its street
/// and town); a line in that size on its own still is.
#[test]
fn an_address_set_a_little_larger_is_not_a_heading() {
    let d = tmp("address");
    let head = "BT /F1 12 Tf 72 720 Td (Pino Bluebird) Tj ET\nBT /F1 12 Tf 72 706 Td (Sessamestreet 32) Tj ET\nBT /F1 12 Tf 72 692 Td (1025 RX Amsterdam) Tj ET\nBT /F1 12 Tf 72 640 Td (Payment terms) Tj ET\n";
    let f = heading_page(&d, head, "", "", &[]);
    let texts = flow_texts(&f);
    assert!(!texts.iter().any(|(k, t)| k == "heading" && (t.contains("Sessamestreet") || t.contains("Bluebird") || t.contains("Amsterdam"))), "{texts:?}");
    assert!(texts.iter().any(|(k, t)| (k == "heading" || k == "title") && t == "Payment terms"), "{texts:?}");
}

/// A job's bullets go under its title, not under the dates at the right of the title's line though
/// those are as near: the CV's "DevOps Engineer" came after its own bullet points.
#[test]
fn bullets_go_under_the_title_they_start_under() {
    let d = tmp("cv-order");
    let mut c = String::new();
    c.push_str("BT /F2 11 Tf 72 700 Td (Dunamu Inc.) Tj ET\nBT /F1 10 Tf 470 700 Td (Seoul, S.Korea) Tj ET\n");
    c.push_str("BT /F1 9 Tf 72 686 Td (DevOps Engineer) Tj ET\nBT /F1 9.4 Tf 452 685.6 Td (Sep. 2023 - Mar. 2024) Tj ET\n");
    c.push_str("BT /F1 10 Tf 72 672 Td (\\267 Led service mesh technology research and implementation across enterprise cross-cluster environments.) Tj ET\n");
    c.push_str("BT /F1 10 Tf 72 660 Td (\\267 Designed Terraform modules to efficiently manage and scale infrastructure across dozens of accounts.) Tj ET\n");
    let f = pages_pdf(&d, &[c]);
    let texts = flow_texts(&f);
    let title = texts.iter().position(|(_, t)| t.contains("DevOps Engineer")).expect("the title");
    let list = texts.iter().position(|(k, t)| k == "list" && t.contains("Led service mesh")).expect("the bullets");
    assert!(title < list, "{texts:?}");
}

/// A justified line drawn without spaces (TeX's) and set tight keeps its words: its word gaps, all
/// one width, were under the usual word gap, and the CV read "infrastructureoperations,and".
#[test]
fn a_tight_justified_line_keeps_its_words() {
    let d = tmp("tight");
    let c = "BT /F1 10 Tf 72 700 Td [(infrastructure) -150 (operations,) -150 (and) -150 (security) -150 (engineering) -150 (proven) -150 (in) -150 (scaling)] TJ ET\n";
    let f = pages_pdf(&d, &[c.to_string()]);
    let text = ok(&["text", s(&f)]);
    assert!(text.contains("infrastructure operations, and security engineering proven in scaling"), "{text}");
}

/// An icon font whose ToUnicode maps a glyph to its name ("HOUSE-CHIMNEY") puts no words in the
/// text: the CV's contact line read "HOUSE-CHIMNEYwww.posquit0.com".
#[test]
fn an_icon_fonts_glyph_names_are_not_text() {
    let d = tmp("icon-names");
    let name: String = "HOUSE-CHIMNEY".chars().map(|c| format!("{:04X}", c as u32)).collect();
    let cmap = format!("/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /T def 1 begincodespacerange <0000> <FFFF> endcodespacerange 1 beginbfchar <0001> <{name}> endbfchar endcmap CMapName currentdict /CMap defineresource pop end end");
    let content = "BT /F9 10 Tf 72 700 Td <0001> Tj ET\nBT /F1 10 Tf 86 700 Td (www.posquit0.com) Tj ET\n";
    let objs = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R /F9 6 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        "<< /Type /Font /Subtype /Type0 /BaseFont /FontAwesome7Free-Solid /Encoding /Identity-H /DescendantFonts [7 0 R] /ToUnicode 9 0 R >>".to_string(),
        "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /FontAwesome7Free-Solid /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor 8 0 R /DW 1000 >>".to_string(),
        "<< /Type /FontDescriptor /FontName /FontAwesome7Free-Solid /Flags 4 /FontBBox [0 -210 1000 900] /ItalicAngle 0 /Ascent 900 /Descent -210 /CapHeight 700 /StemV 80 >>".to_string(),
        format!("<< /Length {} >>\nstream\n{cmap}\nendstream", cmap.len()),
    ];
    let f = write_pdf(&d, &objs);
    let text = ok(&["text", s(&f)]);
    assert!(text.contains("www.posquit0.com") && !text.contains("HOUSE") && !text.contains("CHIMNEY"), "{text}");
}

/// A list item wrapped under its bullet rather than past it continues when the line before didn't
/// end and it starts in lower case (after a bracket too): the W-9's "funds)." and "proceeds)."
/// were paragraphs of their own.
#[test]
fn a_list_item_wrapped_under_its_bullet_continues() {
    let d = tmp("wrapped-item");
    let mut c = String::new();
    for (k, l) in ["\\267 Form 1099-DIV \\(dividends, including those from stocks or mutual", "funds\\).", "\\267 Form 1099-MISC \\(various types of income, prizes, awards, or gross", "\\(that is: proceeds\\).", "\\267 Form 1099-NEC \\(nonemployee compensation\\)."].iter().enumerate() {
        c.push_str(&format!("BT /F1 10 Tf 72 {} Td ({l}) Tj ET\n", 700 - 12 * k));
    }
    c.push_str("BT /F1 10 Tf 72 620 Td (Caution: a paragraph after the list starts in capitals and stays a paragraph.) Tj ET\n");
    let f = pages_pdf(&d, &[c]);
    let texts = flow_texts(&f);
    let list = texts.iter().find(|(k, _)| k == "list").map(|(_, t)| t.as_str()).unwrap_or("");
    assert!(list.contains("mutual funds).") && list.contains("gross (that is: proceeds).") && list.contains("Form 1099-NEC"), "{texts:?}");
    assert!(!texts.iter().any(|(k, t)| k == "para" && (t.starts_with("funds") || t.starts_with("(that"))), "{texts:?}");
}

/// A drop cap joins the rest of its word: the magazine's articles began "O nce again", "D arktable".
#[test]
fn a_drop_cap_joins_its_word() {
    let d = tmp("drop-cap-para");
    let mut c = String::from("BT /F1 40 Tf 72 662 Td (O) Tj ET\n");
    for (k, l) in ["nce again we bring you some Latex, Inkscape and the second part", "of our new series on hosting your own wiki, and an interesting", "piece on blocking and delaying system shutdown as well."].iter().enumerate() {
        c.push_str(&format!("BT /F1 10 Tf 104 {} Td ({l}) Tj ET\n", 690 - 12 * k));
    }
    let f = pages_pdf(&d, &[c]);
    let texts = flow_texts(&f);
    assert!(texts.iter().any(|(_, t)| t.starts_with("Once again we bring you")), "{texts:?}");
}

/// A figure's region takes in its labels whole: a cover's title set large over its picture, wider
/// than it (the Arabic UDHR's), was cropped to the picture's box in reading mode. A short line the
/// grown region then covers is a label too, so it doesn't show twice.
#[test]
fn a_figures_region_takes_in_its_labels_whole() {
    let d = tmp("figure-labels");
    let c = "BT /F1 12 Tf 72 740 Td (The declaration, its cover, and the text that follows it on the next pages.) Tj ET\nq 160 0 0 180 200 300 cm /Im1 Do Q\nBT /F1 40 Tf 60 400 Td (HUMAN RIGHTS FOR ALL) Tj ET\nBT /F1 8 Tf 70 310 Td (United Nations) Tj ET\n";
    let hex: String = (0..64 * 64).map(|i| format!("{:02x}", (i % 64 * 4) as u8)).collect::<String>() + ">";
    let objs = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> /XObject << /Im1 6 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        format!("<< /Type /XObject /Subtype /Image /Width 64 /Height 64 /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length {} >>\nstream\n{hex}\nendstream", hex.len()),
    ];
    let f = write_pdf(&d, &objs);
    let flow = json(&["export", "--to", "json", s(&f)]);
    let blocks = flow["blocks"].as_array().unwrap();
    let figure = blocks.iter().find(|b| b["kind"] == "figure").expect("the figure");
    let r: Vec<f64> = figure["region"]["rect"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    // The title runs from x 60 to about 500; the picture from 200 to 360. "United Nations" (x 70,
    // y 474-482 down the page) is inside the grown box.
    assert!(r[0] <= 60.5 && r[2] >= 480.0, "{r:?}");
    assert!(!blocks.iter().any(|b| b["kind"] == "para" && b.to_string().contains("United Nations")), "{blocks:?}");
    assert!(blocks.iter().any(|b| b["kind"] == "para" && b.to_string().contains("The declaration")), "{blocks:?}");
}

/// Headings and their levels are the same each run: of two sizes set in as many characters, the
/// body was whichever a hash map gave first (seeded per process), and the other line a heading or
/// not (pdf.js's issue6413; issue19800's and issue11871's levels likewise). Eight runs, so a
/// coin's toss can't pass.
#[test]
fn headings_are_the_same_each_run() {
    let d = tmp("same-each-run");
    let c = "BT /F1 24 Tf 72 700 Td (Quarterly Results) Tj ET\nBT /F1 10 Tf 72 660 Td (Quarterly Numbers) Tj ET\n".to_string();
    let f = pages_pdf(&d, &[c]);
    let runs: Vec<String> = (0..8).map(|_| json(&["export", "--to", "json", s(&f)])["blocks"].as_array().unwrap().iter().map(|b| format!("{}{}", b["kind"], b["level"])).collect::<Vec<_>>().join(" ")).collect();
    assert!(runs.iter().all(|r| r == &runs[0]), "{runs:?}");
}

/// A page turned a quarter or a half (\`/Rotate\` 90, 180, 270), or upright text turned by its matrix
/// (a table set sideways), reads as the upright page does: its lines ran vertically and were all left
/// out as margin text (attention.pdf's pages 4-6 turned: 1,562 words in Word, 0 after), or upside
/// down in reverse order. Its sources are on the page as it's shown: a turned line's box is tall.
#[test]
fn turned_pages_read_as_upright_ones() {
    let d = tmp("turned");
    let mut c = String::from("BT /F2 18 Tf 72 740 Td (A Turned Page) Tj ET\n");
    for k in 0..12 {
        c.push_str(&format!("BT /F1 11 Tf 72 {} Td (Line {} of the page: the quick brown fox jumps over the lazy dog.) Tj ET\n", 700 - 14 * k, k + 1));
    }
    let page = |name: &str, content: &str, rotate: &str| {
        let objs = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792]{rotate} /Contents 4 0 R /Resources << /Font << /F1 5 0 R /F2 6 0 R >> >> >>"),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".to_string(),
        ];
        let dir = d.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        write_pdf(&dir, &objs)
    };
    let md = |f: &Path| ok(&["export", "--to", "md", s(f), "-o", "-"]);
    let upright = md(&page("upright", &c, ""));
    assert!(upright.contains("Line 12 of the page") && upright.contains("# A Turned Page"), "{upright}");
    for (name, content, rotate) in [("r90", c.clone(), " /Rotate 90"), ("r180", c.clone(), " /Rotate 180"), ("r270", c.clone(), " /Rotate 270"), ("cm", format!("q 0 1 -1 0 792 0 cm\n{c}Q\n"), "")] {
        let f = page(name, &content, rotate);
        assert_eq!(md(&f), upright, "{name}");
        if name == "r90" {
            let flow = json(&["export", "--to", "json", s(&f)]);
            let r: Vec<f64> = flow["blocks"].as_array().unwrap().iter().find(|b| b["kind"] == "para").unwrap()["source"][0]["rects"][0].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
            assert!(r[3] - r[1] > 4.0 * (r[2] - r[0]) && r[0] >= 0.0 && r[2] <= 792.0 && r[3] <= 612.0, "{r:?}");
        }
    }
}

/// A footnote's two lines, drawn in pieces interleaved with each other and split inside words
/// (justified text drawn a run at a time), as the census report's sideways footnotes are.
const PIECES: &str = "BT /F1 7 Tf 72.000 691 Td (and Nat) Tj ET\nBT /F1 7 Tf 263.023 700 Td (householders,) Tj ET\nBT /F1 7 Tf 96.514 691 Td (ive Hawaiian and Other ) Tj ET\nBT /F1 7 Tf 217.894 700 Td (rcent of White ) Tj ET\nBT /F1 7 Tf 171.211 691 Td (Pacific Islander origi) Tj ET\nBT /F1 7 Tf 204.272 700 Td (1 pe) Tj ET\nBT /F1 7 Tf 233.840 691 Td (n were first collected.) Tj ET\nBT /F1 7 Tf 147.852 700 Td (as reported by 17.) Tj ET\nBT /F1 7 Tf 105.061 700 Td (panic origin w) Tj ET\nBT /F1 7 Tf 72.000 700 Td (ASEC, His) Tj ET\n";

/// The text of [PIECES]'s page, upright and turned both ways by its matrix: its lines, each a line.
fn pieces_texts(name: &str) -> Vec<(usize, Vec<String>)> {
    let d = tmp(name);
    [PIECES.to_string(), format!("q 0 1 -1 0 792 0 cm\n{PIECES}Q\n"), format!("q 0 -1 1 0 0 792 cm\n{PIECES}Q\n")]
        .iter()
        .enumerate()
        .map(|(k, content)| {
            let dir = d.join(k.to_string());
            std::fs::create_dir_all(&dir).unwrap();
            let f = pages_pdf(&dir, std::slice::from_ref(content));
            (k, ok(&["text", s(&f)]).lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
        })
        .collect()
}

/// A line drawn in pieces reads whole, upright or turned: each piece was a line of its own, and
/// the census report's sideways footnotes read "per c ent", "Na tiv e" in copy, search and every
/// export.
#[test]
fn a_line_drawn_in_pieces_reads_whole() {
    for (k, lines) in pieces_texts("pieces") {
        assert!(lines.iter().any(|l| l == "ASEC, Hispanic origin was reported by 17.1 percent of White householders,"), "{k}: {lines:?}");
        assert!(lines.iter().any(|l| l == "and Native Hawaiian and Other Pacific Islander origin were first collected."), "{k}: {lines:?}");
    }
}

/// Lines joined from pieces are in reading order: the second line's first piece was drawn before
/// the first's, so copying the two gave the second first (the census report's footnotes).
#[test]
fn lines_joined_from_pieces_read_in_order() {
    for (k, lines) in pieces_texts("pieces-order") {
        let at = |t: &str| lines.iter().position(|l| l.starts_with(t));
        assert!(at("ASEC, Hispanic").is_some() && at("ASEC, Hispanic") < at("and Native Hawaiian"), "{k}: {lines:?}");
    }
}

/// The flow's root has the document's body text size in points (reader.flow/1's `body_size`),
/// for the apps to draw a figure at its page's scale to the text, and leaves it out when there's
/// no text; attention.pdf's is 10 pt (checked when `corpus/` is there).
#[test]
fn the_flow_says_its_body_size() {
    let d = tmp("body-size");
    let mut c = String::from("BT /F2 14 Tf 72 720 Td (A heading above the text) Tj ET\n");
    for k in 0..20 {
        c.push_str(&format!("BT /F1 10 Tf 72 {} Td (Body text set at ten points, one line after another.) Tj ET\n", 690 - 12 * k));
    }
    let flow = json(&["export", "--to", "json", s(&pages_pdf(&d, &[c]))]);
    assert_eq!(flow["body_size"], 10.0, "{flow}");
    let drawn = json(&["export", "--to", "json", s(&pages_pdf(&tmp("body-size-none"), &["0 0 m 300 300 l S".to_string()]))]);
    assert!(drawn.get("body_size").is_none(), "{drawn}");
    let attention = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/attention.pdf");
    if attention.exists() {
        let flow = json(&["export", "--to", "json", s(&attention)]);
        assert_eq!(flow["body_size"], 10.0, "attention.pdf: {}", flow["body_size"]);
    }
}

/// A word hyphenated at a line's end keeps its hyphen in plain text when it's a compound the
/// document spells with one, though not on that page: the census report's "single-" / "race
/// concept" read "singlerace" (only the page was asked). A word broken in two still joins.
#[test]
fn plain_text_keeps_a_documents_compounds() {
    let d = tmp("compound-hyphen");
    let one = "BT /F1 10 Tf 72 700 Td (Use of the single-race population does not imply that it is the preferred method.) Tj ET\n".to_string();
    let two = "BT /F1 10 Tf 72 700 Td (A group may be defined as those who reported Asian alone \\(the single-) Tj ET\nBT /F1 10 Tf 72 686 Td (race concept\\) or as those who reported Asian with other infor-) Tj ET\nBT /F1 10 Tf 72 672 Td (mation about their origin.) Tj ET\n".to_string();
    let f = pages_pdf(&d, &[one, two]);
    let text = ok(&["text", "--pages", "2", s(&f)]);
    assert!(text.contains("(the single-race") && !text.contains("singlerace"), "{text}");
    assert!(text.contains("information") && !text.contains("infor-mation"), "{text}");
}

/// Export of a page range joins a word hyphenated at a line's end as the whole document's export
/// does: with the document's words, so a compound it spells on another page keeps its hyphen.
/// The range's own words alone made the census report's "single-" / "race concept" "singlerace".
#[test]
fn a_page_range_exports_with_the_documents_words() {
    let d = tmp("range-compound");
    let one = "BT /F1 10 Tf 72 700 Td (Use of the single-race population does not imply that it is the preferred method.) Tj ET\n".to_string();
    let two = "BT /F1 10 Tf 72 700 Td (A group may be defined as those who reported Asian alone \\(the single-) Tj ET\nBT /F1 10 Tf 72 686 Td (race concept\\) or as those who reported Asian with other infor-) Tj ET\nBT /F1 10 Tf 72 672 Td (mation about their origin.) Tj ET\n".to_string();
    let f = pages_pdf(&d, &[one, two]);
    for to in ["txt", "md"] {
        let text = ok(&["export", "--to", to, "--pages", "2", s(&f), "-o", "-"]);
        assert!(text.contains("(the single-race concept") && !text.contains("singlerace"), "{to}: {text}");
        assert!(text.contains("information") && !text.contains("infor-mation"), "{to}: {text}");
    }
}

/// In a right-to-left line, a footnote's raised mark beside a number is its own: the number reads
/// whole and the mark after it (the Arabic Wikipedia page's area, "3084.676" with "[2]" set small
/// at its left, read "2]3084.676]").
#[test]
fn a_raised_mark_beside_a_number_stays_apart_right_to_left() {
    let d = tmp("rtl-mark");
    let chars: Vec<(char, u32)> = "المساحة0123456789.[] ".chars().map(|c| (c, 500)).collect();
    // Left to right on the page: "[2]" in 8 pt, then "3084.676" in 10 pt touching it, a space, the word.
    let c = format!(
        "BT /F9 8 Tf 100 704 Td {} Tj ET\nBT /F9 10 Tf 112 700 Td {} Tj ET\nBT /F9 10 Tf 157 700 Td {} Tj ET\n",
        codes(&chars, "[2]"),
        codes(&chars, "3084.676"),
        codes(&chars, "ةحاسملا")
    );
    let f = unicode_font_page(&d, &c, "ArabicTest", false, &chars);
    let text = ok(&["text", s(&f)]);
    assert!(text.contains("3084.676[2]") && !text.contains("2]3084"), "{text}");
}

/// In a right-to-left line, numbers apart by brackets, a colon after a bracket, or a spaced dash are
/// runs of their own (the bidi algorithm's W4-W5, N1-N2), and one number keeps a single separator
/// inside it: "سنة 1990 - 2000[25]:9:10", drawn as a browser draws it, read the range backwards
/// and the mark with its pages out of order (the Arabic Wikipedia page's "[9:10:[25").
#[test]
fn numbers_apart_in_a_right_to_left_line_are_runs_of_their_own() {
    let d = tmp("rtl-numbers");
    let chars: Vec<(char, u32)> = "سنة0123456789[]:- ".chars().map(|c| (c, 500)).collect();
    let visual = "9:10:[25]2000 - 1990 ةنس";
    let c = format!("BT /F9 10 Tf 100 700 Td {} Tj ET\n", codes(&chars, visual));
    let f = unicode_font_page(&d, &c, "ArabicTest", false, &chars);
    let text = ok(&["text", s(&f)]);
    assert!(text.contains("سنة 1990 - 2000[25]:9:10"), "{text}");
}

/// A right-to-left line drawn in visual pieces, its number and brackets drawn after the words to
/// their right, each piece ending where the one before began, is one line (pdf.js's issue11656:
/// "סעיף 15(ב)(4) לחוק" read as three).
#[test]
fn a_right_to_left_line_in_touching_pieces_is_one() {
    let d = tmp("rtl-pieces");
    let chars: Vec<(char, u32)> = "סעיףלחוקב0123456789() ".chars().map(|c| (c, 500)).collect();
    // Left to right on the page: "קוחל )" "4" "()ב(" "15" " ףיעס", 5 pt a glyph; drawn from the right.
    let piece = |x: f32, visual: &str| format!("BT /F9 10 Tf {x} 700 Td {} Tj ET\n", codes(&chars, visual));
    let c = [piece(165.0, " ףיעס"), piece(155.0, "15"), piece(135.0, "()ב("), piece(130.0, "4"), piece(100.0, "קוחל )")].concat();
    let f = unicode_font_page(&d, &c, "DavidCLM", false, &chars);
    let text = ok(&["text", s(&f)]);
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 1, "{text}");
    assert!(lines[0].contains("סעיף") && lines[0].contains("לחוק") && lines[0].contains("15(ב)(4)"), "{text}");
}

/// A percentage after Arabic letters reads as its source has it: the number is an Arabic number
/// there (the bidi algorithm's W2), so a browser draws "20%" with its sign apart, at the left
/// ("%20" on the page), and the Arabic Wikipedia page's source says "يمثلون 20% من".
#[test]
fn a_percentage_after_arabic_reads_as_written() {
    let d = tmp("rtl-percent");
    let chars: Vec<(char, u32)> = "يمثلون0123456789% ".chars().map(|c| (c, 500)).collect();
    let c = format!("BT /F9 10 Tf 100 700 Td {} Tj ET\n", codes(&chars, "%20 نولثمي"));
    let f = unicode_font_page(&d, &c, "ArabicTest", false, &chars);
    let text = ok(&["text", s(&f)]);
    assert!(text.contains("يمثلون 20%"), "{text}");
}

/// A right-to-left table's cells read in the line's order, not left to right: "مدينة القاهرة", not
/// "القاهرة مدينة" (the Arabic Wikipedia page's tables).
#[test]
fn a_right_to_left_tables_cells_read_right_to_left() {
    let d = tmp("rtl-cells");
    let chars: Vec<(char, u32)> = "اسمالمدينةلبجهوريصرقاهزةي ".chars().map(|c| (c, 500)).collect();
    let mut c = String::from("0.5 w\n");
    for y in [700, 680, 660, 640] {
        c.push_str(&format!("72 {y} m 400 {y} l S\n"));
    }
    for x in [72, 236, 400] {
        c.push_str(&format!("{x} 640 m {x} 700 l S\n"));
    }
    let cells = [(686, "اسم البلد", "اسم المدينة"), (666, "جمهورية مصر", "مدينة القاهرة"), (646, "جمهورية مصر", "مدينة الجيزة")];
    for (y, left, right) in cells {
        for (x, t) in [(80, left), (244, right)] {
            let visual: String = t.chars().rev().collect();
            c.push_str(&format!("BT /F9 10 Tf {x} {y} Td {} Tj ET\n", codes(&chars, &visual)));
        }
    }
    let f = unicode_font_page(&d, &c, "ArabicTest", false, &chars);
    let md = ok(&["export", "--to", "md", s(&f)]);
    assert!(md.contains("| مدينة القاهرة |") && md.contains("| جمهورية مصر |") && !md.contains("القاهرة مدينة"), "{md}");
}


/// A right-to-left table's columns are in reading order, the page's rightmost first, and Word sets
/// it right to left: the Arabic Wikipedia page's universities read "| جامعة | تاريخ التأسيس |", not
/// the dates first (and the reading views drew the first column, the dates, at the right).
#[test]
fn a_right_to_left_tables_first_column_is_its_rightmost() {
    let d = tmp("rtl-columns");
    let chars: Vec<(char, u32)> = "جامعةتريخلأسيزهرقا0123456789 ".chars().map(|c| (c, 500)).collect();
    let mut c = String::from("0.5 w\n");
    for y in [700, 680, 660, 640] {
        c.push_str(&format!("72 {y} m 400 {y} l S\n"));
    }
    for x in [72, 236, 400] {
        c.push_str(&format!("{x} 640 m {x} 700 l S\n"));
    }
    let cells = [(686, "تاريخ التأسيس", "جامعة"), (666, "1908", "جامعة القاهرة"), (646, "970", "جامعة الأزهر")];
    for (y, left, right) in cells {
        for (x, t) in [(80, left), (244, right)] {
            let visual: String = if t.starts_with(|c: char| c.is_ascii_digit()) { t.to_string() } else { t.chars().rev().collect() };
            c.push_str(&format!("BT /F9 10 Tf {x} {y} Td {} Tj ET\n", codes(&chars, &visual)));
        }
    }
    let f = unicode_font_page(&d, &c, "ArabicTest", false, &chars);
    let md = ok(&["export", "--to", "md", s(&f)]);
    assert!(md.contains("| جامعة | تاريخ التأسيس |") && md.contains("| جامعة القاهرة | 1908 |"), "{md}");
    let out = d.join("columns.docx");
    ok(&["export", "--to", "docx", s(&f), "-o", s(&out)]);
    let mut z = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
    let mut doc = String::new();
    std::io::Read::read_to_string(&mut z.by_name("word/document.xml").unwrap(), &mut doc).unwrap();
    assert!(doc.contains("<w:bidiVisual/>"), "{doc}");
}

/// A borderless right-to-left table's cells read in the line's order too: "مدينة القاهرة", not
/// "القاهرة مدينة" (the Arabic Wikipedia page's infobox, "محافظة القاهرة").
#[test]
fn a_borderless_right_to_left_tables_cells_read_right_to_left() {
    let d = tmp("rtl-stream-cells");
    let chars: Vec<(char, u32)> = "اسمالمدينةلبجهوريصرقاهزةي ".chars().map(|c| (c, 500)).collect();
    let mut c = String::new();
    let cells = [(700, "اسم البلد", "اسم المدينة"), (680, "جمهورية مصر", "مدينة القاهرة"), (660, "جمهورية مصر", "مدينة الجيزة")];
    for (y, left, right) in cells {
        for (x, t) in [(80, left), (244, right)] {
            let visual: String = t.chars().rev().collect();
            c.push_str(&format!("BT /F9 10 Tf {x} {y} Td {} Tj ET\n", codes(&chars, &visual)));
        }
    }
    let f = unicode_font_page(&d, &c, "ArabicTest", false, &chars);
    let md = ok(&["export", "--to", "md", s(&f)]);
    assert!(md.contains("| مدينة القاهرة | جمهورية مصر |") && !md.contains("القاهرة مدينة"), "{md}");
}

/// A list's marker at a right-to-left line's start, drawn before its words and a word space to their
/// right, is in the line: "2. جمال حمدان.", not ".2" a line of its own (the Arabic Wikipedia page's
/// references, its list items one long paragraph; the item's full stop, drawn first at its left end,
/// left nothing in the line splitting a word).
#[test]
fn a_right_to_left_items_marker_drawn_apart_is_in_its_line() {
    let d = tmp("rtl-marker");
    let chars: Vec<(char, u32)> = "جمالحدنعبرزكي0123456789. ".chars().map(|c| (c, 500)).collect();
    // One run, as a browser prints it: a space and ".2" right after the words' end, then back to the
    // line's left end and its words left to right.
    let item = |y: i32, n: &str, words: &str| {
        let visual: String = words.chars().rev().collect();
        let w = 5.0 * words.chars().count() as f32;
        format!("BT /F9 10 Tf {} {y} Td {} Tj {} 0 Td {} Tj ET\n", 100.0 + w, codes(&chars, &format!(" .{n}")), -w, codes(&chars, &visual))
    };
    let c = [item(700, "2", "جمال حمدان."), item(680, "3", "عبد الرحمن زكي.")].concat();
    let f = unicode_font_page(&d, &c, "ArabicTest", false, &chars);
    let text = ok(&["text", s(&f)]);
    assert!(text.contains("2. جمال حمدان") && text.contains("3. عبد الرحمن زكي"), "{text}");
}

/// A right-to-left block's lines start at the right: a short last line, ending short of the left
/// edge, ends its paragraph, but lines beside a figure, all ending where it starts, don't; and a short
/// item is no deeper than the long one before it (the generated UDHR in Arabic read as three
/// paragraphs; the Arabic Wikipedia page's notes, "2." a level down).
#[test]
fn a_right_to_left_blocks_paragraphs_and_items_start_at_the_right() {
    let d = tmp("rtl-paragraphs");
    let lines = [
        "كان الولد يكتب درسا طويلا في البيت كل يوم",
        "مع أخيه.",
        "وكان البيت كبيرا جدا وفيه كتب كثيرة لكل الناس",
        "في القرية.",
        // Two lines beside a figure at the left, short of the lines round them: one paragraph still.
        "وفيه كتب كثيرة لكل الناس في القرية كل يوم وليلة",
        "وكان الولد يكتب درسا",
        "وكان الولد يكتب درسا",
        "وكان البيت كبيرا جدا وفيه كتب كثيرة لكل الناس",
        "في المدينة.",
        "1. قيل أن الولد يكتب درسا طويلا في البيت كل يوم.",
        "2. إحدى الكتب.",
    ];
    let mut set: Vec<char> = lines.concat().chars().collect();
    set.sort();
    set.dedup();
    let chars: Vec<(char, u32)> = set.into_iter().map(|c| (c, 500)).collect();
    let mut c = String::new();
    for (k, t) in lines.iter().enumerate() {
        // Right-aligned at 400, drawn as a browser draws it (visual order), 5 points a glyph.
        let visual: String = t.chars().rev().collect();
        let x = 400.0 - 5.0 * t.chars().count() as f32;
        let y = 700 - 14 * k as i32 - if k >= 9 { 14 } else { 0 };
        c.push_str(&format!("BT /F9 10 Tf {x} {y} Td {} Tj ET\n", codes(&chars, &visual)));
    }
    let f = unicode_font_page(&d, &c, "ArabicTest", false, &chars);
    let md = ok(&["export", "--to", "md", s(&f)]);
    assert!(md.contains("كل يوم مع أخيه.\n\nوكان البيت") && md.contains("يكتب درسا وكان الولد يكتب درسا وكان البيت") && md.contains("\n2. إحدى الكتب."), "{md}");
}

/// A title drawn after the text under it (a browser's print of the Arabic Wikipedia page draws its
/// section titles last) reads before that text, not at the page's end.
#[test]
fn a_title_drawn_after_the_text_under_it_reads_first() {
    let d = tmp("late-title");
    let body = ["كان الولد يكتب درسا طويلا في البيت كل يوم", "وكان البيت كبيرا جدا وفيه كتب كثيرة لكل الناس", "في القرية."];
    let title = "ملاحظات";
    let mut set: Vec<char> = (body.concat() + title).chars().collect();
    set.sort();
    set.dedup();
    let chars: Vec<(char, u32)> = set.into_iter().map(|c| (c, 500)).collect();
    let line = |size: f32, y: i32, t: &str| {
        let visual: String = t.chars().rev().collect();
        let x = 400.0 - size / 2.0 * t.chars().count() as f32;
        format!("BT /F9 {size} Tf {x} {y} Td {} Tj ET\n", codes(&chars, &visual))
    };
    let mut c: String = body.iter().enumerate().map(|(k, t)| line(10.0, 680 - 14 * k as i32, t)).collect();
    c.push_str(&line(18.0, 710, title));
    let f = unicode_font_page(&d, &c, "ArabicTest", false, &chars);
    let md = ok(&["export", "--to", "md", s(&f)]);
    let (t, b) = (md.find(title), md.find("كان الولد"));
    assert!(t.is_some() && b.is_some() && t < b, "{md}");
}
