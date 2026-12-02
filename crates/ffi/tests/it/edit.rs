//! Saving through the C interface into a descriptor (the security audit's H-6).

use super::pdf;
use reader::*;
use std::ffi::CString;
use std::ptr;


fn c(p: &std::path::Path) -> CString {
    CString::new(p.to_str().unwrap()).unwrap()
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

/// Pixels of page 0 at 1x that aren't white, in the document handle given.
unsafe fn inked(d: *const ReaderDocument) -> usize {
    let (w, h) = (612u32, 792u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    assert_eq!(unsafe { reader_render(d, 0, 1.0, 0, 0, w, h, px.as_mut_ptr(), (w * 4) as usize, px.len(), ptr::null(), READER_RENDER_RGBX, ptr::null_mut()) }, ReaderStatus::Ok);
    px.chunks(4).filter(|p| p[0] < 200 || p[1] < 200 || p[2] < 200).count()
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
