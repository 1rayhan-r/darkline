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
fn inspect_goldens() {
    let d = tmp("inspect");
    let f = fixture(&d);
    let f = s(&f);
    golden("info", json(&["info", f]));
    golden("outline", json(&["outline", f]));
    golden("links", json(&["links", f]));
    golden("annotations", json(&["annotations", f, "--no-raw"]));
    golden("forms", json(&["forms", f]));
    golden("attachments", json(&["attachments", f]));
    golden("fonts", json(&["fonts", f]));
    golden("layers", json(&["layers", f]));
    golden("images", json(&["images", f]));
    golden("text", serde_json::Value::Array(json_lines(&["text", f, "--detail", "words"])));
    golden("words", serde_json::Value::Array(json_lines(&["words", f, "-p", "1"])));
    golden("search", json(&["search", f, "page"]));
    golden("metadata", json(&["metadata", "get", f]));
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
fn split_merge_round_trip() {
    let d = tmp("split");
    let f = fixture(&d);
    let f = s(&f);
    let rep = json(&["split", f, "--every", "1", "-o", s(&d.join("part-{n}.pdf"))]);
    assert_eq!(rep["outputs"].as_array().unwrap().len(), 3);
    let parts: Vec<String> = (1..=3).map(|i| s(&d.join(format!("part-{i}.pdf"))).to_string()).collect();
    for p in &parts {
        qpdf_check(p);
    }
    let merged = d.join("merged.pdf");
    let mut args = vec!["merge"];
    args.extend(parts.iter().map(String::as_str));
    args.extend(["-o", s(&merged)]);
    ok(&args);
    qpdf_check(s(&merged));
    assert_eq!(text_of(s(&merged)), text_of(f));
    // The outline and the internal link survive the round trip.
    let ol = json(&["outline", s(&merged)]);
    assert_eq!(ol["count"], 2);
    // A link survives when its target page comes along (in one piece, it does).
    let whole = d.join("whole.pdf");
    ok(&["merge", f, "-o", s(&whole)]);
    let links = json(&["links", s(&whole)]);
    assert_eq!(links["links"].as_array().unwrap().iter().find(|l| l["kind"] == "goto").unwrap()["dest"]["page"], 2);
    // Form fields come along.
    assert_eq!(json(&["forms", s(&merged)])["fields"][0]["value"], "Ada");
    // A link into a page left out is dropped.
    let p1 = json(&["links", &parts[0]]);
    assert_eq!(p1["count"], 1);
    // merge with ranges.
    let m2 = d.join("m2.pdf");
    ok(&["merge", &format!("{f}:3"), &format!("{f}:1"), "-o", s(&m2)]);
    assert_eq!(json(&["info", s(&m2), "--no-analysis"])["page_count"], 2);
    assert!(ok(&["text", s(&m2), "-p", "1"]).contains("Rotated page"));
}

#[test]
fn pages_rotate_crop() {
    let d = tmp("pages");
    let f = fixture(&d);
    let f = s(&f);
    let out = d.join("p.pdf");
    let rep = json(&["pages", f, "-p", "3,1,1", "-o", s(&out)]);
    assert_eq!(rep["outputs"][0]["source_pages"], serde_json::json!([3, 1, 1]));
    qpdf_check(s(&out));
    assert!(ok(&["text", s(&out), "-p", "1"]).contains("Rotated page"));
    assert!(ok(&["text", s(&out), "-p", "3"]).contains("Hello World"));
    let del = d.join("del.pdf");
    ok(&["pages", f, "--delete", "2", "-o", s(&del)]);
    assert_eq!(json(&["info", s(&del), "--no-analysis"])["page_count"], 2);
    let rot = d.join("r.pdf");
    ok(&["rotate", f, "-d", "90", "-p", "1", "-o", s(&rot)]);
    let info = json(&["info", s(&rot), "--no-analysis"]);
    assert_eq!(info["pages"][0]["rotation"], 90);
    assert_eq!(info["pages"][0]["width"], 792.0);
    let crop = d.join("c.pdf");
    ok(&["crop", f, "--box", "50,50,300,200", "-p", "1", "-o", s(&crop)]);
    let info = json(&["info", s(&crop), "--no-analysis"]);
    assert_eq!(info["pages"][0]["width"], 300.0);
    assert_eq!(info["pages"][0]["height"], 200.0);
    assert!(ok(&["text", s(&crop), "-p", "1"]).contains("Hello World"));
    let auto = d.join("a.pdf");
    ok(&["crop", f, "--auto", "-p", "2", "-o", s(&auto)]);
    assert!(json(&["info", s(&auto), "--no-analysis"])["pages"][1]["width"].as_f64().unwrap() < 612.0);
}

#[test]
fn security_and_metadata() {
    let d = tmp("sec");
    let f = fixture(&d);
    let f = s(&f);
    let enc = d.join("enc.pdf");
    ok(&["encrypt", f, "--user-password", "pw", "--owner-password", "own", "--allow", "print", "-o", s(&enc)]);
    let o = run(&["info", s(&enc), "--json"]);
    assert_eq!(o.status.code(), Some(5));
    let err: serde_json::Value = serde_json::from_slice(&o.stderr).unwrap();
    assert_eq!(err["error"]["code"], "encrypted");
    assert!(err["error"]["hint"].is_string());
    let info = json(&["info", s(&enc), "--password", "pw"]);
    assert_eq!(info["structure"]["security"]["method"], "AES-256");
    assert_eq!(info["structure"]["security"]["permissions"]["copy"], false);
    assert_eq!(info["structure"]["security"]["permissions"]["print"], true);
    assert!(ok(&["text", s(&enc), "--password", "pw"]).contains("Hello World"));
    let dec = d.join("dec.pdf");
    ok(&["decrypt", s(&enc), "--password", "pw", "-o", s(&dec)]);
    assert!(text_of(s(&dec)).contains("Hello World"));
    qpdf_check(s(&dec));
    let aes128 = d.join("enc128.pdf");
    ok(&["encrypt", f, "--user-password", "x", "--method", "aes128", "-o", s(&aes128)]);
    assert_eq!(json(&["info", s(&aes128), "--password", "x"])["structure"]["security"]["method"], "AES-128");
    let meta = d.join("meta.pdf");
    ok(&["metadata", "set", f, "--title", "Neu Ü", "--set", "Company=ACME", "--unset", "author", "-o", s(&meta)]);
    let m = json(&["metadata", "get", s(&meta)]);
    assert_eq!(m["title"], "Neu Ü");
    assert_eq!(m["custom"]["Company"], "ACME");
    assert!(m["author"].is_null());
}

#[test]
fn stamp_number_compress_images() {
    let d = tmp("stamp");
    let f = fixture(&d);
    let f = s(&f);
    let st = d.join("st.pdf");
    let rep = json(&["stamp", f, "--text", "DRAFT {page}/{pages}", "--diagonal", "-o", s(&st)]);
    assert_eq!(rep["details"]["stamps"].as_array().unwrap().len(), 3);
    assert!(ok(&["text", s(&st), "-p", "2"]).contains("DRAFT 2/3"));
    qpdf_check(s(&st));
    let num = d.join("num.pdf");
    ok(&["number", f, "--bates", "X-", "--digits", "4", "--start", "7", "-o", s(&num)]);
    assert!(ok(&["text", s(&num), "-p", "3"]).contains("X-0009"));
    // The rotated page's number reads upright at the bottom right of the displayed page.
    let w = json_lines(&["words", s(&num), "-p", "3"]);
    let last = w[0]["words"].as_array().unwrap().iter().find(|x| x["text"] == "X-0009").unwrap().clone();
    assert!(last["bbox"][0].as_f64().unwrap() > 600.0 && last["bbox"][1].as_f64().unwrap() > 500.0, "{last}");
    let c = d.join("c.pdf");
    let rep = json(&["compress", f, "-o", s(&c), "--force"]);
    assert_eq!(rep["schema"], "reader.write/1");
    assert_eq!(text_of(s(&c)), text_of(f));
    qpdf_check(s(&c));
    // Images to PDF: a PNG with alpha and a JPEG.
    let png_path = d.join("a.png");
    {
        let file = std::fs::File::create(&png_path).unwrap();
        let mut e = png::Encoder::new(file, 4, 2);
        e.set_color(png::ColorType::Rgba);
        let mut w = e.write_header().unwrap();
        w.write_image_data(&[255u8, 0, 0, 128].repeat(8)).unwrap();
    }
    let jpg_path = d.join("b.jpg");
    {
        let mut buf = Vec::new();
        jpeg_encoder::Encoder::new(&mut buf, 80).encode(&[0u8, 128, 255].repeat(16 * 8), 16, 8, jpeg_encoder::ColorType::Rgb).unwrap();
        std::fs::write(&jpg_path, buf).unwrap();
    }
    let out = d.join("imgs.pdf");
    ok(&["images-to-pdf", s(&png_path), s(&jpg_path), "-o", s(&out), "--dpi", "72"]);
    let info = json(&["info", s(&out)]);
    assert_eq!(info["page_count"], 2);
    assert_eq!(info["pages"][1]["width"], 16.0);
    let imgs = json(&["images", s(&out)]);
    assert_eq!(imgs["images"][1]["filters"][0], "DCTDecode");
    assert!(imgs["images"][0]["masked"].as_bool().unwrap());
    qpdf_check(s(&out));
    // From images, as the app makes them: the JPEG (no recorded resolution) at 72 dpi, kept to an
    // inch on its long side; the PNG lossless with its alpha.
    let out = d.join("from.pdf");
    let rep = json(&["from-images", s(&out), s(&jpg_path), s(&png_path)]);
    assert_eq!(rep["schema"], "reader.write/1");
    assert_eq!(rep["command"], "from-images");
    assert_eq!(rep["outputs"][0]["pages"], 2);
    let info = json(&["info", s(&out)]);
    assert_eq!((info["pages"][0]["width"].as_f64(), info["pages"][0]["height"].as_f64()), (Some(72.0), Some(36.0)));
    let imgs = json(&["images", s(&out)]);
    assert_eq!(imgs["images"][0]["filters"][0], "DCTDecode");
    assert!(imgs["images"][1]["masked"].as_bool().unwrap());
    let jpg = std::fs::read(&jpg_path).unwrap();
    assert!(std::fs::read(&out).unwrap().windows(jpg.len()).any(|w| w == jpg.as_slice()), "the JPEG went in byte for byte");
    qpdf_check(s(&out));
}

#[test]
fn redact_removes_text() {
    let d = tmp("redact");
    let f = fixture(&d);
    let f = s(&f);
    let out = d.join("red.pdf");
    let rep = json(&["redact", f, "--regex", r"\d{3}-\d{2}-\d{4}", "--area", "2:110,170,200,30", "-o", s(&out)]);
    assert_eq!(rep["details"]["verification"]["verified"], true);
    // The widget in the page 2 area and the highlight over the number on page 1.
    assert_eq!(rep["details"]["removed"]["annotations_removed"], 2);
    let t = text_of(s(&out));
    assert!(!t.contains("123-45-6789") && !t.contains("6789"), "{t}");
    assert!(t.contains("Second line") && t.contains("here"));
    // The words after the redaction keep their line, moved right by less than a quarter em (12 pt
    // text): the gap is rounded so it doesn't keep the removed number's exact width.
    let before = json_lines(&["words", f, "-p", "1"]);
    let after = json_lines(&["words", s(&out), "-p", "1"]);
    let pos = |v: &serde_json::Value| v["words"].as_array().unwrap().iter().find(|w| w["text"] == "here").unwrap()["bbox"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect::<Vec<f64>>();
    let (b, a) = (pos(&before[0]), pos(&after[0]));
    assert!(a[0] >= b[0] && a[0] - b[0] < 3.0 && (a[1] - b[1]).abs() < 0.01, "{b:?} -> {a:?}");
    qpdf_check(s(&out));
}

/// An encrypted document stays encrypted when redacted (the security review's H-4): the output
/// needs the same password, and its text is gone.
#[test]
fn redact_keeps_encryption() {
    let d = tmp("redact-enc");
    let f = fixture(&d);
    let enc = d.join("enc.pdf");
    ok(&["encrypt", s(&f), "--user-password", "pw", "--owner-password", "own", "-o", s(&enc)]);
    let out = d.join("red.pdf");
    ok(&["redact", s(&enc), "--password", "pw", "--text", "Hello World", "-o", s(&out)]);
    let open = run(&["text", s(&out)]);
    assert!(!open.status.success(), "the redacted output opens without the password: {}", String::from_utf8_lossy(&open.stdout));
    let t = ok(&["text", s(&out), "--password", "pw"]);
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
    ok(&["encrypt", s(&f), "--user-password", "pw", "-o", s(&enc)]);
    for (input, pw) in [(&f, None), (&enc, Some("pw"))] {
        let out = d.join(format!("red-{}.pdf", pw.is_some()));
        let mut args = vec!["redact", s(input), "--text", "SECRET", "--remove-hidden", "-o", s(&out)];
        if let Some(p) = pw {
            args.extend(["--password", p]);
        }
        let rep = json(&args);
        assert_eq!(rep["details"]["verification"]["verified"], true, "{rep}");
        let mut t = vec!["text", s(&out)];
        if let Some(p) = pw {
            t.extend(["--password", p]);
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
        if let Some(p) = pw {
            fa.extend(["--password", p]);
        }
        let forms = json(&fa);
        assert!(forms["fields"].as_array().is_none_or(|f| f.iter().all(|x| x["value"].is_null() || x["value"] == "")), "{forms}");
        qpdf_check_pw(s(&out), pw);
    }
}

#[test]
fn diffs() {
    let d = tmp("diff");
    let f = fixture(&d);
    let f = s(&f);
    assert_eq!(run(&["diff", f, f]).status.code(), Some(0));
    assert_eq!(run(&["textdiff", f, f]).status.code(), Some(0));
    let st = d.join("st.pdf");
    ok(&["stamp", f, "--text", "CHANGED", "-p", "2", "--position", "top-right", "-o", s(&st)]);
    let o = run(&["diff", f, s(&st), "--json", "--schema", "1", "-o", s(&d.join("d{page}.png"))]);
    assert_eq!(o.status.code(), Some(1));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["schema"], "reader.diff/1");
    assert_eq!(v["identical"], false);
    let changed: Vec<_> = v["pages"].as_array().unwrap().iter().filter(|p| p["changed"] == true).collect();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0]["page_a"], 2);
    let r = &changed[0]["regions"][0]["bbox"];
    assert!(r[0].as_f64().unwrap() > 400.0 && r[1].as_f64().unwrap() < 100.0, "{r}");
    assert!(d.join("d2.png").exists());
    // The change list: the stamp, inserted on page 2, nothing else.
    let o = run(&["diff", f, s(&st), "--json", "--anchors"]);
    assert_eq!(o.status.code(), Some(1));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["schema"], "reader.diff/2");
    assert_eq!(v["changes"].as_array().unwrap().len(), 1, "{v}");
    let c = &v["changes"][0];
    assert_eq!((c["kind"].as_str(), c["on"].as_str(), c["page"].as_u64()), (Some("insert"), Some("text"), Some(2)));
    assert_eq!(c["b"]["text"], "CHANGED");
    assert!(c["b"]["spans"][0]["rects"][0][0].as_f64().unwrap() > 400.0);
    assert!(v["pages"].as_array().unwrap().iter().all(|p| p["a"] == p["b"]));
    assert!(!v["anchors"].as_array().unwrap().is_empty());
    let id = run(&["diff", f, f, "--json"]);
    assert_eq!(id.status.code(), Some(0));
    let v: serde_json::Value = serde_json::from_slice(&id.stdout).unwrap();
    assert_eq!((v["identical"].as_bool(), v["changes"].as_array().map(Vec::len)), (Some(true), Some(0)));
    assert_eq!(run(&["diff", f, f, "--json", "-o", "x{page}.png"]).status.code(), Some(2));
    assert_eq!(json(&["schema", "reader.diff/1"])["properties"]["dpi"]["type"], "number");
    assert!(json(&["schema", "diff"])["properties"]["changes"].is_object());
    let o = run(&["textdiff", f, s(&st), "--json"]);
    assert_eq!(o.status.code(), Some(1));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    // Page 2's line with the form field's value ("Name: Ada") takes the stamp.
    assert!(v["changes"].as_array().unwrap().iter().any(|c| c["b"]["lines"].as_array().is_some_and(|l| l.iter().any(|x| x == "CHANGED"))), "{v}");
}

