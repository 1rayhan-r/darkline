//! The recovery journal: unsaved operations kept, read back and replayed to the same document;
//! a changed or damaged file noticed; saves that never leave a torn file.

use reader_ops::Bytes;
use reader_ops::edit::annots::{self, Markup, Shape};
use reader_ops::edit::journal::{self, Fit, Journal};
use reader_ops::edit::picture::ImageData;
use reader_ops::edit::sign::{Ink, Signature};
use reader_ops::edit::{self, Anchor, EditDoc, Op, Pick, SaveOptions, StampFont, StampSpec};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn tiny(title: &str) -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 200 300] >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /Contents 5 0 R >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /Contents 5 0 R >>".to_string(),
        "<< /Length 0 >>\nstream\n\nendstream".to_string(),
        format!("<< /Title ({title}) >>"),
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
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R /Info 6 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

/// The bytes with the trailer's /ID (fresh at every write) taken out.
fn without_id(mut b: Vec<u8>) -> Vec<u8> {
    if let Some(i) = b.windows(4).rposition(|w| w == b"/ID[")
        && let Some(j) = b[i..].iter().position(|c| *c == b']')
    {
        b.drain(i..i + j + 1);
    }
    b
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("reader-journal-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn open(path: &Path) -> EditDoc {
    edit::open(Arc::new(Bytes::open(path).unwrap()), None, Some(path)).unwrap()
}

fn spec() -> StampSpec {
    StampSpec { font: StampFont::Helvetica, size: 12.0, color: [1.0, 0.0, 0.0], opacity: 1.0, rotate: 0.0, anchor: Anchor::Bottom, margin: 18.0, offset: (0.0, 0.0), under: false }
}

/// A session with many kinds of edit, over `path` and `other` (pages inserted from it) and a
/// blank page made in memory.
fn session(path: &Path, other: &Path) -> EditDoc {
    let mut d = open(path);
    let k = d.add_source(Arc::new(edit::source(Arc::new(Bytes::open(other).unwrap()), None, Some(other), 1).unwrap()));
    let blank = edit::source(Arc::new(Bytes::Owned(tiny("Blank"))), None, None, 2).unwrap();
    let b = d.add_source(Arc::new(blank));
    d.apply(Op::Rotate { pages: vec![0], degrees: 90, absolute: false }).unwrap();
    let (id, date) = annots::stamp();
    d.apply(Op::AddMarkup { page: 1, markup: Markup { shape: Shape::Ink(vec![vec![[10.0, 10.0], [50.0, 60.0]]]), color: [0.0, 0.0, 1.0], opacity: 1.0, width: 2.0, contents: Some("ünïcode note".into()) }, id, date }).unwrap();
    d.apply(Op::Stamp { items: vec![(0, "Draft".into())], spec: spec() }).unwrap();
    d.apply(Op::SetMetadata { changes: vec![("title".into(), Some("Journaled".into()))], clear: false, strip_xmp: false }).unwrap();
    let mut picks = d.picks();
    picks.insert(1, Pick { source: k, page: 1, rotate: 0 });
    picks.push(Pick { source: b, page: 0, rotate: 0 });
    d.apply(Op::SetPages { picks, options: Default::default() }).unwrap();
    d
}

#[test]
fn a_journal_brings_the_same_document_back() {
    let w = dir("same");
    let (path, other) = (w.join("a.pdf"), w.join("b.pdf"));
    std::fs::write(&path, tiny("A")).unwrap();
    std::fs::write(&other, tiny("B")).unwrap();
    let d = session(&path, &other);
    let j = Journal::of(&d, 0).unwrap();
    let file = j.write(&w.join("recovery")).unwrap();
    assert_eq!(journal::list(&w.join("recovery")), vec![file.clone()]);
    let back = Journal::read(&file).unwrap();
    assert_eq!(back.ops.len(), d.history().len());
    assert_eq!(back.fit(), Fit::Same);
    let mut r = back.open(None).unwrap();
    assert_eq!(back.replay(&mut r), (d.history().len(), None));
    // The same edits, the same bytes; and they're undoable.
    let o = SaveOptions::default();
    assert_eq!(without_id(r.to_bytes(&o).unwrap()), without_id(d.to_bytes(&o).unwrap()));
    assert!(r.can_undo());
    journal::remove(&w.join("recovery"), &path).unwrap();
    assert!(journal::list(&w.join("recovery")).is_empty());
    let _ = std::fs::remove_dir_all(&w);
}

#[test]
fn outline_and_resize_edits_survive_the_journal() {
    use reader_ops::edit::outline::{Entry, Target, View};
    use reader_ops::pdf::Obj;
    let w = dir("outline");
    let path = w.join("a.pdf");
    std::fs::write(&path, tiny("A")).unwrap();
    let mut d = open(&path);
    d.apply(Op::Resize { pages: vec![1], size: [300.0, 400.0], fit: edit::crop::Fit::Scale }).unwrap();
    let kept = Target::Kept { key: b"Dest".to_vec(), value: Obj::Array(vec![Obj::Int(0), Obj::Name(b"Fit".to_vec())]), page: Some(0), top: None };
    let child = Entry { title: "Zwei".into(), target: Target::Page(View { page: 1, left: None, top: Some(250.0), zoom: None }), ..Default::default() };
    let items = vec![Entry { title: "Eins ü".into(), target: kept, open: true, children: vec![child], style: vec![(b"C".to_vec(), Obj::Array(vec![Obj::Real(1.0), Obj::Real(0.0), Obj::Real(0.0)]))], id: None }];
    d.apply(Op::SetOutline { items }).unwrap();
    let back = Journal::decode(&Journal::of(&d, 0).unwrap().encode()).unwrap();
    assert_eq!(back.ops.len(), 2);
    let mut r = back.open(None).unwrap();
    assert_eq!(back.replay(&mut r), (2, None));
    let o = SaveOptions::default();
    assert_eq!(without_id(r.to_bytes(&o).unwrap()), without_id(d.to_bytes(&o).unwrap()));
    let _ = std::fs::remove_dir_all(&w);
}

#[test]
fn binary_data_survives_the_journal() {
    let w = dir("binary");
    let path = w.join("a.pdf");
    std::fs::write(&path, tiny("A")).unwrap();
    let mut j = Journal::of(&open(&path), 0).unwrap();
    let png: Vec<u8> = (0..=255).collect();
    let sig = Signature { ink: Ink::Image { png: png.clone() }, size: [100.0, 40.0], color: [0.0; 3] };
    j.ops.push(Op::AddSignature { page: 0, rect: [10.0, 10.0, 110.0, 50.0], sig, id: "s1".into(), date: "D:2026".into() });
    j.ops.push(Op::AddImage { page: 0, rect: [0.0, 0.0, 10.0, 10.0], image: ImageData { name: "x.jpg".into(), bytes: Arc::new(png.clone()) }, id: "i1".into() });
    let back = Journal::decode(&j.encode()).unwrap();
    match &back.ops[0] {
        Op::AddSignature { sig, .. } => assert_eq!(sig.ink, Ink::Image { png: png.clone() }),
        other => panic!("{other:?}"),
    }
    match &back.ops[1] {
        Op::AddImage { image, .. } => assert_eq!(*image.bytes, png),
        other => panic!("{other:?}"),
    }
    let _ = std::fs::remove_dir_all(&w);
}

#[test]
fn an_encrypted_document_is_never_journaled() {
    let w = dir("encrypted");
    let path = w.join("locked.pdf");
    let d = open(&{
        let plain = w.join("plain.pdf");
        std::fs::write(&plain, tiny("Secret")).unwrap();
        plain
    });
    let o = SaveOptions { encrypt: Some(edit::EncryptOptions {
            user_password: "pw".into(),
            owner_password: "pw".into(),
            method: edit::Method::Aes256,
            print: true,
            print_high_quality: true,
            modify: true,
            copy: true,
            annotate: true,
            fill_forms: true,
            accessibility: true,
            assemble: true,
            encrypt_metadata: true,
        }), ..Default::default() };
    d.save(&path, false, &o).unwrap();
    let mut d = edit::open(Arc::new(Bytes::open(&path).unwrap()), Some("pw"), Some(&path)).unwrap();
    d.apply(Op::SetMetadata { changes: vec![("title".into(), Some("typed secret".into()))], clear: false, strip_xmp: false }).unwrap();
    assert!(!journal::allowed(&d));
    assert!(Journal::of(&d, 0).is_err());
    let _ = std::fs::remove_dir_all(&w);
}

#[test]
fn a_damaged_journal_is_refused() {
    let w = dir("damaged");
    let path = w.join("a.pdf");
    std::fs::write(&path, tiny("A")).unwrap();
    let mut d = open(&path);
    d.apply(Op::Rotate { pages: vec![1], degrees: 180, absolute: false }).unwrap();
    let bytes = Journal::of(&d, 0).unwrap().encode();
    assert!(Journal::decode(&bytes).is_ok());
    for cut in [1, bytes.len() / 2, bytes.len() - 1] {
        assert!(Journal::decode(&bytes[..cut]).is_err(), "cut at {cut}");
    }
    let mut flipped = bytes.clone();
    let i = flipped.len() - 10;
    flipped[i] ^= 1;
    assert!(Journal::decode(&flipped).is_err());
    let _ = std::fs::remove_dir_all(&w);
}

#[test]
fn a_file_changed_since_is_noticed() {
    let w = dir("changed");
    let path = w.join("a.pdf");
    std::fs::write(&path, tiny("A")).unwrap();
    let mtime = std::fs::metadata(&path).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as i128;
    let mut d = open(&path);
    d.apply(Op::Rotate { pages: vec![0], degrees: 90, absolute: false }).unwrap();
    let j = Journal::of(&d, mtime).unwrap();
    assert_eq!(j.fit(), Fit::Same);
    // Another program saves over it. On Windows the open document's mapping refuses a write in
    // place (ERROR_USER_MAPPED_FILE), so it's replaced as editors save: a new file renamed over it.
    if cfg!(windows) {
        std::fs::write(w.join("new"), tiny("Changed")).unwrap();
        std::fs::rename(w.join("new"), &path).unwrap();
    } else {
        std::fs::write(&path, tiny("Changed")).unwrap();
    }
    assert!(matches!(j.fit(), Fit::Changed(_)), "{:?}", j.fit());
    std::fs::remove_file(&path).unwrap();
    assert_eq!(j.fit(), Fit::Missing);
    let _ = std::fs::remove_dir_all(&w);
}

#[test]
fn a_save_onto_a_file_changed_on_disk_is_refused() {
    let w = dir("refused");
    let path = w.join("a.pdf");
    std::fs::write(&path, tiny("A")).unwrap();
    let mut d = open(&path);
    d.apply(Op::Rotate { pages: vec![0], degrees: 90, absolute: false }).unwrap();
    // Another program saved over it meanwhile (as editors do: a new file renamed over it).
    let other = tiny("Z");
    std::fs::write(w.join("new"), &other).unwrap();
    std::fs::rename(w.join("new"), &path).unwrap();
    assert!(d.save(&path, true, &SaveOptions::default()).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), other, "the file is left as it was");
    assert_eq!(std::fs::read_dir(&w).unwrap().count(), 1, "no temporary file is left");
    let _ = std::fs::remove_dir_all(&w);
}

