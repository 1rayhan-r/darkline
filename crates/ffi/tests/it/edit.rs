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
pub(super) fn setup(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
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

pub(super) unsafe fn open(file: &std::path::Path) -> *mut ReaderDocument {
    let mut d = ptr::null_mut();
    assert_eq!(unsafe { reader_open_path(c(file).as_ptr(), ptr::null(), 0, &mut d) }, ReaderStatus::Ok);
    d
}

pub(super) unsafe fn begin(d: *const ReaderDocument, journals: &std::path::Path) -> *mut ReaderEdit {
    let mut e = ptr::null_mut();
    assert_eq!(unsafe { reader_edit_begin(d, ptr::null(), 0, c(journals).as_ptr(), ptr::null(), &mut e) }, ReaderStatus::Ok);
    e
}

/// Page `page`'s annotations: (id, kind, rect, text).
pub(super) unsafe fn annots(e: *const ReaderEdit, page: u32) -> Vec<(u64, u32, ReaderRect, String)> {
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
    let mut v = vec![ReaderDirty::default(); unsafe { reader_edit_dirty(e, ptr::null_mut(), 0) }];
    let n = unsafe { reader_edit_dirty(e, v.as_mut_ptr(), v.len()) };
    v.truncate(n);
    v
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
        // M-2 (deep security pass): what a change redrew is copied out under the session's lock,
        // so another thread's change can't free it while it's read (it handed out a pointer into
        // the session before, which the next change freed). Changes on a second thread meanwhile.
        {
            let shared = e as usize;
            let other = std::thread::spawn(move || {
                let e = shared as *mut ReaderEdit;
                for i in 0..20 {
                    let mut s = ReaderEditState::default();
                    assert_eq!(reader_edit_add_note(e, 1, 20.0 + i as f32, 20.0, ptr::null(), &YELLOW, &mut s), ReaderStatus::Ok);
                    assert_eq!(reader_edit_undo(e, &mut s), ReaderStatus::Ok);
                }
            });
            for _ in 0..200 {
                for d in dirty(e) {
                    assert!(d.page < 2 && d.whole <= 1 && d.rect.x0 < d.rect.x1, "{d:?}");
                }
            }
            other.join().unwrap();
            let mut map = [7i32; 4];
            assert_eq!((reader_edit_page_map(e, map.as_mut_ptr(), map.len()), map), (2, [0, 1, 7, 7]));
        }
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
        // A letter no font has (private use, plane 16): refused, not drawn as a box.
        assert_eq!(reader_edit_add_text_box(e, 0, ReaderRect { x0: 0.0, y0: 0.0, x1: 100.0, y1: 50.0 }, c"\u{10FFFD}".as_ptr(), &RED, &mut st), ReaderStatus::Unsupported);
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
        assert_eq!(reader_edit_dirty(ptr::null(), ptr::null_mut(), 0), 0);
        assert_eq!(reader_edit_page_map(ptr::null(), ptr::null_mut(), 0), 0);
        reader_edit_end(ptr::null_mut());
        reader_close(d);
    }
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// A certified form (DocMDP, level 2): a text field, a read-only one, a check box, a radio group,
/// a combo box and a signature field, in a fresh folder.
fn form() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("reader-edit-form-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let on = "0 g 3 3 12 12 re f";
    let bytes = pdf(&[
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R 6 0 R 7 0 R 10 0 R 11 0 R 16 0 R] /DA (/Helv 0 Tf 0 g) /DR << /Font << /Helv 12 0 R >> >> >> /Perms << /DocMDP 13 0 R >> >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Annots [5 0 R 6 0 R 8 0 R 9 0 R 10 0 R 11 0 R 16 0 R] >>".into(),
        "<< /Length 3 >>\nstream\nq Q\nendstream".into(),
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /TU (Your name) /Rect [72 700 300 720] /P 3 0 R /DA (/Helv 12 Tf 0 g) /F 4 >>".into(),
        "<< /Type /Annot /Subtype /Widget /FT /Btn /T (agree) /Rect [72 650 90 668] /P 3 0 R /V /Off /AS /Off /AP << /N << /Yes 14 0 R /Off 15 0 R >> >> /F 4 >>".into(),
        "<< /FT /Btn /Ff 49152 /T (size) /Kids [8 0 R 9 0 R] /V /Off >>".into(),
        "<< /Type /Annot /Subtype /Widget /Parent 7 0 R /Rect [72 600 90 618] /P 3 0 R /AS /Off /AP << /N << /S 14 0 R /Off 15 0 R >> >> /F 4 >>".into(),
        "<< /Type /Annot /Subtype /Widget /Parent 7 0 R /Rect [120 600 138 618] /P 3 0 R /AS /Off /AP << /N << /L 14 0 R /Off 15 0 R >> >> /F 4 >>".into(),
        "<< /Type /Annot /Subtype /Widget /FT /Ch /Ff 131072 /T (colour) /Opt [(red) (green) [(b) (blue)]] /Rect [72 550 200 570] /P 3 0 R /DA (/Helv 12 Tf 0 g) /F 4 >>".into(),
        "<< /Type /Annot /Subtype /Widget /FT /Sig /T (sig) /Rect [300 100 500 160] /P 3 0 R /F 4 >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
        "<< /Type /Sig /Filter /Adobe.PPKLite /Reference [<< /Type /SigRef /TransformMethod /DocMDP /TransformParams << /Type /TransformParams /P 2 /V /1.2 >> >>] >>".into(),
        format!("<< /Type /XObject /Subtype /Form /BBox [0 0 18 18] /Length {} >>\nstream\n{on}\nendstream", on.len()),
        "<< /Type /XObject /Subtype /Form /BBox [0 0 18 18] /Length 0 >>\nstream\n\nendstream".into(),
        "<< /Type /Annot /Subtype /Widget /FT /Tx /Ff 1 /T (id) /V (A-17) /Rect [320 700 500 720] /P 3 0 R /DA (/Helv 12 Tf 0 g) /F 4 >>".into(),
    ]);
    let file = dir.join("form.pdf");
    std::fs::write(&file, bytes).unwrap();
    file
}