#[test]
fn safety() {
    let d = tmp("safety");
    let f = fixture(&d);
    let fs = s(&f);
    let before = std::fs::read(&f).unwrap();
    // Never over an input without --in-place.
    let o = run(&["rotate", fs, "-o", fs, "--json"]);
    assert_eq!(o.status.code(), Some(2));
    let err: serde_json::Value = serde_json::from_slice(&o.stderr).unwrap();
    assert_eq!(err["error"]["code"], "would_overwrite_input");
    assert_eq!(std::fs::read(&f).unwrap(), before);
    // --dry-run writes nothing.
    let out = d.join("dry.pdf");
    let rep = json(&["rotate", fs, "-o", s(&out), "--dry-run"]);
    assert_eq!(rep["dry_run"], true);
    assert!(!out.exists());
    // --in-place replaces it.
    let copy = d.join("copy.pdf");
    std::fs::copy(&f, &copy).unwrap();
    ok(&["metadata", "set", s(&copy), "--title", "In place", "--in-place"]);
    assert_eq!(json(&["metadata", "get", s(&copy)])["title"], "In place");
    // Errors: codes, exit statuses, hints.
    let o = run(&["info", "/nonexistent.pdf", "--json"]);
    assert_eq!(o.status.code(), Some(3));
    let o = run(&["text", fs, "-p", "9", "--json"]);
    assert_eq!(o.status.code(), Some(2));
    let err: serde_json::Value = serde_json::from_slice(&o.stderr).unwrap();
    assert_eq!(err["error"]["code"], "page_out_of_range");
    let junk = d.join("junk.pdf");
    std::fs::write(&junk, b"not a pdf").unwrap();
    assert_eq!(run(&["info", s(&junk)]).status.code(), Some(4));
    // Many files: one bad file is reported, the rest still print.
    let o = run(&["info", fs, s(&junk), fs, "--json", "--no-analysis"]);
    assert_eq!(o.status.code(), Some(4));
    assert_eq!(String::from_utf8(o.stdout).unwrap().lines().count(), 2);
    // Globs.
    let g = json_lines(&["info", &format!("{}/fix*.pdf", d.display()), "--no-analysis"]);
    assert_eq!(g.len(), 1);
}

