//! A real bug's guard: a stamp placed through the C interface didn't move or resize (the phones'
//! drag, their resize handles and screen readers' move actions did nothing; 37742fe6).

use super::pdf;
use reader::*;
use std::ffi::CString;
use std::ptr;

fn setup(name: &str) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("reader-stamps-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let a = "BT /F1 24 Tf 72 700 Td (A page to stamp) Tj ET";
    let bytes = pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{a}\nendstream", a.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ]);
    let file = dir.join("doc.pdf");
    std::fs::write(&file, bytes).unwrap();
    (file, dir.join("journals"), dir.join("stamps"))
}

fn c(s: &str) -> CString {
    CString::new(s).unwrap()
}

/// Annotation `id`'s rectangle on page 0.
unsafe fn rect_of(e: *const ReaderEdit, id: u64) -> ReaderRect {
    let mut a = ptr::null_mut();
    assert_eq!(unsafe { reader_edit_annots(e, 0, &mut a) }, ReaderStatus::Ok);
    let mut n = 0;
    let r = unsafe { std::slice::from_raw_parts(reader_annots_items(a, &mut n), n) }.iter().find(|i| i.id == id).map(|i| i.rect).unwrap();
    unsafe { reader_annots_free(a) };
    r
}

#[test]
fn a_placed_stamp_moves_and_resizes() {
    let (file, journals, dir) = setup("move");
    let (file_c, jc, dir_c) = (c(file.to_str().unwrap()), c(journals.to_str().unwrap()), c(dir.to_str().unwrap()));
    unsafe {
        let mut d = ptr::null_mut();
        assert_eq!(reader_open_path(file_c.as_ptr(), ptr::null(), 0, &mut d), ReaderStatus::Ok);
        let mut e = ptr::null_mut();
        assert_eq!(reader_edit_begin(d, ptr::null(), 0, jc.as_ptr(), ptr::null(), &mut e), ReaderStatus::Ok);
        let mut l = ptr::null_mut();
        assert_eq!(reader_stamps_open(dir_c.as_ptr(), &mut l), ReaderStatus::Ok);
        let mut st = ReaderEditState::default();
        let fill = ReaderStampFill { word: c"Approved".as_ptr(), name: c"Ada Lovelace".as_ptr(), date: c"1 Dec 2026".as_ptr() };
        assert_eq!(reader_edit_place_stamp(e, l, c"approved".as_ptr(), &fill, 0, 300.0, 300.0, 140.0, 0.0, &mut st), ReaderStatus::Ok);
        let (mut page, mut index, mut id) = (9u32, 9u32, 0u64);
        assert!(reader_edit_last_added(e, &mut page, &mut index, &mut id));
        let near = |a: ReaderRect, b: ReaderRect| [a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1].iter().all(|d| d.abs() < 0.01);
        let r = rect_of(e, id);
        let moved = ReaderRect { x0: r.x0 + 40.0, y0: r.y0 + 20.0, x1: r.x1 + 40.0, y1: r.y1 + 20.0 };
        assert_eq!(reader_edit_move_annot(e, 0, id, moved, &mut st), ReaderStatus::Ok);
        assert!(near(rect_of(e, id), moved));
        let bigger = ReaderRect { x1: moved.x0 + (r.x1 - r.x0) * 1.5, y1: moved.y0 + (r.y1 - r.y0) * 1.5, ..moved };
        assert_eq!(reader_edit_move_annot(e, 0, id, bigger, &mut st), ReaderStatus::Ok);
        assert!(near(rect_of(e, id), bigger));
        reader_edit_end(e);
        reader_stamps_free(l);
        reader_close(d);
    }
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}
