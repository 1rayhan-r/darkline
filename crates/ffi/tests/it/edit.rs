//! Editing through the C interface: a session's annotations, undo and redo, saves and reopening;
//! and what goes wrong (a crash's journal, a damaged one, a changed file, hostile arguments)
//! failing with a status, never a panic.

use super::pdf;
use reader::*;
use std::ffi::CString;
use std::ptr;

const RED: ReaderMarkupStyle = ReaderMarkupStyle { color: [1.0, 0.0, 0.0], opacity: 1.0, width: 2.0 };
const YELLOW: ReaderMarkupStyle = ReaderMarkupStyle { color: [1.0, 0.85, 0.0], opacity: 0.4, width: 1.0 };

/// Two pages of text in a fresh folder: the file and a journal folder beside it.
fn setup(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("reader-edit-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let a = "BT /F1 24 Tf 72 700 Td (Hello mobile reader) Tj ET";
    let b = "BT /F1 24 Tf 72 700 Td (Second page) Tj ET";
    let bytes = pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 7 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{a}\nendstream", a.len()),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R /Resources << /Font << /F1 7 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{b}\nendstream", b.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ]);
    let file = dir.join("doc.pdf");
    std::fs::write(&file, bytes).unwrap();
    (file, dir.join("journals"))
}

fn c(p: &std::path::Path) -> CString {
    CString::new(p.to_str().unwrap()).unwrap()
}

unsafe fn open(file: &std::path::Path) -> *mut ReaderDocument {
    let mut d = ptr::null_mut();
    assert_eq!(unsafe { reader_open_path(c(file).as_ptr(), ptr::null(), 0, &mut d) }, ReaderStatus::Ok);
    d
}

unsafe fn begin(d: *const ReaderDocument, journals: &std::path::Path) -> *mut ReaderEdit {
    let mut e = ptr::null_mut();
    assert_eq!(unsafe { reader_edit_begin(d, ptr::null(), 0, c(journals).as_ptr(), ptr::null(), &mut e) }, ReaderStatus::Ok);
    e
}

/// Page `page`'s annotations: (id, kind, rect, text).
unsafe fn annots(e: *const ReaderEdit, page: u32) -> Vec<(u64, u32, ReaderRect, String)> {
    let mut a = ptr::null_mut();
    assert_eq!(unsafe { reader_edit_annots(e, page, &mut a) }, ReaderStatus::Ok);
    let (mut n, mut sl) = (0, 0);
    let items = unsafe { std::slice::from_raw_parts(reader_annots_items(a, &mut n), n) };
    let strings = unsafe { reader_annots_strings(a, &mut sl) };
    let out = items.iter().map(|i| (i.id, i.kind, i.rect, unsafe { String::from_utf8(std::slice::from_raw_parts(strings.add(i.text_offset as usize), i.text_len as usize).to_vec()).unwrap() })).collect();
    unsafe { reader_annots_free(a) };
    out
}

fn kinds(a: &[(u64, u32, ReaderRect, String)]) -> Vec<u32> {
    a.iter().map(|x| x.1).collect()
}

unsafe fn dirty(e: *const ReaderEdit) -> Vec<ReaderDirty> {
    let mut n = 0;
    let p = unsafe { reader_edit_dirty(e, &mut n) };
    unsafe { std::slice::from_raw_parts(p, n) }.to_vec()
}

fn journals_in(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir).map(|r| r.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "journal")).count()).unwrap_or(0)
}