/// A field read back: its record, name, value and options as (export, text, selected).
type Field = (ReaderField, String, String, Vec<(String, String, u32)>);

/// Page 0's fields.
unsafe fn fields(e: *const ReaderEdit) -> Vec<Field> {
    let mut f = ptr::null_mut();
    assert_eq!(unsafe { reader_edit_form_fields(e, 0, &mut f) }, ReaderStatus::Ok);
    let (mut n, mut on, mut sl) = (0, 0, 0);
    let items = unsafe { std::slice::from_raw_parts(reader_fields_items(f, &mut n), n) }.to_vec();
    let opts = unsafe { std::slice::from_raw_parts(reader_fields_options(f, &mut on), on) }.to_vec();
    let s = unsafe { std::slice::from_raw_parts(reader_fields_strings(f, &mut sl), sl) }.to_vec();
    unsafe { reader_fields_free(f) };
    let st = |o: u32, l: u32| String::from_utf8(s[o as usize..(o + l) as usize].to_vec()).unwrap();
    items
        .iter()
        .map(|i| (*i, st(i.name_offset, i.name_len), st(i.value_offset, i.value_len), opts[i.first_option as usize..(i.first_option + i.option_count) as usize].iter().map(|o| (st(o.export_offset, o.export_len), st(o.text_offset, o.text_len), o.selected)).collect()))
        .collect()
}