#[test]
fn export_markdown_and_text() {
    let d = tmp("export");
    let f = fixture(&d);
    let f = s(&f);
    // To stdout: Markdown, the title a heading.
    let md = ok(&["export", f, "--to", "md"]);
    assert!(md.contains("# Hello World") && md.contains("Page two"), "{md}");
    // To a file, with the report; the input is never overwritten.
    let out = d.join("out.md");
    let rep = json(&["export", f, "--to", "md", "-o", s(&out)]);
    assert_eq!(rep["schema"], "reader.export/1");
    assert_eq!(rep["output"], s(&out));
    assert_eq!(rep["pages"].as_array().unwrap().len(), 3);
    assert!(std::fs::read_to_string(&out).unwrap().contains("Hello World"));
    let refused = run(&["export", f, "--to", "md", "-o", f]);
    assert!(!refused.status.success());
    // --json without -o: the text in the report.
    let txt = json(&["export", f, "--to", "txt", "-p", "2", "--text-mode", "lines"]);
    assert!(txt["content"].as_str().unwrap().contains("Page two"), "{txt}");
    let sc = json(&["schema", "export"]);
    assert!(sc["properties"]["blocks"].is_object(), "{sc}");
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

#[test]
fn corpus_smoke() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    if !corpus.join("attention.pdf").exists() {
        eprintln!("corpus/ missing; skipped");
        return;
    }
    let a = corpus.join("attention.pdf");
    let a = s(&a);
    let d = tmp("corpus");
    // Split then merge gives the same pages back, text and all.
    ok(&["split", a, "--every", "4", "-o", s(&d.join("a-{n}.pdf"))]);
    let parts: Vec<String> = (1..=4).map(|i| s(&d.join(format!("a-{i}.pdf"))).to_string()).collect();
    let mut args = vec!["merge"];
    args.extend(parts.iter().map(String::as_str));
    let m = d.join("m.pdf");
    args.extend(["-o", s(&m)]);
    ok(&args);
    assert_eq!(text_of(s(&m)), text_of(a));
    assert_eq!(json(&["outline", s(&m)])["count"], json(&["outline", a])["count"]);
    qpdf_check(s(&m));
    let f1040 = corpus.join("f1040.pdf");
    if f1040.exists() {
        let mm = d.join("forms.pdf");
        ok(&["merge", s(&f1040), s(&f1040), "-o", s(&mm)]);
        let n = json(&["forms", s(&f1040)])["count"].as_u64().unwrap();
        assert_eq!(json(&["forms", s(&mm)])["count"].as_u64().unwrap(), 2 * n);
        qpdf_check(s(&mm));
    }
    // A damaged page tree (cyclic) is rebuilt on rewrite: the output is sound.
    let cyclic = corpus.join("bench/broken/cyclic_page_tree.pdf");
    if cyclic.exists() {
        let out = d.join("cyclic.pdf");
        ok(&["rotate", s(&cyclic), "-o", s(&out)]);
        qpdf_check(s(&out));
    }
    // Broken files fail cleanly (no panics, a known exit status).
    let broken = corpus.join("bench/broken");
    if let Ok(rd) = std::fs::read_dir(&broken) {
        for e in rd.flatten() {
            let p = e.path();
            for cmd in [&["info"][..], &["fonts"], &["annotations"], &["images", "--no-placements"]] {
                let mut args = cmd.to_vec();
                args.push(s(&p));
                let o = run(&args);
                assert!(matches!(o.status.code(), Some(0 | 2 | 3 | 4 | 5 | 6)), "{args:?}: {:?} {}", o.status, String::from_utf8_lossy(&o.stderr));
            }
        }
    }
}

