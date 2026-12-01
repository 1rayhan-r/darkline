//! Editing a document's own content through the C interface: a run of text set in place (and a
//! text no font has refused), an image moved, removed and added, pages turned, reordered,
//! removed and extracted, each one undo step, journaled; and hostile arguments refused with a
//! status, never a panic, nothing changed.

use super::pdf;
use reader::*;
use std::ffi::CString;
use std::ptr;

fn c(p: &std::path::Path) -> CString {
    CString::new(p.to_str().unwrap()).unwrap()
}

/// Two pages: text in Helvetica (not embedded) and a 2 x 2 grey image on the first.
fn doc(dir: &std::path::Path) -> std::path::PathBuf {
    let a = "BT /F1 24 Tf 72 700 Td (Hello mobile reader) Tj ET q 100 0 0 50 72 500 cm /Im0 Do Q";
    let b = "BT /F1 24 Tf 72 700 Td (Second page) Tj ET";
    let bytes = pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 7 0 R >> /XObject << /Im0 8 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{a}\nendstream", a.len()),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R /Resources << /Font << /F1 7 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{b}\nendstream", b.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
        "<< /Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8 /Length 4 >>\nstream\n\x00\x60\x60\x00\nendstream".into(),
    ]);
    std::fs::create_dir_all(dir).unwrap();
    let f = dir.join("doc.pdf");
    std::fs::write(&f, bytes).unwrap();
    f
}

unsafe fn runs(e: *const ReaderEdit, page: u32, area: ReaderRect) -> Vec<(ReaderTextRun, String)> {
    let mut r = ptr::null_mut();
    assert_eq!(unsafe { reader_edit_text_runs(e, page, area, &mut r) }, ReaderStatus::Ok);
    let (mut n, mut sn) = (0, 0);
    let items = unsafe { std::slice::from_raw_parts(reader_runs_items(r, &mut n), n) }.to_vec();
    let s = unsafe { std::slice::from_raw_parts(reader_runs_strings(r, &mut sn), sn) }.to_vec();
    unsafe { reader_runs_free(r) };
    items.into_iter().map(|i| (i, String::from_utf8_lossy(&s[i.text_offset as usize..][..i.text_len as usize]).into_owned())).collect()
}

unsafe fn images(e: *const ReaderEdit, page: u32) -> Vec<ReaderPageImage> {
    let mut v = vec![ReaderPageImage::default(); unsafe { reader_edit_page_images(e, page, ptr::null_mut(), 0) }];
    let n = unsafe { reader_edit_page_images(e, page, v.as_mut_ptr(), v.len()) };
    v.truncate(n);
    v
}

fn at(x: f32, y: f32) -> ReaderRect {
    ReaderRect { x0: x, y0: y, x1: x, y1: y }
}

