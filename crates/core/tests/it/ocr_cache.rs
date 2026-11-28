//! The on-disk OCR cache: hits skip the recogniser, a different file or recogniser misses,
//! a damaged entry is redone, and the folder stays under its bound.
#![cfg(feature = "ocr")]

use reader_core::{Bitmap, CancelToken, Document, OcrCache, OcrLine, OcrPage, OcrParams, OcrWord, Quad, Rect, Recognizer, Result};
use std::sync::atomic::{AtomicUsize, Ordering};

/// A one-page PDF; `label` makes files with different bytes.
fn pdf(label: &str) -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Label ({label}) >>"),
        "<< /Length 0 >>\nstream\n\nendstream".to_string(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
    for o in offs {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).bytes());
    out
}

struct Fake {
    calls: AtomicUsize,
    id: &'static str,
}

impl Recognizer for Fake {
    fn recognize(&self, _image: &Bitmap, _cancel: &CancelToken) -> Result<OcrPage> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let w = OcrWord { text: "cached".into(), quad: Quad::from_rect(Rect::new(10.0, 10.0, 60.0, 22.0)), confidence: 0.9 };
        Ok(OcrPage { lines: vec![OcrLine { words: vec![w], ..Default::default() }], engine: self.id.into(), ..Default::default() })
    }
    fn cache_id(&self) -> Option<String> {
        Some(self.id.into())
    }
}

fn force() -> OcrParams {
    OcrParams { force: true, dpi: 72.0 }
}

fn dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("reader-ocr-cache-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn hits_skip_recognition_and_changes_miss() {
    let cache = OcrCache::new(dir("hits"), 1 << 20);
    let a = Fake { calls: AtomicUsize::new(0), id: "engine-a/1" };
    let c = CancelToken::new();
    let doc = Document::from_bytes(pdf("one"), None).unwrap();
    let first = doc.recognize_cached(0, &a, force(), Some(&cache), &c).unwrap();
    assert_eq!(a.calls.load(Ordering::SeqCst), 1);
    // The same file opened again: read from disk, the recogniser isn't called.
    let doc2 = Document::from_bytes(pdf("one"), None).unwrap();
    let again = doc2.recognize_cached(0, &a, force(), Some(&cache), &c).unwrap();
    assert_eq!(a.calls.load(Ordering::SeqCst), 1);
    assert_eq!(again.lines, first.lines);
    assert!(doc2.text_page(0).unwrap().text().contains("cached"));
    // Different bytes, settings or recogniser: recognised again.
    let other = Document::from_bytes(pdf("two"), None).unwrap();
    other.recognize_cached(0, &a, force(), Some(&cache), &c).unwrap();
    assert_eq!(a.calls.load(Ordering::SeqCst), 2);
    let doc3 = Document::from_bytes(pdf("one"), None).unwrap();
    doc3.recognize_cached(0, &a, OcrParams { force: true, dpi: 100.0 }, Some(&cache), &c).unwrap();
    assert_eq!(a.calls.load(Ordering::SeqCst), 3);
    let b = Fake { calls: AtomicUsize::new(0), id: "engine-a/2" };
    Document::from_bytes(pdf("one"), None).unwrap().recognize_cached(0, &b, force(), Some(&cache), &c).unwrap();
    assert_eq!(b.calls.load(Ordering::SeqCst), 1);
    // No cache: always recognised.
    Document::from_bytes(pdf("one"), None).unwrap().recognize_cached(0, &a, force(), None, &c).unwrap();
    assert_eq!(a.calls.load(Ordering::SeqCst), 4);
    let _ = std::fs::remove_dir_all(cache.dir());
}

#[test]
fn damaged_entries_are_redone_never_trusted() {
    let cache = OcrCache::new(dir("damaged"), 1 << 20);
    let a = Fake { calls: AtomicUsize::new(0), id: "engine" };
    let c = CancelToken::new();
    Document::from_bytes(pdf("x"), None).unwrap().recognize_cached(0, &a, force(), Some(&cache), &c).unwrap();
    let entry = std::fs::read_dir(cache.dir()).unwrap().flatten().find(|e| e.path().extension().is_some_and(|x| x == "json")).unwrap().path();
    let good = std::fs::read_to_string(&entry).unwrap();
    for bad in [good.replace("cached", "cachex"), good[..good.len() / 2].to_string(), String::new(), "{}".to_string()] {
        std::fs::write(&entry, bad).unwrap();
        let before = a.calls.load(Ordering::SeqCst);
        let got = Document::from_bytes(pdf("x"), None).unwrap().recognize_cached(0, &a, force(), Some(&cache), &c).unwrap();
        assert_eq!(a.calls.load(Ordering::SeqCst), before + 1, "a damaged entry was trusted");
        assert_eq!(got.lines[0].words[0].text, "cached");
    }
    let _ = std::fs::remove_dir_all(cache.dir());
}

#[test]
fn stays_under_its_bound() {
    let cache = OcrCache::new(dir("bound"), 4096);
    let a = Fake { calls: AtomicUsize::new(0), id: "engine" };
    let c = CancelToken::new();
    for i in 0..40 {
        Document::from_bytes(pdf(&format!("doc{i}")), None).unwrap().recognize_cached(0, &a, force(), Some(&cache), &c).unwrap();
    }
    let total: u64 = std::fs::read_dir(cache.dir()).unwrap().flatten().map(|e| e.metadata().unwrap().len()).sum();
    assert!(total <= 4096, "{total} bytes");
    // The newest entry is kept.
    Document::from_bytes(pdf("doc39"), None).unwrap().recognize_cached(0, &a, force(), Some(&cache), &c).unwrap();
    assert_eq!(a.calls.load(Ordering::SeqCst), 40);
    let _ = std::fs::remove_dir_all(cache.dir());
}

