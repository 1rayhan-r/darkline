//! The outline writer: a replaced tree reads back as written (titles, targets, nesting, open
//! state), its links are the spec's (`/Parent`, `/Prev`, `/Next`, `/First`, `/Last`, `/Count`),
//! saving appends it, undo brings the old one back, and page edits carry it. Other readers check
//! it when they're there: `qpdf --check`, and PDFium (`READER_PDFIUM_LIB`). `READER_OUTLINE_OUT`
//! keeps the written file (for Preview).

use reader_core::{Document, OutlineItem};
use reader_ops::Bytes;
use reader_ops::edit::outline::{self, Entry, Target, View, indent, insert, move_between, move_row, outdent, remove};
use reader_ops::edit::{self, EditDoc, Op, Pick, SaveMode, SaveOptions};
use reader_ops::pdf::{Obj, Ref};
use std::sync::Arc;

/// Three pages (the second cropped, the third rotated) and an outline: an explicit destination,
/// a named one (closed, with a child), a link and a named action.
fn doc() -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R /Outlines 6 0 R /Dests << /two [4 0 R /FitH 500] >> /PageMode /UseOutlines >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 /MediaBox [0 0 612 792] >>",
        "<< /Type /Page /Parent 2 0 R /Resources << >> >>",
        "<< /Type /Page /Parent 2 0 R /Resources << >> /CropBox [0 92 612 792] >>",
        "<< /Type /Page /Parent 2 0 R /Resources << >> /Rotate 90 >>",
        "<< /Type /Outlines /First 7 0 R /Last 10 0 R /Count 3 >>",
        "<< /Title (One) /Parent 6 0 R /Next 8 0 R /Dest [3 0 R /XYZ 0 700 0] /C [1 0 0] /F 2 >>",
        "<< /Title (Two) /Parent 6 0 R /Prev 7 0 R /Next 9 0 R /Dest /two /First 11 0 R /Last 11 0 R /Count -1 >>",
        "<< /Title (Web) /Parent 6 0 R /Prev 8 0 R /Next 10 0 R /A << /S /URI /URI (https://example.com/) >> >>",
        "<< /Title (Next page) /Parent 6 0 R /Prev 9 0 R /A << /S /Named /N /NextPage >> >>",
        "<< /Title <FEFF0054007700EF> /Parent 8 0 R /Dest [4 0 R /Fit] >>",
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

fn open(b: &[u8]) -> EditDoc {
    edit::open(Arc::new(Bytes::Owned(b.to_vec())), None, None).unwrap()
}

fn titles(items: &[Entry]) -> Vec<(usize, String)> {
    outline::flatten(items).into_iter().map(|(d, e)| (d, e.title.clone())).collect()
}

fn core_flat(items: &[OutlineItem]) -> Vec<(usize, String, Option<usize>, Option<i32>)> {
    let mut v = Vec::new();
    OutlineItem::walk(items, &mut v, 0);
    v.into_iter().map(|(d, i)| (d, i.title.clone(), i.page, i.top.map(|t| t.round() as i32))).collect()
}

fn page(page: usize, top: f64) -> Target {
    Target::Page(View { page, left: Some(0.0), top: Some(top), zoom: None })
}

fn entry(title: &str, target: Target, open: bool, children: Vec<Entry>) -> Entry {
    Entry { title: title.into(), target, open, children, ..Default::default() }
}

/// Every entry's links agree with the tree: each child's `/Parent` is its parent, `/Prev` and
/// `/Next` chain the siblings from `/First` to `/Last`, `/Count` is the visible descendants
/// (negative when closed). Returns the visible count.
fn check_links(d: &EditDoc, parent: Ref, depth: usize) -> i64 {
    let p = d.get_dict(parent).unwrap();
    let (Some(first), Some(last)) = (p.get(b"First").and_then(|f| f.as_ref()), p.get(b"Last").and_then(|f| f.as_ref())) else {
        assert!(!p.has(b"First") && !p.has(b"Last"), "First without Last");
        return 0;
    };
    let mut cur = Some(first);
    let mut prev: Option<Ref> = None;
    let mut visible = 0;
    while let Some(r) = cur {
        let e = d.get_dict(r).unwrap();
        assert_eq!(e.get(b"Parent").and_then(|x| x.as_ref()), Some(parent), "Parent of {r:?}");
        assert_eq!(e.get(b"Prev").and_then(|x| x.as_ref()), prev, "Prev of {r:?}");
        let kids = check_links(d, r, depth + 1);
        let count = e.get(b"Count").and_then(|c| c.as_f64()).map(|c| c as i64);
        if kids > 0 {
            assert_eq!(count.map(|c| c.abs()), Some(kids), "Count of {r:?}");
        } else {
            assert!(count.is_none_or(|c| c == 0), "Count of a leaf {r:?}");
        }
        visible += 1 + if count.is_some_and(|c| c > 0) { kids } else { 0 };
        prev = Some(r);
        cur = e.get(b"Next").and_then(|x| x.as_ref());
        if cur.is_none() {
            assert_eq!(Some(r), Some(last), "Last of {parent:?}");
        }
    }
    if depth == 0 {
        assert_eq!(p.get(b"Count").and_then(|c| c.as_f64()).map(|c| c as i64).unwrap_or(0), visible, "the root's Count");
    }
    visible
}

