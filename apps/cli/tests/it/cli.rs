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
    // MCP: initialize, list tools, call one.
    let msgs = format!(
        "{}\n{}\n{}\n{}\n",
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        serde_json::json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"info","arguments":{"files":[f],"no_analysis":true}}})
    );
    // Calls read and write only inside the server's root (security.rs has the rest).
    let o = run_stdin(&["mcp", "--root", s(&d)], msgs.as_bytes());
    let replies: Vec<serde_json::Value> = String::from_utf8(o.stdout).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let by_id = |id: i64| replies.iter().find(|r| r["id"] == id).unwrap().clone();
    assert_eq!(by_id(1)["result"]["protocolVersion"], "2025-06-18");
    let tools = by_id(2)["result"]["tools"].as_array().unwrap().clone();
    assert!(tools.iter().any(|t| t["name"] == "split" && t["inputSchema"]["properties"]["every"].is_object()));
    let call = by_id(3)["result"].clone();
    assert_eq!(call["isError"], false);
    assert_eq!(call["structuredContent"]["page_count"], 3);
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

/// A one-page PDF with `head`'s text (fonts F1 Helvetica, F2 Helvetica-Bold, F3 Times-Bold)
/// above a dozen lines of body text; `catalog` and `page` add to those dictionaries, `more` are
/// objects 8 on.
fn heading_page(d: &Path, head: &str, catalog: &str, page: &str, more: &[&str]) -> std::path::PathBuf {
    let mut content = head.to_string();
    for k in 0..12 {
        content.push_str(&format!("BT /F1 9 Tf 72 {} Td (Body text of the form runs on this line, as forms say what each box is for.) Tj ET\n", 600 - 12 * k));
    }
    let mut objs = vec![
        format!("<< /Type /Catalog /Pages 2 0 R{catalog} >>"),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R /F2 6 0 R /F3 7 0 R >> >>{page} >>"),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Bold >>".to_string(),
    ];
    objs.extend(more.iter().map(|o| o.to_string()));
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