/// Pixels of page 0 at 1x that aren't white, in the document handle given.
unsafe fn inked(d: *const ReaderDocument) -> usize {
    let (w, h) = (612u32, 792u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    assert_eq!(unsafe { reader_render(d, 0, 1.0, 0, 0, w, h, px.as_mut_ptr(), (w * 4) as usize, px.len(), ptr::null(), READER_RENDER_RGBX, ptr::null_mut()) }, ReaderStatus::Ok);
    px.chunks(4).filter(|p| p[0] < 200 || p[1] < 200 || p[2] < 200).count()
}

#[test]
fn edit_undo_redo_save_and_reopen() {
    let (file, journals) = setup("e2e");
    unsafe {
        let d = open(&file);
        let e = begin(d, &journals);
        let mut st = ReaderEditState::default();
        assert_eq!(reader_edit_state(e, &mut st), ReaderStatus::Ok);
        assert_eq!((st.page_count, st.unsaved, st.can_undo), (2, 0, 0));
        // A selection over both pages, highlighted: one step, an annotation a page.
        let mut sel = ptr::null_mut();
        assert_eq!(reader_selection_new(d, &mut sel), ReaderStatus::Ok);
        assert_eq!(reader_selection_start(sel, 0, 170.0, 85.0, READER_SELECT_WORD), ReaderStatus::Ok);
        assert_eq!(reader_selection_extend(sel, 1, 140.0, 85.0), ReaderStatus::Ok);
        assert_eq!(reader_edit_mark_selection(e, sel, READER_MARKUP_HIGHLIGHT, &YELLOW, &mut st), ReaderStatus::Ok);
        reader_selection_free(sel);
        assert_eq!((st.unsaved, st.can_undo, st.journaled, st.pages_moved), (1, 1, 1, 0));
        let dd = dirty(e);
        assert_eq!(dd.iter().map(|x| (x.page, x.whole)).collect::<Vec<_>>(), [(0, 0), (1, 0)]);
        assert!(dd[0].rect.x0 < 135.0 && dd[0].rect.y1 > 85.0, "{:?}", dd[0].rect);
        assert_eq!(journals_in(&journals), 1);
        // Ink with a pen's pressure, a note, a rectangle, an arrow and a text box on page 0.
        let pts = [(100.0, 300.0, 0.2), (150.0, 320.0, 0.6), (200.0, 300.0, 1.0), (100.0, 350.0, 0.5), (200.0, 350.0, 0.5)].map(|(x, y, p)| ReaderInkPoint { x, y, pressure: p });
        assert_eq!(reader_edit_add_ink(e, 0, pts.as_ptr(), [3u32, 2].as_ptr(), 2, &RED, &mut st), ReaderStatus::Ok);
        assert_eq!(reader_edit_add_note(e, 0, 400.0, 150.0, c"Check this".as_ptr(), &YELLOW, &mut st), ReaderStatus::Ok);
        assert_eq!(reader_edit_add_shape(e, 0, READER_MARKUP_SQUARE, 300.0, 400.0, 400.0, 450.0, &RED, &mut st), ReaderStatus::Ok);
        assert_eq!(reader_edit_add_shape(e, 0, READER_MARKUP_ARROW, 100.0, 500.0, 200.0, 550.0, &RED, &mut st), ReaderStatus::Ok);
        let tb = ReaderMarkupStyle { width: 14.0, ..RED };
        assert_eq!(reader_edit_add_text_box(e, 0, ReaderRect { x0: 72.0, y0: 600.0, x1: 300.0, y1: 660.0 }, c"Hello from a phone, wrapped across lines".as_ptr(), &tb, &mut st), ReaderStatus::Ok);
        let a = annots(e, 0);
        assert_eq!(kinds(&a), [READER_MARKUP_HIGHLIGHT, READER_MARKUP_INK, READER_MARKUP_NOTE, READER_MARKUP_SQUARE, READER_MARKUP_ARROW, READER_MARKUP_TEXT_BOX]);
        assert_eq!((a[2].3.as_str(), a[5].3.as_str()), ("Check this", "Hello from a phone, wrapped across lines"));
        // The edited page draws what was added; the session's document does, the original doesn't.
        let mut shown = ptr::null_mut();
        assert_eq!(reader_edit_document(e, &mut shown), ReaderStatus::Ok);
        assert!(inked(shown) > inked(d) + 2000, "{} vs {}", inked(shown), inked(d));
        reader_close(shown);
        // Hit the note, move it; stretch the rectangle; recolour the ink; delete the arrow.
        let mut id = 0;
        assert_eq!(reader_edit_hit(e, 0, 410.0, 160.0, &mut id), ReaderStatus::Ok);
        assert_eq!(id, a[2].0);
        let r = a[2].2;
        assert_eq!(reader_edit_move_annot(e, 0, id, ReaderRect { x0: r.x0 + 50.0, y0: r.y0 + 20.0, x1: r.x1 + 50.0, y1: r.y1 + 20.0 }, &mut st), ReaderStatus::Ok);
        assert!(dirty(e).iter().any(|x| x.rect.x0 < r.x0) && dirty(e).iter().any(|x| x.rect.x1 > r.x1 + 49.0));
        let sq = a[3].2;
        assert_eq!(reader_edit_move_annot(e, 0, a[3].0, ReaderRect { x0: sq.x0, y0: sq.y0, x1: sq.x1 + 100.0, y1: sq.y1 + 50.0 }, &mut st), ReaderStatus::Ok);
        assert_eq!(reader_edit_restyle_annot(e, 0, a[1].0, &ReaderMarkupStyle { color: [0.0, 0.0, 1.0], ..RED }, ptr::null(), &mut st), ReaderStatus::Ok);
        assert_eq!(reader_edit_delete_annots(e, 0, [a[4].0].as_ptr(), 1, &mut st), ReaderStatus::Ok);
        let b = annots(e, 0);
        assert_eq!(b.len(), 5);
        assert!((b[2].2.x0 - (r.x0 + 50.0)).abs() < 1.0 && (b[3].2.x1 - (sq.x1 + 100.0)).abs() < 1.5, "{:?} {:?}", b[2].2, b[3].2);
        // Undo the deletion, redo it.
        assert_eq!(reader_edit_undo(e, &mut st), ReaderStatus::Ok);
        assert_eq!((annots(e, 0).len(), st.can_redo), (6, 1));
        assert_eq!(reader_edit_redo(e, &mut st), ReaderStatus::Ok);
        assert_eq!((annots(e, 0).len(), st.can_redo), (5, 0));
        // Saved into its file, written whole (the desktop's policy: a deletion isn't appended, which
        // would leave the removed annotation in the file), the history and the journal gone.
        let mut rep = ReaderSaveReport::default();
        assert_eq!(reader_edit_save(e, -1, &mut rep, &mut st), ReaderStatus::Ok);
        assert_eq!((rep.incremental, st.unsaved, st.can_undo, journals_in(&journals)), (0, 0, 0, 0));
        assert_eq!(rep.bytes, std::fs::metadata(&file).unwrap().len());
        reader_edit_end(e);
        reader_close(d);
        // Reopened as any file: everything there, the pen's pressure and the text box's text too.
        let d = open(&file);
        let e = begin(d, &journals);
        let a = annots(e, 0);
        assert_eq!(kinds(&a), [READER_MARKUP_HIGHLIGHT, READER_MARKUP_INK, READER_MARKUP_NOTE, READER_MARKUP_SQUARE, READER_MARKUP_TEXT_BOX]);
        assert_eq!((a[2].3.as_str(), a[4].3.as_str(), kinds(&annots(e, 1))), ("Check this", "Hello from a phone, wrapped across lines", vec![READER_MARKUP_HIGHLIGHT]));
        assert_eq!(reader_edit_recoverable(e), 0);
        // Into a descriptor open read-write on it (Android's way): an addition, appended in place.
        assert_eq!(reader_edit_add_note(e, 1, 300.0, 300.0, c"On page two".as_ptr(), &YELLOW, &mut st), ReaderStatus::Ok);
        let before = std::fs::metadata(&file).unwrap().len();
        let f = std::fs::OpenOptions::new().read(true).write(true).open(&file).unwrap();
        use std::os::fd::AsRawFd;
        assert_eq!(reader_edit_save(e, f.as_raw_fd(), &mut rep, &mut st), ReaderStatus::Ok);
        drop(f);
        assert_eq!((rep.incremental, st.unsaved), (1, 0));
        assert!(std::fs::read(&file).unwrap().len() as u64 > before);
        // Saved as a new file: written whole, and the session goes on from it.
        let copy = file.with_file_name("copy.pdf");
        assert_eq!(reader_edit_delete_annots(e, 1, [annots(e, 1)[1].0].as_ptr(), 1, &mut st), ReaderStatus::Ok);
        assert_eq!(reader_edit_save_as(e, c(&copy).as_ptr(), -1, ptr::null(), &mut rep, &mut st), ReaderStatus::Ok);
        assert_eq!((rep.incremental, st.unsaved, annots(e, 1).len()), (0, 0, 1));
        reader_edit_end(e);
        reader_close(d);
        let d = open(&copy);
        let e = begin(d, &journals);
        assert_eq!((annots(e, 0).len(), annots(e, 1).len()), (5, 1));
        reader_edit_end(e);
        reader_close(d);
    }
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn edit_recovers_a_crash_and_refuses_hostile_input() {
    let (file, journals) = setup("guard");
    let not_internal = |s: ReaderStatus| assert_ne!(s, ReaderStatus::Internal, "a panic reached the boundary");
    unsafe {
        // A session that ends without saving (a crash): the next one on the file offers its edits.
        let d = open(&file);
        let e = begin(d, &journals);
        let mut st = ReaderEditState::default();
        assert_eq!(reader_edit_add_note(e, 0, 100.0, 100.0, c"Unsaved".as_ptr(), &YELLOW, &mut st), ReaderStatus::Ok);
        assert_eq!(reader_edit_add_shape(e, 1, READER_MARKUP_SQUARE, 10.0, 10.0, 50.0, 50.0, &RED, &mut st), ReaderStatus::Ok);
        reader_edit_end(e);
        let e = begin(d, &journals);
        assert_eq!(reader_edit_recoverable(e), 2);
        assert_eq!(reader_edit_recover(e, &mut st), ReaderStatus::Ok);
        assert_eq!((st.unsaved, st.can_undo, annots(e, 0)[0].3.as_str(), annots(e, 1).len()), (1, 1, "Unsaved", 1));
        assert_eq!(reader_edit_discard(e, &mut st), ReaderStatus::Ok);
        assert_eq!((st.unsaved, annots(e, 0).len(), journals_in(&journals)), (0, 0, 0));
        // A damaged journal, and one for the file as it was before it changed: nothing offered.
        assert_eq!(reader_edit_add_note(e, 0, 100.0, 100.0, c"Again".as_ptr(), &YELLOW, &mut st), ReaderStatus::Ok);
        reader_edit_end(e);
        let jf = std::fs::read_dir(&journals).unwrap().flatten().next().unwrap().path();
        let good = std::fs::read(&jf).unwrap();
        for bad in [good[..good.len() / 2].to_vec(), b"reader.journal/1 0 0\n".to_vec(), vec![0xff; 64], [&good[..40], b"X", &good[41..]].concat()] {
            std::fs::write(&jf, bad).unwrap();
            let e = begin(d, &journals);
            assert_eq!(reader_edit_recoverable(e), 0);
            reader_edit_end(e);
        }
        std::fs::write(&jf, &good).unwrap();
        let mut changed = std::fs::read(&file).unwrap();
        changed.extend_from_slice(b"\n% changed elsewhere\n");
        std::fs::write(&file, changed).unwrap();
        reader_close(d);
        let d = open(&file);
        let e = begin(d, &journals);
        assert_eq!(reader_edit_recoverable(e), 0);
        // Hostile arguments: a status each, never a panic.
        let nan = ReaderMarkupStyle { opacity: f32::NAN, ..RED };
        assert_eq!(reader_edit_add_note(e, 0, f32::NAN, 1.0, ptr::null(), &YELLOW, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_add_note(e, 9, 1.0, 1.0, ptr::null(), &YELLOW, &mut st), ReaderStatus::PageOutOfRange);
        assert_eq!(reader_edit_add_note(e, 0, 1.0, 1.0, ptr::null(), &nan, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_add_note(e, 0, 1.0, 1.0, ptr::null(), ptr::null(), &mut st), ReaderStatus::InvalidArgument);
        let p = [ReaderInkPoint { x: 1.0, y: 1.0, pressure: 0.5 }];
        assert_eq!(reader_edit_add_ink(e, 0, p.as_ptr(), [u32::MAX, u32::MAX].as_ptr(), 2, &RED, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_add_ink(e, 0, p.as_ptr(), [0u32].as_ptr(), 1, &RED, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_add_ink(e, 0, ptr::null(), ptr::null(), 0, &RED, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_add_shape(e, 0, 99, 0.0, 0.0, 1.0, 1.0, &RED, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_add_text_box(e, 0, ReaderRect { x0: 0.0, y0: 0.0, x1: 100.0, y1: 50.0 }, c"日本語".as_ptr(), &RED, &mut st), ReaderStatus::Unsupported);
        not_internal(reader_edit_add_text_box(e, 0, ReaderRect { x0: 5.0, y0: 5.0, x1: 5.0, y1: 5.0 }, c"x".as_ptr(), &RED, &mut st));
        assert_eq!(reader_edit_move_annot(e, 0, 12345, ReaderRect::default(), &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_delete_annots(e, 0, [7u64].as_ptr(), 1, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_delete_annots(e, 0, ptr::null(), 3, &mut st), ReaderStatus::InvalidArgument);
        let mut sel = ptr::null_mut();
        assert_eq!(reader_selection_new(d, &mut sel), ReaderStatus::Ok);
        assert_eq!(reader_edit_mark_selection(e, sel, READER_MARKUP_HIGHLIGHT, &YELLOW, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_mark_selection(e, sel, READER_MARKUP_INK, &YELLOW, &mut st), ReaderStatus::InvalidArgument);
        reader_selection_free(sel);
        // Nothing to undo, a save into a descriptor of another file (refused: not the one opened).
        assert_eq!(reader_edit_undo(e, &mut st), ReaderStatus::Ok);
        assert_eq!(reader_edit_add_note(e, 0, 50.0, 50.0, ptr::null(), &YELLOW, &mut st), ReaderStatus::Ok);
        let other = file.with_file_name("other.pdf");
        std::fs::write(&other, b"%PDF-1.7\nnot this document\n").unwrap();
        let f = std::fs::OpenOptions::new().read(true).write(true).open(&other).unwrap();
        use std::os::fd::AsRawFd;
        assert_eq!(reader_edit_save(e, f.as_raw_fd(), ptr::null_mut(), &mut st), ReaderStatus::Io);
        assert_eq!(std::fs::read(&other).unwrap(), b"%PDF-1.7\nnot this document\n");
        assert_eq!(reader_edit_save(e, -7, ptr::null_mut(), &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(st.unsaved, 1);
        reader_edit_end(e);
        // No session, no document, a document from bytes (nothing to save into).
        assert_eq!(reader_edit_undo(ptr::null_mut(), ptr::null_mut()), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_begin(ptr::null(), ptr::null(), 0, ptr::null(), ptr::null(), &mut ptr::null_mut()), ReaderStatus::InvalidArgument);
        let bytes = std::fs::read(&file).unwrap();
        let mut m = ptr::null_mut();
        assert_eq!(reader_open_bytes(bytes.as_ptr(), bytes.len(), ptr::null(), 0, &mut m), ReaderStatus::Ok);
        assert_eq!(reader_edit_begin(m, ptr::null(), 0, ptr::null(), ptr::null(), &mut ptr::null_mut()), ReaderStatus::Unsupported);
        reader_close(m);
        assert_eq!(reader_edit_recoverable(ptr::null()), 0);
        assert!(reader_edit_dirty(ptr::null(), &mut 0).is_null());
        reader_edit_end(ptr::null_mut());
        reader_close(d);
    }
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}