/// Annotations the editor writes (reader-ops) read back through `annotations`, the text under a
/// highlight included, and the file passes qpdf.
#[test]
fn editor_annotations_read_back() {
    use reader_ops::edit::annots::{Markup, Shape, stamp};
    use reader_ops::edit::{Op, SaveOptions};
    let d = tmp("markup");
    let f = fixture(&d);
    let words = &json_lines(&["words", s(&f), "-p", "1"])[0]["words"];
    let bbox = |i: usize| -> [f64; 4] { serde_json::from_value(words[i]["bbox"].clone()).unwrap() };
    let mut e = reader_ops::edit::open(std::sync::Arc::new(reader_ops::Bytes::open(&f).unwrap()), None, Some(&f)).unwrap();
    let mut add = |markup: Markup| {
        let (id, date) = stamp();
        e.apply(Op::AddMarkup { page: 0, markup, id, date }).unwrap();
    };
    add(Markup { shape: Shape::Highlight(vec![bbox(1)]), color: [1.0, 0.85, 0.0], opacity: 0.4, width: 1.0, contents: Some("check the world".into()) });
    add(Markup { shape: Shape::Note([400.0, 80.0]), color: [1.0, 0.85, 0.0], opacity: 1.0, width: 1.0, contents: Some("a note".into()) });
    add(Markup { shape: Shape::Ink(vec![vec![[80.0, 300.0], [120.0, 320.0]]]), color: [0.0, 0.0, 0.0], opacity: 1.0, width: 2.0, contents: None });
    for shape in [Shape::Underline(vec![bbox(0)]), Shape::StrikeOut(vec![bbox(2)]), Shape::Square([300.0, 300.0, 400.0, 380.0]), Shape::Arrow([300.0, 450.0], [420.0, 400.0])] {
        add(Markup { shape, color: [0.9, 0.1, 0.1], opacity: 1.0, width: 1.5, contents: None });
    }
    let out = d.join("marked.pdf");
    let report = e.save(&out, false, &SaveOptions::default()).unwrap();
    assert_eq!(report.mode, "incremental");
    qpdf_check(s(&out));
    let ann = json(&["annotations", s(&out), "-p", "1"]);
    let list = ann["annotations"].as_array().unwrap();
    let mine: Vec<&serde_json::Value> = list.iter().filter(|a| a["subtype"] == "Highlight" && a["contents"] == "check the world").collect();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0]["text"], "World");
    assert!(list.iter().any(|a| a["subtype"] == "Text" && a["contents"] == "a note"));
    for t in ["Ink", "Underline", "StrikeOut", "Square", "Line"] {
        assert!(list.iter().any(|a| a["subtype"] == t && a["appearance"] == true), "{t}");
    }
}