/// The read-back a save does before it replaces the file: a whole file passes, an append torn
/// anywhere or a rewrite cut short doesn't.
#[test]
fn torn_writes_fail_the_read_back() {
    use reader_ops::pdf::Source;
    let check = |b: &[u8], pages| Source::check(Arc::new(Bytes::Owned(b.to_vec())), None, pages);
    let base = tiny("A");
    let mut d = edit::open(Arc::new(Bytes::Owned(base.clone())), None, None).unwrap();
    d.apply(Op::Rotate { pages: vec![0], degrees: 90, absolute: false }).unwrap();
    let inc = d.to_bytes(&SaveOptions::default()).unwrap();
    assert!(inc.len() > base.len() && inc.starts_with(&base));
    assert!(check(&inc, Some(2)).unwrap() as usize > base.len());
    assert!(check(&inc, Some(3)).is_err(), "a wrong page count fails");
    for cut in (base.len() + 1..inc.len() - 1).step_by(7) {
        let r = check(&inc[..cut], Some(2));
        // Torn: either refused, or (cut before the new startxref) it reads as the old file, which
        // the save tells apart by the offset of the last section.
        // Refused, or (cut before the update's first object) the old file, which the save tells
        // apart by the last section's offset.
        assert!(!matches!(r, Ok(x) if x as usize >= base.len()), "cut at {cut} of {}: {r:?}", inc.len());
    }
    let full = d.to_bytes(&SaveOptions { mode: edit::SaveMode::Rewrite, ..Default::default() }).unwrap();
    assert!(check(&full, Some(2)).is_ok());
    for cut in (20..full.len() - 1).step_by(11) {
        assert!(check(&full[..cut], Some(2)).is_err(), "a rewrite cut at {cut} of {} passed", full.len());
    }
}

#[test]
fn saves_replace_the_file_whole() {
    let w = dir("whole");
    let path = w.join("a.pdf");
    let base = tiny("A");
    std::fs::write(&path, &base).unwrap();
    let mut d = open(&path);
    d.apply(Op::Rotate { pages: vec![0], degrees: 90, absolute: false }).unwrap();
    let r = d.save(&path, true, &SaveOptions::default()).unwrap();
    assert_eq!(r.mode, "incremental", "{}", r.reason);
    let after = std::fs::read(&path).unwrap();
    assert!(after.starts_with(&base) && after.len() > base.len());
    let mut d = open(&path);
    d.apply(Op::Rotate { pages: vec![0, 1], degrees: 90, absolute: false }).unwrap();
    let r = d.save(&path, true, &SaveOptions { mode: edit::SaveMode::Rewrite, ..Default::default() }).unwrap();
    assert_eq!(r.mode, "rewrite");
    assert_eq!(open(&path).page_count(), 2);
    assert_eq!(std::fs::read_dir(&w).unwrap().count(), 1, "no temporary file is left");
    let _ = std::fs::remove_dir_all(&w);
}
