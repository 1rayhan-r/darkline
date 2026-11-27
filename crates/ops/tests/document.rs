//! The document-wide edits the app offers: compressing (lossless, and images), encrypting and
//! removing a password, properties kept in step with XMP, stamp and number labels.

use reader_core::{Document, ErrorKind};
use reader_ops::Bytes;
use reader_ops::edit::{self, EditDoc, EncryptOptions, Method, Numbering, Op, SaveMode, SaveOptions};
use reader_ops::inspect::Inspector;
use std::sync::Arc;

const XMP: &str = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?><x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title><rdf:Alt><rdf:li xml:lang="x-default">Old</rdf:li></rdf:Alt></dc:title></rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end="w"?>"#;

/// Two pages whose content streams are stored uncompressed and repeat, an info dictionary and
/// an XMP packet.
fn doc() -> Vec<u8> {
    let content = "BT /F1 12 Tf 72 720 Td (The same line, again and again.) Tj ET\n".repeat(200);
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R /Metadata 8 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 612 792] >>".into(),
        "<< /Type /Page /Parent 2 0 R /Contents 5 0 R /Resources << /Font << /F1 7 0 R >> >> >>".into(),
        "<< /Type /Page /Parent 2 0 R /Contents 6 0 R /Resources << /Font << /F1 7 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len() + 1),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len() + 1),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        format!("<< /Type /Metadata /Subtype /XML /Length {} >>\nstream\n{XMP}\nendstream", XMP.len() + 1),
        "<< /Title (Old) /Producer (Hand) /CreationDate (D:20240501120000Z) >>".into(),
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
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R /Info 9 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

fn open(b: &[u8], password: Option<&str>) -> reader_core::Result<EditDoc> {
    edit::open(Arc::new(Bytes::Owned(b.to_vec())), password, None)
}

#[test]
fn compressing_is_lossless_and_smaller() {
    let base = doc();
    let d = open(&base, None).unwrap();
    let out = d.to_bytes(&edit::compress::options()).unwrap();
    assert!(out.len() * 4 < base.len(), "{} -> {}", base.len(), out.len());
    let (a, b) = (Document::from_bytes(base, None).unwrap(), Document::from_bytes(out, None).unwrap());
    assert_eq!(a.page_count(), b.page_count());
    for p in 0..a.page_count() {
        assert_eq!(a.text_page(p).unwrap().text(), b.text_page(p).unwrap().text());
    }
}

fn encrypt(password: &str) -> SaveOptions {
    let e = EncryptOptions {
        user_password: password.into(),
        owner_password: password.into(),
        method: Method::Aes256,
        print: true,
        print_high_quality: true,
        modify: true,
        copy: true,
        annotate: true,
        fill_forms: true,
        accessibility: true,
        assemble: true,
        encrypt_metadata: true,
    };
    SaveOptions { mode: SaveMode::Rewrite, encrypt: Some(e), ..Default::default() }
}

#[test]
fn a_password_goes_on_and_comes_off() {
    let base = doc();
    let locked = open(&base, None).unwrap().to_bytes(&encrypt("s3cret ü")).unwrap();
    assert!(!locked.windows(10).any(|w| w == b"again and "), "content readable in the encrypted file");
    assert_eq!(Document::from_bytes(locked.clone(), None).err().map(|e| e.kind), Some(ErrorKind::Encrypted));
    assert_eq!(Document::from_bytes(locked.clone(), Some("wrong")).err().map(|e| e.kind), Some(ErrorKind::Encrypted));
    let d = open(&locked, Some("s3cret ü")).unwrap();
    assert!(d.source(0).trailer.encrypted);
    // Edits to an encrypted document save encrypted again, with the same password.
    let mut e = d.clone();
    e.apply(Op::Rotate { pages: vec![0], degrees: 90, absolute: false }).unwrap();
    let again = e.to_bytes(&encrypt("s3cret ü")).unwrap();
    assert_eq!(Document::from_bytes(again, Some("s3cret ü")).unwrap().page_count(), 2);
    // Removing it: a plain rewrite.
    let open_again = d.to_bytes(&SaveOptions { mode: SaveMode::Rewrite, ..Default::default() }).unwrap();
    let plain = Document::from_bytes(open_again, None).unwrap();
    assert!(plain.text_page(0).unwrap().text().contains("again and again"));
}