#[test]
fn forms_certification_and_signatures() {
    let file = form();
    unsafe {
        let d = open(&file);
        let e = begin(d, &file.with_file_name("journals"));
        let mut st = ReaderEditState::default();
        // Certified at level 2 (filling allowed): the apps warn as the desktop does.
        assert_eq!(reader_edit_is_certified(e), 2);
        let f = fields(e);
        let kinds: Vec<(&str, u32, u32)> = f.iter().map(|x| (x.1.as_str(), x.0.kind, x.0.flags)).collect();
        assert_eq!(kinds, [("name", READER_FIELD_TEXT, 0), ("agree", READER_FIELD_CHECKBOX, 0), ("size", READER_FIELD_RADIO, 0), ("size", READER_FIELD_RADIO, 0), ("colour", READER_FIELD_CHOICE, READER_FIELD_COMBO), ("sig", READER_FIELD_SIGNATURE, 0), ("id", READER_FIELD_TEXT, READER_FIELD_READ_ONLY)]);
        assert_eq!((f[4].3[2].0.as_str(), f[4].3[2].1.as_str(), f[6].2.as_str()), ("b", "blue", "A-17"));
        let (name, agree, small, large, colour, sig, ro) = (f[0].0, f[1].0, f[2].0, f[3].0, f[4].0, f[5].0, f[6].0);
        // Filled through the session: a step each, its widget's area redrawn.
        assert_eq!(reader_edit_set_field_text(e, name.id, c"Ada Lovelace".as_ptr(), &mut st), ReaderStatus::Ok);
        assert_eq!((st.unsaved, st.can_undo), (1, 1));
        let dd = dirty(e);
        assert!(dd.len() == 1 && dd[0].rect.x0 < 72.0 && dd[0].rect.x1 > 300.0 && dd[0].rect.y0 < 72.0, "{dd:?}");
        assert_eq!(reader_edit_set_field_bool(e, agree.widget, 1, &mut st), ReaderStatus::Ok);
        assert_eq!(reader_edit_set_field_bool(e, small.widget, 1, &mut st), ReaderStatus::Ok);
        assert_eq!(reader_edit_set_field_bool(e, large.widget, 1, &mut st), ReaderStatus::Ok);
        assert_eq!(reader_edit_set_field_choice(e, colour.id, [2u32].as_ptr(), 1, &mut st), ReaderStatus::Ok);
        let f = fields(e);
        assert_eq!((f[0].2.as_str(), f[1].0.checked, f[2].0.checked, f[3].0.checked, f[4].3[2].2), ("Ada Lovelace", 1, 0, 1, 1));
        // Signatures: drawn into the signature field, and from an image; hit, moved, deleted.
        let wave = [(0.0, 20.0), (10.0, 0.0), (20.0, 30.0), (30.0, 5.0), (40.0, 25.0)].map(|(x, y)| ReaderInkPoint { x, y, pressure: 1.0 });
        assert_eq!(reader_edit_add_signature_ink(e, 0, sig.rect, wave.as_ptr(), [5u32].as_ptr(), 1, &ReaderMarkupStyle { color: [0.0, 0.0, 0.5], opacity: 1.0, width: 2.0 }, &mut st), ReaderStatus::Ok);
        let (w, h) = (40u32, 20u32);
        let mut px = vec![255u8; (w * h * 4) as usize];
        for y in 8..12 {
            for x in 4..36 {
                px[((y * w + x) * 4) as usize..][..3].copy_from_slice(&[10, 10, 60]);
            }
        }
        let spot = ReaderRect { x0: 100.0, y0: 300.0, x1: 200.0, y1: 350.0 };
        assert_eq!(reader_edit_add_signature_image(e, 0, spot, px.as_ptr(), px.len(), w, h, &mut st), ReaderStatus::Ok);
        let a = annots(e, 0);
        let sigs: Vec<_> = a.iter().filter(|x| x.1 == READER_MARKUP_SIGNATURE).collect();
        assert_eq!(sigs.len(), 2);
        let s0 = sigs[0].2;
        assert!(s0.x0 >= sig.rect.x0 - 0.5 && s0.x1 <= sig.rect.x1 + 0.5 && s0.y0 >= sig.rect.y0 - 0.5 && s0.y1 <= sig.rect.y1 + 0.5, "{s0:?} in {:?}", sig.rect);
        let mut id = 0;
        assert_eq!(reader_edit_hit(e, 0, (s0.x0 + s0.x1) / 2.0, (s0.y0 + s0.y1) / 2.0, &mut id), ReaderStatus::Ok);
        assert_eq!(id, sigs[0].0);
        let moved = ReaderRect { x0: s0.x0 - 20.0, y0: s0.y0 - 30.0, x1: s0.x1 - 20.0, y1: s0.y1 - 30.0 };
        assert_eq!(reader_edit_move_annot(e, 0, id, moved, &mut st), ReaderStatus::Ok);
        assert!((annots(e, 0).iter().find(|x| x.0 == id).unwrap().2.x0 - moved.x0).abs() < 0.5);
        assert_eq!(reader_edit_restyle_annot(e, 0, id, &ReaderMarkupStyle { color: [1.0, 0.0, 0.0], opacity: 1.0, width: 1.0 }, ptr::null(), &mut st), ReaderStatus::Unsupported);
        assert_eq!(reader_edit_delete_annots(e, 0, [sigs[1].0].as_ptr(), 1, &mut st), ReaderStatus::Ok);
        assert_eq!(reader_edit_undo(e, &mut st), ReaderStatus::Ok);
        assert_eq!(annots(e, 0).iter().filter(|x| x.1 == READER_MARKUP_SIGNATURE).count(), 2);
        assert_eq!(reader_edit_redo(e, &mut st), ReaderStatus::Ok);
        assert_eq!(annots(e, 0).iter().filter(|x| x.1 == READER_MARKUP_SIGNATURE).count(), 1);
        // Undone again: a deletion would make the save a rewrite (nothing removed is appended),
        // which a certification doesn't survive.
        assert_eq!(reader_edit_undo(e, &mut st), ReaderStatus::Ok);
        // Hostile: unknown ids, the wrong kind of field, read-only, options past the end, no room.
        assert_eq!(reader_edit_set_field_text(e, 42, c"x".as_ptr(), &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_set_field_text(e, agree.id, c"x".as_ptr(), &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_set_field_text(e, ro.id, c"x".as_ptr(), &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_set_field_bool(e, name.widget, 1, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_set_field_bool(e, 0, 1, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_set_field_choice(e, colour.id, [99u32].as_ptr(), 1, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_set_field_choice(e, colour.id, [0u32, 1].as_ptr(), 2, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_set_field_choice(e, colour.id, ptr::null(), 1, &mut st), ReaderStatus::InvalidArgument);
        let bad_rect = ReaderRect { x0: f32::NAN, ..spot };
        assert_eq!(reader_edit_add_signature_ink(e, 0, bad_rect, wave.as_ptr(), [5u32].as_ptr(), 1, &RED, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_add_signature_ink(e, 0, ReaderRect { x0: 5.0, y0: 5.0, x1: 5.0, y1: 5.0 }, wave.as_ptr(), [5u32].as_ptr(), 1, &RED, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_add_signature_ink(e, 9, spot, wave.as_ptr(), [5u32].as_ptr(), 1, &RED, &mut st), ReaderStatus::PageOutOfRange);
        assert_eq!(reader_edit_add_signature_image(e, 0, spot, px.as_ptr(), px.len() - 1, w, h, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_add_signature_image(e, 0, spot, px.as_ptr(), px.len(), u32::MAX, 1, &mut st), ReaderStatus::InvalidArgument);
        let junk = b"not an image at all";
        let s = reader_edit_add_signature_image(e, 0, spot, junk.as_ptr(), junk.len(), 0, 0, &mut st);
        assert!(s != ReaderStatus::Ok && s != ReaderStatus::Internal, "{s:?}");
        let s = reader_edit_add_signature_text(e, 0, spot, c"Ada".as_ptr(), junk.as_ptr(), junk.len(), &RED, &mut st);
        assert!(s != ReaderStatus::Ok && s != ReaderStatus::Internal, "{s:?}");
        assert_eq!(reader_edit_add_signature_text(e, 0, spot, c"Ada".as_ptr(), ptr::null(), 0, &RED, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_fields_items(ptr::null(), &mut 0), ptr::null());
        assert_eq!(reader_edit_is_certified(ptr::null()), 0);
        // Saved: appended (a certified file keeps its certification), and all there when reopened.
        let mut rep = ReaderSaveReport::default();
        assert_eq!(reader_edit_save(e, -1, &mut rep, &mut st), ReaderStatus::Ok);
        assert_eq!((rep.incremental, st.unsaved), (1, 0));
        reader_edit_end(e);
        reader_close(d);
        let d = open(&file);
        let e = begin(d, &file.with_file_name("journals"));
        assert_eq!(reader_edit_is_certified(e), 2);
        let f = fields(e);
        assert_eq!((f[0].2.as_str(), f[1].0.checked, f[2].0.checked, f[3].0.checked, f[4].3[2].2, f[6].2.as_str()), ("Ada Lovelace", 1, 0, 1, 1, "A-17"));
        let a = annots(e, 0);
        assert_eq!(a.iter().filter(|x| x.1 == READER_MARKUP_SIGNATURE).count(), 2);
        reader_edit_end(e);
        reader_close(d);
    }
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// H-6 (deep security pass): a save into a descriptor that rewrites the file (shorter: an
/// unreferenced 5 MB object dropped) never changes bytes a document still maps. The document
/// opened from that descriptor goes on rendering (SIGBUS before: its pages lay past the new end).
#[cfg(unix)]
#[test]
fn a_descriptor_save_never_rewrites_under_a_mapping() {
    use std::os::fd::AsRawFd;
    let dir = std::env::temp_dir().join(format!("reader-edit-map-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let junk = "0".repeat(5 << 20);
    let text = "BT /F1 24 Tf 72 700 Td (Mapped) Tj ET";
    let bytes = pdf(&[
        "<< /Type /Catalog /Pages 3 0 R >>".into(),
        format!("<< /Length {} >>\nstream\n{junk}\nendstream", junk.len()),
        "<< /Type /Pages /Kids [4 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 3 0 R /MediaBox [0 0 612 792] /Contents 5 0 R /Resources << /Font << /F1 6 0 R >> >> /Annots [7 0 R] >>".into(),
        format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        "<< /Type /Annot /Subtype /Square /Rect [100 100 200 200] /C [1 0 0] >>".into(),
    ]);
    let file = dir.join("big.pdf");
    std::fs::write(&file, &bytes).unwrap();
    unsafe {
        // Its private copy in a temp folder of the app's (the fallback, read into memory, is what
        // the other descriptor tests take).
        assert_eq!(reader_set_temp_dir(c(&dir).as_ptr()), ReaderStatus::Ok);
        assert_eq!(reader_set_temp_dir(c"/no/such/folder".as_ptr()), ReaderStatus::InvalidArgument);
        let ro = std::fs::File::open(&file).unwrap();
        let mut d = ptr::null_mut();
        assert_eq!(reader_open_fd(ro.as_raw_fd(), ptr::null(), 0, &mut d), ReaderStatus::Ok);
        drop(ro);
        let mut e = ptr::null_mut();
        assert_eq!(reader_edit_begin(d, ptr::null(), 0, ptr::null(), ptr::null(), &mut e), ReaderStatus::Ok);
        // A deletion: the save rewrites the file whole, without the unreferenced object.
        let id = annots(e, 0)[0].0;
        let mut st = ReaderEditState::default();
        assert_eq!(reader_edit_delete_annots(e, 0, [id].as_ptr(), 1, &mut st), ReaderStatus::Ok);
        let rw = std::fs::OpenOptions::new().read(true).write(true).open(&file).unwrap();
        let mut rep = ReaderSaveReport::default();
        assert_eq!(reader_edit_save(e, rw.as_raw_fd(), &mut rep, &mut st), ReaderStatus::Ok);
        drop(rw);
        assert!(rep.incremental == 0 && std::fs::metadata(&file).unwrap().len() < 1 << 20, "{rep:?}");
        // The document opened before draws its page, as it was.
        assert!(inked(d) > 500);
        let mut shown = ptr::null_mut();
        assert_eq!(reader_edit_document(e, &mut shown), ReaderStatus::Ok);
        assert!(inked(shown) > 500);
        reader_close(shown);
        reader_edit_end(e);
        reader_close(d);
        // The copies were unlinked: nothing left in the folder but the file.
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        assert_eq!(reader_set_temp_dir(ptr::null()), ReaderStatus::Ok);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
/// A restore that moved pages says so, with where each page came from across all of it, though
/// its last step moved none: an app lays out again from it rather than guess (Android, editing
/// while the restore was still offered, built a page order from the count before it).
#[test]
fn a_restore_reports_its_page_moves() {
    let (file, journals) = setup("restore-map");
    unsafe {
        let d = open(&file);
        let e = begin(d, &journals);
        let mut st = ReaderEditState::default();
        // The two pages swapped, the first of them (the second page) duplicated, a note added.
        assert_eq!(reader_edit_set_pages(e, [1u32, 0].as_ptr(), 2, &mut st), ReaderStatus::Ok);
        assert_eq!(reader_edit_set_pages(e, [0u32, 1, 1].as_ptr(), 3, &mut st), ReaderStatus::Ok);
        assert_eq!(reader_edit_add_note(e, 2, 100.0, 100.0, c"Kept".as_ptr(), &YELLOW, &mut st), ReaderStatus::Ok);
        reader_edit_end(e);
        let e = begin(d, &journals);
        assert_eq!(reader_edit_recoverable(e), 3);
        assert_eq!(reader_edit_recover(e, &mut st), ReaderStatus::Ok);
        let mut map = [9i32; 3];
        assert_eq!((st.page_count, st.pages_moved, reader_edit_page_map(e, map.as_mut_ptr(), 3), map), (3, 1, 3, [1, 0, 0]));
        reader_edit_end(e);
        reader_close(d);
    }
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}