#[test]
fn content_edits_are_undo_steps_and_hostile_ones_are_refused() {
    let dir = std::env::temp_dir().join(format!("reader-content-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let file = doc(&dir);
    let journals = dir.join("journals");
    unsafe {
        let mut d = ptr::null_mut();
        assert_eq!(reader_open_path(c(&file).as_ptr(), ptr::null(), 0, &mut d), ReaderStatus::Ok);
        let mut e = ptr::null_mut();
        assert_eq!(reader_edit_begin(d, ptr::null(), 0, c(&journals).as_ptr(), ptr::null(), &mut e), ReaderStatus::Ok);
        let mut st = ReaderEditState::default();

        // Text: the run under a tap; what a text would need; one no font has (U+FDD0, a
        // noncharacter) refused, unchanged.
        let r = runs(e, 0, at(100.0, 85.0));
        assert_eq!(r.len(), 1, "{r:?}");
        let (run, text) = (r[0].0, r[0].1.clone());
        assert!(text == "Hello mobile reader" && run.editable == 1, "{run:?} {text}");
        let mut set = ReaderTextSetting::default();
        assert_eq!(reader_edit_check_text(e, 0, run.index, c"Hello Ärger \u{fdd0}\u{fdd1}".as_ptr(), &mut set), ReaderStatus::Ok);
        assert_eq!((set.substituted, set.refused), (0, 2), "{set:?}");
        assert_eq!(reader_edit_set_text(e, 0, run.index, c"Hello \u{fdd0}\u{fdd1}".as_ptr(), &mut set, &mut st), ReaderStatus::Unsupported);
        assert_eq!(runs(e, 0, at(100.0, 85.0))[0].1, "Hello mobile reader");
        assert_eq!(reader_edit_set_text(e, 0, run.index, c"Hello edited reader".as_ptr(), &mut set, &mut st), ReaderStatus::Ok);
        assert_eq!((runs(e, 0, at(100.0, 85.0))[0].1.as_str(), st.can_undo), ("Hello edited reader", 1));
        // A selection's area finds the runs it touches; none on blank paper.
        assert!(runs(e, 0, ReaderRect { x0: 0.0, y0: 0.0, x1: 612.0, y1: 400.0 }).len() == 1 && runs(e, 0, at(500.0, 700.0)).is_empty());

        // Images: the page's own, found under a tap, moved, removed, back by undo; one added.
        let im = images(e, 0);
        assert!(im.len() == 1 && im[0].movable == 1 && im[0].added == 0, "{im:?}");
        let mut i = 9;
        assert_eq!(reader_edit_image_at(e, 0, 120.0, 267.0, &mut i), ReaderStatus::Ok);
        assert_eq!(i, 0);
        assert_eq!(reader_edit_image_at(e, 0, 400.0, 600.0, &mut i), ReaderStatus::Ok);
        assert_eq!(i, -1);
        let to = ReaderRect { x0: 300.0, y0: 400.0, x1: 500.0, y1: 500.0 };
        assert_eq!(reader_edit_move_image(e, 0, 0, to, &mut st), ReaderStatus::Ok);
        let moved = images(e, 0)[0].rect;
        assert!((moved.x0 - 300.0).abs() < 1.0 && (moved.y1 - 500.0).abs() < 1.0, "{moved:?}");
        assert_eq!(reader_edit_delete_image(e, 0, 0, &mut st), ReaderStatus::Ok);
        assert!(images(e, 0).is_empty());
        assert_eq!(reader_edit_undo(e, &mut st), ReaderStatus::Ok);
        assert_eq!(images(e, 0).len(), 1);
        let mut jpeg = Vec::new();
        jpeg_encoder::Encoder::new(&mut jpeg, 80).encode(&[200u8; 16 * 16 * 3], 16, 16, jpeg_encoder::ColorType::Rgb).unwrap();
        assert_eq!(reader_edit_add_image(e, 1, ReaderRect { x0: 72.0, y0: 72.0, x1: 172.0, y1: 172.0 }, jpeg.as_ptr(), jpeg.len(), &mut st), ReaderStatus::Ok);
        let added = images(e, 1);
        assert!(added.len() == 1 && added[0].added == 1, "{added:?}");
        assert_eq!(reader_edit_move_image(e, 1, added[0].index, to, &mut st), ReaderStatus::Ok);
        assert_eq!(reader_edit_delete_image(e, 1, added[0].index, &mut st), ReaderStatus::Ok);

        // Pages: a turn lays out again (its sizes swap), as does its undo.
        assert_eq!(reader_edit_rotate_pages(e, [1u32].as_ptr(), 1, 90, &mut st), ReaderStatus::Ok);
        assert_eq!(st.pages_moved, 1);
        let mut shown = ptr::null_mut();
        assert_eq!(reader_edit_document(e, &mut shown), ReaderStatus::Ok);
        let mut size = ReaderSize::default();
        assert_eq!(reader_page_size(shown, 1, &mut size), ReaderStatus::Ok);
        assert_eq!((size.width, size.height), (792.0, 612.0));
        reader_close(shown);
        assert_eq!(reader_edit_undo(e, &mut st), ReaderStatus::Ok);
        assert_eq!(st.pages_moved, 1);
        // Reordered (the page map says where each came from), one removed, both undone.
        assert_eq!(reader_edit_set_pages(e, [1u32, 0].as_ptr(), 2, &mut st), ReaderStatus::Ok);
        let mut map = [9i32; 2];
        assert_eq!((reader_edit_page_map(e, map.as_mut_ptr(), 2), map), (2, [1, 0]));
        assert_eq!(reader_edit_set_pages(e, [0u32].as_ptr(), 1, &mut st), ReaderStatus::Ok);
        assert_eq!(st.page_count, 1);
        assert_eq!(reader_edit_undo(e, &mut st), ReaderStatus::Ok);
        assert_eq!(reader_edit_undo(e, &mut st), ReaderStatus::Ok);
        assert_eq!(st.page_count, 2);
        // Extracted: a new file of the second page; the session's document unchanged.
        let out = dir.join("extract.pdf");
        assert_eq!(reader_edit_extract_pages(e, [1u32].as_ptr(), 1, c(&out).as_ptr(), -1), ReaderStatus::Ok);
        let mut x = ptr::null_mut();
        assert_eq!(reader_open_path(c(&out).as_ptr(), ptr::null(), 0, &mut x), ReaderStatus::Ok);
        assert_eq!(reader_page_count(x), 1);
        reader_close(x);
        assert_eq!(reader_edit_state(e, &mut st), ReaderStatus::Ok);
        assert_eq!(st.page_count, 2);

        // Hostile arguments: a status each, never a panic, the document as it was.
        let rev = st.revision;
        let nan = ReaderRect { x0: f32::NAN, y0: 0.0, x1: 1.0, y1: 1.0 };
        let mut rr = ptr::null_mut();
        assert_eq!(reader_edit_text_runs(e, 9, at(1.0, 1.0), &mut rr), ReaderStatus::PageOutOfRange);
        assert_eq!(reader_edit_text_runs(e, 0, nan, &mut rr), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_text_runs(ptr::null(), 0, at(1.0, 1.0), &mut rr), ReaderStatus::InvalidArgument);
        assert!(reader_runs_items(ptr::null(), &mut 0).is_null());
        assert_eq!(reader_edit_check_text(e, 0, 999, c"x".as_ptr(), &mut set), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_set_text(e, 0, run.index, ptr::null(), ptr::null_mut(), &mut st), ReaderStatus::InvalidArgument);
        let bad = [0xffu8, 0xfe, 0];
        assert_eq!(reader_edit_set_text(e, 0, run.index, bad.as_ptr().cast(), ptr::null_mut(), &mut st), ReaderStatus::InvalidArgument);
        let long = CString::new("x".repeat(70_000)).unwrap();
        assert_eq!(reader_edit_set_text(e, 0, run.index, long.as_ptr(), ptr::null_mut(), &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_image_at(e, 0, f32::INFINITY, 1.0, &mut i), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_move_image(e, 0, 0, nan, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_move_image(e, 0, 0, at(5.0, 5.0), &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_move_image(e, 0, 7, to, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_delete_image(e, 0, 7, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_add_image(e, 0, to, b"GIF89a".as_ptr(), 6, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_add_image(e, 0, to, ptr::null(), 1 << 30, &mut st), ReaderStatus::InvalidArgument);
        let broken = [0xffu8, 0xd8, 0xff, 0xe0, 0, 0x10, 1, 2, 3];
        let s = reader_edit_add_image(e, 0, to, broken.as_ptr(), broken.len(), &mut st);
        assert!(s != ReaderStatus::Ok && s != ReaderStatus::Internal, "{s:?}");
        assert_eq!(reader_edit_rotate_pages(e, [0u32].as_ptr(), 1, 45, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_rotate_pages(e, ptr::null(), 3, 90, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_rotate_pages(e, [9u32].as_ptr(), 1, 90, &mut st), ReaderStatus::PageOutOfRange);
        assert_eq!(reader_edit_rotate_pages(e, [0u32].as_ptr(), 1 << 21, 90, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_set_pages(e, [0u32].as_ptr(), 0, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_set_pages(e, [0u32, 9].as_ptr(), 2, &mut st), ReaderStatus::PageOutOfRange);
        assert_eq!(reader_edit_extract_pages(e, [0u32].as_ptr(), 1, ptr::null(), -1), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_extract_pages(e, [9u32].as_ptr(), 1, c(&out).as_ptr(), -1), ReaderStatus::PageOutOfRange);
        assert_eq!(reader_edit_page_images(ptr::null(), 0, ptr::null_mut(), 0), 0);
        assert_eq!(reader_edit_state(e, &mut st), ReaderStatus::Ok);
        assert_eq!((st.revision, st.page_count), (rev, 2), "a refused call changed nothing");

        // A crash after the edits: the journal has them, and they come back.
        reader_edit_end(e);
        assert_eq!(reader_edit_begin(d, ptr::null(), 0, c(&journals).as_ptr(), ptr::null(), &mut e), ReaderStatus::Ok);
        assert!(reader_edit_recoverable(e) > 0);
        assert_eq!(reader_edit_recover(e, &mut st), ReaderStatus::Ok);
        assert_eq!(runs(e, 0, at(100.0, 85.0))[0].1, "Hello edited reader");
        reader_edit_end(e);
        reader_close(d);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

unsafe fn dirty_pages(e: *const ReaderEdit) -> Vec<u32> {
    let mut v = vec![ReaderDirty::default(); unsafe { reader_edit_dirty(e, ptr::null_mut(), 0) }];
    let n = unsafe { reader_edit_dirty(e, v.as_mut_ptr(), v.len()) };
    v.truncate(n);
    assert!(v.iter().all(|d| d.whole == 1), "{v:?}");
    v.iter().map(|d| d.page).collect()
}

unsafe fn page_size(e: *const ReaderEdit, page: u32) -> (f32, f32) {
    let mut shown = ptr::null_mut();
    assert_eq!(unsafe { reader_edit_document(e, &mut shown) }, ReaderStatus::Ok);
    let mut size = ReaderSize::default();
    assert_eq!(unsafe { reader_page_size(shown, page, &mut size) }, ReaderStatus::Ok);
    unsafe { reader_close(shown) };
    (size.width, size.height)
}

/// The page and Add menus' stamps and blank pages, the desktop's Stamp and Insert blank page: each
/// one undo step, journaled (the blank page's document with the edits) and recovered, saved; and
/// hostile arguments refused with a status, nothing changed.
#[test]
fn stamps_and_blank_pages_are_undo_steps_and_hostile_ones_are_refused() {
    let dir = std::env::temp_dir().join(format!("reader-stamp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let file = doc(&dir);
    let journals = dir.join("journals");
    let whole = ReaderRect { x0: 0.0, y0: 0.0, x1: 612.0, y1: 792.0 };
    let red = ReaderMarkupStyle { color: [0.8, 0.1, 0.1], opacity: 0.6, width: 36.0 };
    unsafe {
        let texts = |e: *const ReaderEdit, p: u32| runs(e, p, whole).into_iter().map(|r| r.1).collect::<Vec<_>>();
        let mut d = ptr::null_mut();
        assert_eq!(reader_open_path(c(&file).as_ptr(), ptr::null(), 0, &mut d), ReaderStatus::Ok);
        let mut e = ptr::null_mut();
        assert_eq!(reader_edit_begin(d, ptr::null(), 0, c(&journals).as_ptr(), ptr::null(), &mut e), ReaderStatus::Ok);
        let mut st = ReaderEditState::default();

        // A stamp on both pages, numbered: in their text, those pages redrawn, one step.
        assert_eq!(reader_edit_add_stamp(e, [1u32, 0, 1].as_ptr(), 3, c"Page {page} of {pages}".as_ptr(), READER_STAMP_TOP_RIGHT, &red, &mut st), ReaderStatus::Ok);
        assert!(texts(e, 0).contains(&"Page 1 of 2".into()) && texts(e, 1).contains(&"Page 2 of 2".into()), "{:?} {:?}", texts(e, 0), texts(e, 1));
        assert_eq!((dirty_pages(e), st.can_undo, st.pages_moved), (vec![0, 1], 1, 0));
        assert_eq!(reader_edit_undo(e, &mut st), ReaderStatus::Ok);
        assert!(!texts(e, 0).contains(&"Page 1 of 2".into()));
        assert_eq!(reader_edit_redo(e, &mut st), ReaderStatus::Ok);
        assert!(texts(e, 0).contains(&"Page 1 of 2".into()));
        // A watermark with the file's name.
        let grey = ReaderMarkupStyle { color: [0.5, 0.5, 0.5], opacity: 0.25, width: 72.0 };
        assert_eq!(reader_edit_add_stamp(e, [1u32].as_ptr(), 1, c" DRAFT {file} ".as_ptr(), READER_STAMP_WATERMARK, &grey, &mut st), ReaderStatus::Ok);
        assert!(texts(e, 1).contains(&"DRAFT doc".into()), "{:?}", texts(e, 1));

        // A blank page after the first, its size: one step, new in the page map, nothing on it.
        assert_eq!(reader_edit_insert_blank_page(e, 0, 0.0, 0.0, &mut st), ReaderStatus::Ok);
        assert_eq!((st.page_count, st.pages_moved), (3, 1));
        let mut map = [9i32; 3];
        assert_eq!((reader_edit_page_map(e, map.as_mut_ptr(), 3), map), (3, [0, -1, 1]));
        assert_eq!(page_size(e, 1), (612.0, 792.0));
        assert!(texts(e, 1).is_empty());
        // One of its own size before the first, then undone.
        assert_eq!(reader_edit_insert_blank_page(e, -1, 300.0, 400.0, &mut st), ReaderStatus::Ok);
        assert_eq!((st.page_count, page_size(e, 0)), (4, (300.0, 400.0)));
        assert_eq!(reader_edit_undo(e, &mut st), ReaderStatus::Ok);
        assert_eq!(st.page_count, 3);

        // Hostile arguments: a status each, never a panic, the document as it was.
        let rev = st.revision;
        let t = c"Approved".as_ptr();
        assert_eq!(reader_edit_add_stamp(ptr::null_mut(), [0u32].as_ptr(), 1, t, 0, &red, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_add_stamp(e, [0u32].as_ptr(), 1, t, 10, &red, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_add_stamp(e, [0u32].as_ptr(), 1, t, 0, ptr::null(), &mut st), ReaderStatus::InvalidArgument);
        for width in [0.0, -5.0, 2000.0, f32::NAN, f32::INFINITY] {
            let s = ReaderMarkupStyle { width, ..red };
            assert_eq!(reader_edit_add_stamp(e, [0u32].as_ptr(), 1, t, 0, &s, &mut st), ReaderStatus::InvalidArgument, "{width}");
        }
        let nan = ReaderMarkupStyle { color: [f32::NAN, 0.0, 0.0], ..red };
        assert_eq!(reader_edit_add_stamp(e, [0u32].as_ptr(), 1, t, 0, &nan, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_add_stamp(e, [0u32].as_ptr(), 1, ptr::null(), 0, &red, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_add_stamp(e, [0u32].as_ptr(), 1, c"  ".as_ptr(), 0, &red, &mut st), ReaderStatus::InvalidArgument);
        let bad = [0xffu8, 0xfe, 0];
        assert_eq!(reader_edit_add_stamp(e, [0u32].as_ptr(), 1, bad.as_ptr().cast(), 0, &red, &mut st), ReaderStatus::InvalidArgument);
        let long = CString::new("x".repeat(5000)).unwrap();
        assert_eq!(reader_edit_add_stamp(e, [0u32].as_ptr(), 1, long.as_ptr(), 0, &red, &mut st), ReaderStatus::InvalidArgument);
        // What the standard fonts can't show (refused by the stamp itself, rolled back).
        assert_eq!(reader_edit_add_stamp(e, [0u32].as_ptr(), 1, c"\u{65e5}\u{672c}".as_ptr(), 0, &red, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_add_stamp(e, ptr::null(), 1, t, 0, &red, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_add_stamp(e, [9u32].as_ptr(), 1, t, 0, &red, &mut st), ReaderStatus::PageOutOfRange);
        assert_eq!(reader_edit_add_stamp(e, [0u32].as_ptr(), 1 << 21, t, 0, &red, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_insert_blank_page(ptr::null_mut(), 0, 0.0, 0.0, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_insert_blank_page(e, -2, 0.0, 0.0, &mut st), ReaderStatus::PageOutOfRange);
        assert_eq!(reader_edit_insert_blank_page(e, 3, 0.0, 0.0, &mut st), ReaderStatus::PageOutOfRange);
        for (w, h) in [(-1.0, 400.0), (0.0, 400.0), (300.0, 0.0), (20_000.0, 400.0), (f32::NAN, 400.0), (300.0, f32::INFINITY)] {
            assert_eq!(reader_edit_insert_blank_page(e, 0, w, h, &mut st), ReaderStatus::InvalidArgument, "{w} x {h}");
        }
        assert_eq!(reader_edit_state(e, &mut st), ReaderStatus::Ok);
        assert_eq!((st.revision, st.page_count), (rev, 3), "a refused call changed nothing");

        // A crash after the edits: the journal has them, the blank page's document with them.
        reader_edit_end(e);
        assert_eq!(reader_edit_begin(d, ptr::null(), 0, c(&journals).as_ptr(), ptr::null(), &mut e), ReaderStatus::Ok);
        assert_eq!(reader_edit_recoverable(e), 3);
        assert_eq!(reader_edit_recover(e, &mut st), ReaderStatus::Ok);
        assert_eq!(st.page_count, 3);
        assert!(texts(e, 0).contains(&"Page 1 of 2".into()) && texts(e, 1).is_empty() && texts(e, 2).contains(&"DRAFT doc".into()));
        // Saved: the file has them.
        assert_eq!(reader_edit_save(e, -1, ptr::null_mut(), &mut st), ReaderStatus::Ok);
        reader_edit_end(e);
        reader_close(d);
        let mut x = ptr::null_mut();
        assert_eq!(reader_open_path(c(&file).as_ptr(), ptr::null(), 0, &mut x), ReaderStatus::Ok);
        assert_eq!(reader_page_count(x), 3);
        let mut size = ReaderSize::default();
        assert_eq!(reader_page_size(x, 1, &mut size), ReaderStatus::Ok);
        assert_eq!((size.width, size.height), (612.0, 792.0));
        reader_close(x);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file's pages inserted, by path and by descriptor, each one undo step, new in the page map; kept
/// in the journal (a crash brings them back without the file); in the file once saved. Hostile
/// arguments refused with a status, nothing changed.
#[test]
fn a_files_pages_go_in_as_one_step_and_hostile_ones_are_refused() {
    use std::os::fd::AsRawFd;
    let dir = std::env::temp_dir().join(format!("reader-insert-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let file = doc(&dir);
    let other = dir.join("other.pdf");
    std::fs::copy(&file, &other).unwrap();
    let journals = dir.join("journals");
    unsafe {
        let mut d = ptr::null_mut();
        assert_eq!(reader_open_path(c(&file).as_ptr(), ptr::null(), 0, &mut d), ReaderStatus::Ok);
        let mut e = ptr::null_mut();
        assert_eq!(reader_edit_begin(d, ptr::null(), 0, c(&journals).as_ptr(), ptr::null(), &mut e), ReaderStatus::Ok);
        let mut st = ReaderEditState::default();

        // By path, after the first page: its two pages, new in the page map, one step.
        assert_eq!(reader_edit_insert_file(e, c(&other).as_ptr(), -1, ptr::null(), 0, 1, &mut st), ReaderStatus::Ok);
        assert_eq!((st.page_count, st.pages_moved, st.can_undo), (4, 1, 1));
        let mut map = [9i32; 4];
        assert_eq!((reader_edit_page_map(e, map.as_mut_ptr(), 4), map), (4, [0, -1, -1, 1]));
        // By descriptor, after the last, then undone.
        let f = std::fs::File::open(&other).unwrap();
        assert_eq!(reader_edit_insert_file(e, ptr::null(), f.as_raw_fd(), ptr::null(), 0, 4, &mut st), ReaderStatus::Ok);
        assert_eq!(st.page_count, 6);
        assert_eq!(reader_edit_undo(e, &mut st), ReaderStatus::Ok);
        assert_eq!(st.page_count, 4);
        let rev = st.revision;

        // Refused, nothing changed: past the end, no such file, not a PDF, no session, neither path nor descriptor.
        std::fs::write(dir.join("not.pdf"), b"not a pdf").unwrap();
        assert_eq!(reader_edit_insert_file(e, c(&other).as_ptr(), -1, ptr::null(), 0, 5, &mut st), ReaderStatus::PageOutOfRange);
        assert_eq!(reader_edit_insert_file(e, c(&dir.join("none.pdf")).as_ptr(), -1, ptr::null(), 0, 0, &mut st), ReaderStatus::Io);
        assert_ne!(reader_edit_insert_file(e, c(&dir.join("not.pdf")).as_ptr(), -1, ptr::null(), 0, 0, &mut st), ReaderStatus::Ok);
        assert_eq!(reader_edit_insert_file(ptr::null_mut(), c(&other).as_ptr(), -1, ptr::null(), 0, 0, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_insert_file(e, ptr::null(), -1, ptr::null(), 0, 0, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_state(e, &mut st), ReaderStatus::Ok);
        assert_eq!((st.revision, st.page_count), (rev, 4), "a refused call changed nothing");

        // A crash, the inserted file gone: the journal has its pages.
        reader_edit_end(e);
        std::fs::remove_file(&other).unwrap();
        assert_eq!(reader_edit_begin(d, ptr::null(), 0, c(&journals).as_ptr(), ptr::null(), &mut e), ReaderStatus::Ok);
        assert_eq!(reader_edit_recoverable(e), 1);
        assert_eq!(reader_edit_recover(e, &mut st), ReaderStatus::Ok);
        assert_eq!(st.page_count, 4);
        // Saved: the file has them.
        assert_eq!(reader_edit_save(e, -1, ptr::null_mut(), &mut st), ReaderStatus::Ok);
        reader_edit_end(e);
        reader_close(d);
        assert_eq!(reader_open_path(c(&file).as_ptr(), ptr::null(), 0, &mut d), ReaderStatus::Ok);
        assert_eq!(reader_page_count(d), 4);
        reader_close(d);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