#[test]
fn properties_change_in_the_info_dictionary_and_the_xmp() {
    let base = doc();
    let mut d = open(&base, None).unwrap();
    let changes = vec![("title".to_string(), Some("New title".to_string())), ("author".into(), Some("Ada Lovelace".into())), ("modification_date".into(), Some("now".into()))];
    d.apply(Op::SetMetadata { changes, clear: false, strip_xmp: false }).unwrap();
    let saved = d.to_bytes(&SaveOptions::default()).unwrap();
    assert!(saved.starts_with(&base), "properties are an incremental update");
    let e = open(&saved, None).unwrap();
    let m = edit::get_metadata(&e, true);
    assert_eq!((m.title.as_deref(), m.author.as_deref(), m.producer.as_deref()), (Some("New title"), Some("Ada Lovelace"), Some("Hand")));
    assert!(m.modification_date.is_some() && m.creation_date.as_deref() == Some("2024-05-01T12:00:00Z"));
    let x = m.xmp.unwrap();
    assert!(x.contains(">New title</rdf:li>") && !x.contains(">Old<"), "{x}");
    assert!(x.contains("<rdf:li>Ada Lovelace</rdf:li>") && x.contains("<xmp:ModifyDate>"));
    // The renderer's reading (the CLI's info) is the same.
    assert_eq!(Document::from_bytes(saved.clone(), None).unwrap().info().title.as_deref(), Some("New title"));
    // Clearing a field takes it out of the file: a rewrite, without the old title anywhere.
    let mut f = open(&saved, None).unwrap();
    f.apply(Op::SetMetadata { changes: vec![("title".into(), None)], clear: false, strip_xmp: false }).unwrap();
    let cleared = f.to_bytes(&SaveOptions::default()).unwrap();
    assert!(!cleared.starts_with(&base) && edit::get_metadata(&open(&cleared, None).unwrap(), false).title.is_none());
    assert!(!cleared.windows(9).any(|w| w == b"New title"));
}

/// Saving what wasn't changed appends nothing (an empty update would be a damaged file).
#[test]
fn an_unchanged_save_appends_nothing() {
    let base = doc();
    let d = open(&base, None).unwrap();
    assert_eq!(d.to_bytes(&SaveOptions::default()).unwrap(), base);
    let dir = std::env::temp_dir().join(format!("reader-unchanged-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("a.pdf");
    std::fs::write(&p, &base).unwrap();
    let d = edit::open(std::sync::Arc::new(Bytes::open(&p).unwrap()), None, Some(&p)).unwrap();
    d.save(&p, true, &SaveOptions::default()).unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), base);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn labels() {
    assert_eq!(edit::stamp_labels("{file}: {page} of {pages}", &[0, 2], 3, "a"), [(0, "a: 1 of 3".to_string()), (2, "a: 3 of 3".to_string())]);
    let bates = Numbering { format: "{n}".into(), start: 41, bates: Some(("ACME-".into(), 6)) };
    assert_eq!(edit::number_labels(&bates, &[1, 2], 3), [(1, "ACME-000041".to_string()), (2, "ACME-000042".to_string())]);
    let pages = Numbering { format: "Page {n} of {pages}".into(), start: 1, bates: None };
    assert_eq!(edit::number_labels(&pages, &[0], 9)[0].1, "Page 1 of 9");
}

/// A scan from the corpus: its images re-encoded smaller, still opening with every page.
#[test]
fn scanned_images_recompress() {
    let Ok(path) = std::env::var("READER_CORPUS").map(|c| std::path::Path::new(&c).join("scan_harryallen.pdf")) else { return };
    let Ok(bytes) = Bytes::open(&path) else { return };
    let bytes = Arc::new(bytes);
    let insp = Inspector::open(bytes.clone(), None).unwrap();
    let mut d = edit::open(bytes.clone(), None, None).unwrap();
    let (n, saved) = edit::compress::recompress_images(&insp, &bytes, &mut d, 72.0, 70, 0).unwrap();
    assert!(n > 0 && saved > 0, "{n} images, {saved} bytes");
    let out = d.to_bytes(&edit::compress::options()).unwrap();
    assert!((out.len() as u64) < bytes.as_ref().as_ref().len() as u64);
    assert_eq!(Document::from_bytes(out, None).unwrap().page_count(), insp.page_count());
}