#[test]
fn a_hash_in_the_background_is_never_waited_for_and_still_fills_the_cache() {
    let cache = OcrCache::new(dir("background"), 1 << 20);
    let a = Fake { calls: AtomicUsize::new(0), id: "engine" };
    let c = CancelToken::new();
    // Hashing in the background: the page is recognised whether or not the hash is in yet...
    let doc = Document::from_bytes(pdf("bg"), None).unwrap();
    doc.hash_file_in_background();
    doc.recognize_cached(0, &a, force(), Some(&cache), &c).unwrap();
    assert_eq!(a.calls.load(Ordering::SeqCst), 1);
    // ...and once it is, results go into the cache, so the same file opened again reads them.
    for _ in 0..200 {
        if Document::from_bytes(pdf("bg"), None).unwrap().recognize_cached(0, &a, force(), Some(&cache), &c).is_ok() && std::fs::read_dir(cache.dir()).is_ok_and(|d| d.count() > 0) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let before = a.calls.load(Ordering::SeqCst);
    Document::from_bytes(pdf("bg"), None).unwrap().recognize_cached(0, &a, force(), Some(&cache), &c).unwrap();
    assert_eq!(a.calls.load(Ordering::SeqCst), before, "the cache wasn't filled");
    let _ = std::fs::remove_dir_all(cache.dir());
}

/// `pdf(label)` encrypted (AES-256) with `password` to open it (none: opens without one), as
/// reader-ops writes it.
fn encrypted(label: &str, password: &str) -> Vec<u8> {
    use reader_ops::edit::{EncryptOptions, Method, SaveMode, SaveOptions};
    let doc = reader_ops::edit::open(std::sync::Arc::new(reader_ops::Bytes::Owned(pdf(label))), None, None).unwrap();
    let e = EncryptOptions { user_password: password.into(), owner_password: "owner".into(), method: Method::Aes256, print: true, print_high_quality: true, modify: true, copy: true, annotate: true, fill_forms: true, accessibility: true, assemble: true, encrypt_metadata: true };
    doc.to_bytes(&SaveOptions { mode: SaveMode::Rewrite, encrypt: Some(e), ..Default::default() }).unwrap()
}

fn entries(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect()
}

/// H-5 ((security audit)): the text recognised in an encrypted document (with or without
/// a password to open it) never goes to the cache on disk, where it would be readable without it.
#[test]
fn an_encrypted_documents_text_is_never_cached() {
    let d = dir("encrypted");
    let cache = OcrCache::new(&d, 1 << 20);
    let a = Fake { calls: AtomicUsize::new(0), id: "engine-a/1" };
    let c = CancelToken::new();
    for pw in ["pw", ""] {
        let doc = Document::from_bytes(encrypted("secret", pw), if pw.is_empty() { None } else { Some(pw) }).unwrap();
        let page = doc.recognize_cached(0, &a, force(), Some(&cache), &c).unwrap();
        assert!(!page.lines.is_empty(), "recognised");
    }
    assert_eq!(a.calls.load(Ordering::SeqCst), 2);
    assert!(entries(&d).is_empty(), "cached: {:?}", entries(&d));
    let _ = std::fs::remove_dir_all(&d);
}

/// H-5: the cache's folder and entries are this user's only.
#[cfg(unix)]
#[test]
fn the_cache_is_this_users_only() {
    use std::os::unix::fs::PermissionsExt;
    let d = dir("private").join("ocr");
    let cache = OcrCache::new(&d, 1 << 20);
    let a = Fake { calls: AtomicUsize::new(0), id: "engine-a/1" };
    Document::from_bytes(pdf("private"), None).unwrap().recognize_cached(0, &a, force(), Some(&cache), &CancelToken::new()).unwrap();
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&d), 0o700, "the cache folder");
    let files = entries(&d);
    assert_eq!(files.len(), 1);
    assert_eq!(mode(&files[0]), 0o600, "a cache entry");
    let _ = std::fs::remove_dir_all(d.parent().unwrap());
}

/// H-5: an entry is written to a temporary file first; a symlink planted at its name leads
/// nowhere.
#[cfg(unix)]
#[test]
fn a_symlink_at_the_caches_temporary_path_is_never_followed() {
    let d = dir("symlink");
    std::fs::create_dir_all(&d).unwrap();
    let victim = d.with_extension("victim");
    std::fs::write(&victim, b"the victim's file").unwrap();
    let key = "0123456789abcdef";
    std::os::unix::fs::symlink(&victim, d.join(format!("{key}.{}.tmp", std::process::id()))).unwrap();
    let w = OcrWord { text: "cached".into(), quad: Quad::from_rect(Rect::new(10.0, 10.0, 60.0, 22.0)), confidence: 0.9 };
    OcrCache::new(&d, 1 << 20).put(key, &OcrPage { lines: vec![OcrLine { words: vec![w], ..Default::default() }], ..Default::default() });
    assert!(std::fs::read(&victim).unwrap() == b"the victim's file", "the cache wrote through a planted symlink");
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::remove_file(&victim);
}