fn outline_root(d: &EditDoc) -> Ref {
    d.catalog().unwrap().get(b"Outlines").and_then(|o| o.as_ref()).expect("an outline")
}

fn qpdf_check(bytes: &[u8], name: &str) {
    let path = std::env::temp_dir().join(format!("reader-outline-{}-{name}.pdf", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    match std::process::Command::new("qpdf").arg("--check").arg(&path).output() {
        Ok(o) => assert!(o.status.success() && !String::from_utf8_lossy(&o.stdout).contains("WARNING"), "qpdf --check: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)),
        Err(_) => eprintln!("qpdf not found: skipping its check"),
    }
    if let Some(dir) = std::env::var_os("READER_OUTLINE_OUT") {
        std::fs::copy(&path, std::path::Path::new(&dir).join(format!("{name}.pdf"))).unwrap();
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn reads_every_kind_of_entry() {
    let d = open(&doc());
    let items = outline::read(&d);
    assert_eq!(titles(&items), [(0, "One".into()), (0, "Two".into()), (1, "Twï".into()), (0, "Web".into()), (0, "Next page".into())]);
    assert_eq!(items[0].target.page(), Some(0));
    assert_eq!(items[0].target.top(), Some(92.0));
    assert_eq!(items[0].style.len(), 2);
    assert!(!items[1].open);
    // The named destination, on the cropped page (its top is the media box's).
    assert_eq!((items[1].target.page(), items[1].target.top()), (Some(1), Some(292.0)));
    assert!(matches!(&items[1].target, Target::Kept { key, .. } if key == b"Dest"));
    assert_eq!(items[2].target, Target::Uri("https://example.com/".into()));
    assert!(matches!(&items[3].target, Target::Kept { key, page: None, .. } if key == b"A"));
}

#[test]
fn an_unchanged_tree_reads_back_the_same() {
    let base = doc();
    let mut d = open(&base);
    let items = outline::read(&d);
    d.apply(Op::SetOutline { items: items.clone() }).unwrap();
    let out = d.to_bytes(&SaveOptions { mode: SaveMode::Incremental, ..Default::default() }).unwrap();
    assert!(out.starts_with(&base), "saved as an incremental update");
    let again = open(&out);
    let back = outline::read(&again);
    let strip = |v: &[Entry]| -> Vec<Entry> {
        fn s(e: &Entry) -> Entry {
            Entry { id: None, children: e.children.iter().map(s).collect(), ..e.clone() }
        }
        v.iter().map(s).collect()
    };
    assert_eq!(strip(&back), strip(&items));
    check_links(&again, outline_root(&again), 0);
    let before = core_flat(&Document::from_bytes(base, None).unwrap().outline());
    let after = core_flat(&Document::from_bytes(out.clone(), None).unwrap().outline());
    assert_eq!(before, after);
    qpdf_check(&out, "unchanged");
}

/// A tree changed the ways the sidebar changes it: renamed, moved, nested, a new entry, a new
/// destination, opened.
fn edited(items: &[Entry]) -> Vec<Entry> {
    let mut one = items[0].clone();
    one.title = "Einführung".into();
    let mut two = items[1].clone();
    two.open = true;
    two.children.push(entry("Added", page(2, 100.0), false, vec![]));
    let mut web = items[2].clone();
    web.children = vec![entry("Deep", page(1, 50.0), false, vec![entry("Deeper", Target::None, false, vec![])])];
    web.open = false;
    vec![two, one, web, items[3].clone()]
}

#[test]
fn an_edited_tree_is_linked_and_read_by_others() {
    let base = doc();
    let mut d = open(&base);
    let items = outline::read(&d);
    let new = edited(&items);
    d.apply(Op::SetOutline { items: new.clone() }).unwrap();
    // The preview shows it before saving.
    let shown = Document::from_bytes(base.clone(), None).unwrap().with_overlay(d.overlay().unwrap()).unwrap();
    let preview = core_flat(&shown.outline());
    let out = d.to_bytes(&SaveOptions { mode: SaveMode::Incremental, ..Default::default() }).unwrap();
    assert!(out.starts_with(&base));
    let again = open(&out);
    check_links(&again, outline_root(&again), 0);
    let back = outline::read(&again);
    assert_eq!(titles(&back), titles(&new));
    let flags: Vec<bool> = outline::flatten(&back).iter().map(|(_, e)| e.open).collect();
    assert_eq!(flags, [true, false, false, false, false, false, false, false]);
    assert_eq!(back[1].style, items[0].style, "colour and style carried");
    let read = core_flat(&Document::from_bytes(out.clone(), None).unwrap().outline());
    assert_eq!(read, preview);
    assert_eq!(
        read,
        [
            (0, "Two".into(), Some(1), Some(292)),
            (1, "Twï".into(), Some(1), None),
            (1, "Added".into(), Some(2), Some(100)),
            (0, "Einführung".into(), Some(0), Some(92)),
            (0, "Web".into(), None, None),
            (1, "Deep".into(), Some(1), Some(50)),
            (2, "Deeper".into(), None, None),
            (0, "Next page".into(), None, None),
        ]
    );
    // The root counts the visible entries: Two is open (3 + its 2), Web closed.
    let root = again.get_dict(outline_root(&again)).unwrap();
    assert_eq!(root.get(b"Count"), Some(&Obj::Int(6)));
    qpdf_check(&out, "edited");
    pdfium_reads(&out, &read);
}

#[test]
fn undo_and_redo_bring_each_tree_back() {
    let mut d = open(&doc());
    let items = outline::read(&d);
    d.apply(Op::SetOutline { items: edited(&items) }).unwrap();
    let second = vec![entry("Only", page(0, 0.0), false, vec![])];
    d.apply(Op::SetOutline { items: second }).unwrap();
    assert_eq!(titles(&outline::read(&d)), [(0, "Only".into())]);
    d.undo().unwrap();
    assert_eq!(titles(&outline::read(&d)), titles(&edited(&items)));
    d.undo().unwrap();
    assert_eq!(titles(&outline::read(&d)), titles(&items));
    d.redo().unwrap();
    d.redo().unwrap();
    assert_eq!(titles(&outline::read(&d)), [(0, "Only".into())]);
    // The replaced tree's objects aren't saved.
    let out = d.to_bytes(&SaveOptions { mode: SaveMode::Incremental, ..Default::default() }).unwrap();
    let tail = String::from_utf8_lossy(&out[doc().len()..]).into_owned();
    assert!(!tail.contains("Einf") && !tail.contains("Deeper"), "{tail}");
    // No outline at all.
    d.apply(Op::SetOutline { items: vec![] }).unwrap();
    assert!(outline::read(&d).is_empty());
    let out = d.to_bytes(&SaveOptions::default()).unwrap();
    assert!(Document::from_bytes(out.clone(), None).unwrap().outline().is_empty());
    qpdf_check(&out, "none");
}

#[test]
fn page_edits_carry_an_edited_outline() {
    let base = doc();
    let mut d = open(&base);
    let items = outline::read(&d);
    d.apply(Op::SetOutline { items: edited(&items) }).unwrap();
    // Delete the second page, and put the third first.
    d.apply(Op::SetPages { picks: vec![Pick { source: 0, page: 2, rotate: 0 }, Pick { source: 0, page: 0, rotate: 0 }], options: Default::default() }).unwrap();
    let out = d.to_bytes(&SaveOptions::default()).unwrap();
    let again = open(&out);
    check_links(&again, outline_root(&again), 0);
    // Entries for the deleted page go (their children take their place), the others follow
    // their pages.
    let read = core_flat(&Document::from_bytes(out.clone(), None).unwrap().outline());
    assert_eq!(
        read,
        [(0, "Added".into(), Some(0), Some(100)), (0, "Einführung".into(), Some(1), Some(92)), (0, "Web".into(), None, None), (0, "Next page".into(), None, None)]
    );
    qpdf_check(&out, "pages");

    // A bookmark on a page from another file, after the pages changed.
    let mut d = open(&base);
    let other = edit::source(Arc::new(Bytes::Owned(base.clone())), None, None, 1).unwrap();
    let k = d.add_source(Arc::new(other));
    d.apply(Op::SetPages { picks: vec![Pick { source: 0, page: 0, rotate: 0 }, Pick { source: k, page: 1, rotate: 0 }], options: Default::default() }).unwrap();
    let mut items = outline::read(&d);
    items.push(entry("From the other file", page(1, 10.0), true, vec![]));
    d.apply(Op::SetOutline { items: items.clone() }).unwrap();
    let shown = Document::from_bytes(base.clone(), None).unwrap().with_overlay(d.overlay().unwrap()).unwrap();
    assert_eq!(core_flat(&shown.outline()).last().unwrap(), &(0, "From the other file".to_string(), Some(1), Some(10)));
    let out = d.to_bytes(&SaveOptions::default()).unwrap();
    let read = core_flat(&Document::from_bytes(out.clone(), None).unwrap().outline());
    // The other file's own outline isn't added again: the edited one is the whole outline.
    assert_eq!(read.iter().filter(|r| r.1 == "One").count(), 1, "{read:?}");
    assert_eq!(read.last().unwrap(), &(0, "From the other file".to_string(), Some(1), Some(10)));
    qpdf_check(&out, "merged");
}

#[test]
fn real_outlines_round_trip() {
    let corpus = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    for f in ["progit.pdf", "pdf_reference_1-7.pdf", "pdf32000_2008.pdf"] {
        let path = corpus.join(f);
        if !path.exists() {
            continue;
        }
        let base = std::fs::read(&path).unwrap();
        let mut d = open(&base);
        let items = outline::read(&d);
        d.apply(Op::SetOutline { items: items.clone() }).unwrap();
        let mut out = Vec::new();
        let report = d.save_to(&mut out, &SaveOptions::default()).unwrap();
        // Appended, unless the file is encrypted (written decrypted, by policy).
        assert!(report.mode == "incremental" && out.starts_with(&base) || report.reason.contains("encrypted"), "{f}: {}", report.reason);
        let again = open(&out);
        check_links(&again, outline_root(&again), 0);
        let before = core_flat(&Document::from_bytes(base, None).unwrap().outline());
        let after = core_flat(&Document::from_bytes(out.clone(), None).unwrap().outline());
        assert_eq!(before, after, "{f}");
        let open_before: Vec<bool> = outline::flatten(&items).iter().map(|(_, e)| e.open).collect();
        let open_after: Vec<bool> = outline::flatten(&outline::read(&again)).iter().map(|(_, e)| e.open).collect();
        assert_eq!(open_before, open_after, "{f}: open state");
        eprintln!("{f}: {} entries, {} ({}, {} bytes)", before.len(), report.mode, report.reason, out.len());
        // qpdf checks the whole file, 1–2.5 s for each of these: only where our writer wrote all
        // of it (the decrypted rewrite). The appended updates are checked on the small files above.
        if report.mode != "incremental" {
            qpdf_check(&out, f.trim_end_matches(".pdf"));
        }
        pdfium_reads(&out, &after);
    }
}

#[test]
fn a_destination_past_the_last_page_is_refused() {
    let mut d = open(&doc());
    assert!(d.apply(Op::SetOutline { items: vec![entry("Nowhere", page(3, 0.0), false, vec![])] }).is_err());
    assert_eq!(titles(&outline::read(&d)).len(), 5, "nothing changed");
}

/// PDFium's reading of the outline: titles, depths and pages as ours.
fn pdfium_reads(bytes: &[u8], ours: &[(usize, String, Option<usize>, Option<i32>)]) {
    use pdfium_render::prelude::*;
    let Some(pdfium) = crate::common::pdfium() else {
        eprintln!("READER_PDFIUM_LIB not set: skipping PDFium's reading");
        return;
    };
    let doc = pdfium.load_pdf_from_byte_slice(bytes, None).unwrap();
    fn walk(first: Option<PdfBookmark<'_>>, depth: usize, out: &mut Vec<(usize, String, Option<usize>)>) {
        let mut cur = first;
        while let Some(b) = cur {
            let page = b.destination().and_then(|d| d.page_index().ok()).map(|p| p as usize);
            out.push((depth, b.title().unwrap_or_default(), page));
            walk(b.first_child(), depth + 1, out);
            cur = b.next_sibling();
        }
    }
    let mut theirs = Vec::new();
    walk(doc.bookmarks().root(), 0, &mut theirs);
    let ours: Vec<(usize, String, Option<usize>)> = ours.iter().map(|(d, t, p, _)| (*d, t.clone(), *p)).collect();
    assert_eq!(theirs, ours, "PDFium's reading");
    eprintln!("PDFium reads the outline as written: {} entries", theirs.len());
}
/// A tree from `"A(B C(D)) E"`-like nesting, for the row operations.
fn tree(spec: &[(usize, &str)]) -> Vec<Entry> {
    let mut items: Vec<Entry> = Vec::new();
    for (depth, title) in spec {
        let mut list = &mut items;
        for _ in 0..*depth {
            list = &mut list.last_mut().unwrap().children;
        }
        list.push(entry(title, Target::None, false, vec![]));
    }
    items
}

#[test]
fn rows_move_nest_and_unnest() {
    let base = || tree(&[(0, "A"), (1, "B"), (1, "C"), (2, "D"), (0, "E")]);
    let rows = |t: &[Entry]| titles(t).into_iter().map(|(d, t)| format!("{d}{t}")).collect::<Vec<_>>().join(" ");
    assert_eq!(rows(&base()), "0A 1B 1C 2D 0E");
    // Indent: under the entry above at its level; not the first of its list.
    let mut t = base();
    assert!(indent(&mut t, 2));
    assert_eq!(rows(&t), "0A 1B 2C 3D 0E");
    assert!(!indent(&mut base(), 1));
    // Outdent: after its parent, the entries after it becoming its children.
    let mut t = base();
    assert!(outdent(&mut t, 1));
    assert_eq!(rows(&t), "0A 0B 1C 2D 0E");
    assert!(!outdent(&mut base(), 0));
    // A drag down: C (with D) lands below E, beside it.
    let mut t = base();
    assert!(move_row(&mut t, 2, 4));
    assert_eq!(rows(&t), "0A 1B 0E 0C 1D");
    // A drag up between A and B: A's first child.
    let mut t = base();
    assert!(move_row(&mut t, 4, 1));
    assert_eq!(rows(&t), "0A 1E 1B 1C 2D");
    // To the top.
    let mut t = base();
    assert!(move_row(&mut t, 2, 0));
    assert_eq!(rows(&t), "0C 1D 0A 1B 0E");
    // Into itself: nothing.
    let mut t = base();
    assert!(!move_row(&mut t, 2, 3));
    assert_eq!(rows(&t), rows(&base()));
    // Insert by neighbours (after a section's last entry: beside it); remove with children.
    let mut t = base();
    insert(&mut t, 4, entry("N", Target::None, false, vec![]));
    assert_eq!(rows(&t), "0A 1B 1C 2D 2N 0E");
    insert(&mut t, 99, entry("Z", Target::None, false, vec![]));
    assert_eq!(rows(&t), "0A 1B 1C 2D 2N 0E 0Z");
    assert_eq!(remove(&mut t, 2).map(|e| e.title), Some("C".into()));
    assert_eq!(rows(&t), "0A 1B 0E 0Z");
}
#[test]
fn a_drop_between_listed_rows_skips_folded_children() {
    let base = || tree(&[(0, "A"), (1, "B"), (1, "C"), (2, "D"), (0, "E"), (0, "F")]);
    let rows = |t: &[Entry]| titles(t).into_iter().map(|(d, t)| format!("{d}{t}")).collect::<Vec<_>>().join(" ");
    // A folded: listed A, E, F. E dropped between A and F: after A (and its hidden children).
    let mut t = base();
    assert_eq!(move_between(&mut t, 4, Some(0), Some(5)), Some(4));
    assert_eq!(rows(&t), "0A 1B 1C 2D 0E 0F");
    // F dropped above E (between A, folded, and E): after A's subtree, before E.
    let mut t = base();
    assert_eq!(move_between(&mut t, 5, Some(0), Some(4)), Some(4));
    assert_eq!(rows(&t), "0A 1B 1C 2D 0F 0E");
    // A open: F between A and B becomes A's first child.
    let mut t = base();
    assert_eq!(move_between(&mut t, 5, Some(0), Some(1)), Some(1));
    assert_eq!(rows(&t), "0A 1F 1B 1C 2D 0E");
    // To the top; C (with D) after E; into itself: nothing.
    let mut t = base();
    assert_eq!(move_between(&mut t, 4, None, Some(0)), Some(0));
    assert_eq!(rows(&t), "0E 0A 1B 1C 2D 0F");
    let mut t = base();
    assert_eq!(move_between(&mut t, 2, Some(4), Some(5)), Some(3));
    assert_eq!(rows(&t), "0A 1B 0E 0C 1D 0F");
    let mut t = base();
    assert_eq!(move_between(&mut t, 2, Some(3), Some(4)), None);
}
