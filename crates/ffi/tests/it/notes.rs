//! Notes through the C interface, as the phones use them: a highlight carrying a comment made
//! from a selection (the one the change added, its words set afterwards), the words it covers,
//! where the markers go (never over text), and pages drawn without notes for the app to draw.

use super::pdf;
use reader::*;
use std::ffi::CString;
use std::ptr;

const YELLOW: ReaderMarkupStyle = ReaderMarkupStyle { color: [1.0, 0.85, 0.0], opacity: 0.4, width: 1.0 };

fn doc_file(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("reader-notes-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let a = "BT /F1 24 Tf 72 700 Td (Hello mobile reader) Tj ET";
    let bytes = pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{a}\nendstream", a.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ]);
    let file = dir.join("doc.pdf");
    std::fs::write(&file, bytes).unwrap();
    (file, dir.join("journals"))
}

unsafe fn text(d: *const ReaderDocument, page: u32, index: u32, field: u32) -> String {
    let n = unsafe { reader_document_annot_text(d, page, index, field, ptr::null_mut(), 0) };
    let mut b = vec![0u8; n];
    let n = unsafe { reader_document_annot_text(d, page, index, field, b.as_mut_ptr(), b.len()) };
    String::from_utf8(b[..n.min(b.len())].to_vec()).unwrap()
}

unsafe fn markers(d: *const ReaderDocument, zoom: f32, room: f32) -> Vec<ReaderNoteMarker> {
    let mut v = vec![ReaderNoteMarker::default(); unsafe { reader_document_note_markers(d, 0, zoom, room, 20.0, 16.0, 12.0, ptr::null_mut(), 0) }];
    let n = unsafe { reader_document_note_markers(d, 0, zoom, room, 20.0, 16.0, 12.0, v.as_mut_ptr(), v.len()) };
    v.truncate(n);
    v
}

unsafe fn edited(e: *const ReaderEdit) -> *mut ReaderDocument {
    let mut d = ptr::null_mut();
    assert_eq!(unsafe { reader_edit_document(e, &mut d) }, ReaderStatus::Ok);
    d
}

/// Pixels of page 0 at 1x that aren't white, drawn with `flags`.
unsafe fn inked(d: *const ReaderDocument, flags: u32) -> usize {
    let (w, h) = (612u32, 792u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    assert_eq!(unsafe { reader_render(d, 0, 1.0, 0, 0, w, h, px.as_mut_ptr(), (w * 4) as usize, px.len(), ptr::null(), READER_RENDER_RGBX | flags, ptr::null_mut()) }, ReaderStatus::Ok);
    px.chunks(4).filter(|p| p[0] < 200 || p[1] < 200 || p[2] < 200).count()
}

#[test]
fn a_highlight_carries_a_note_and_markers_stay_off_the_text() {
    let (file, journals) = doc_file("mobile");
    let path = CString::new(file.to_str().unwrap()).unwrap();
    let jdir = CString::new(journals.to_str().unwrap()).unwrap();
    unsafe {
        let mut d = ptr::null_mut();
        assert_eq!(reader_open_path(path.as_ptr(), ptr::null(), 0, &mut d), ReaderStatus::Ok);
        let mut e = ptr::null_mut();
        assert_eq!(reader_edit_begin(d, ptr::null(), 0, jdir.as_ptr(), ptr::null(), &mut e), ReaderStatus::Ok);
        let mut st = ReaderEditState::default();
        let (mut page, mut index, mut id) = (9u32, 9u32, 0u64);
        assert!(!reader_edit_last_added(e, &mut page, &mut index, &mut id), "nothing added yet");

        // Add note on a selection: a highlight on "mobile", the one added, its comment set after.
        let mut sel = ptr::null_mut();
        assert_eq!(reader_selection_new(d, &mut sel), ReaderStatus::Ok);
        assert_eq!(reader_selection_start(sel, 0, 170.0, 85.0, READER_SELECT_WORD), ReaderStatus::Ok);
        assert_eq!(reader_edit_mark_selection(e, sel, READER_MARKUP_HIGHLIGHT, &YELLOW, &mut st), ReaderStatus::Ok);
        reader_selection_free(sel);
        assert!(reader_edit_last_added(e, &mut page, &mut index, &mut id));
        assert_eq!((page, index), (0, 0));
        assert_eq!(reader_edit_restyle_annot(e, 0, id, &YELLOW, c"Why mobile?".as_ptr(), &mut st), ReaderStatus::Ok);
        assert!(!reader_edit_last_added(e, ptr::null_mut(), ptr::null_mut(), ptr::null_mut()), "a restyle adds nothing");

        let shown = edited(e);
        let mut list = [ReaderPageAnnot::default(); 4];
        assert_eq!(reader_document_annots(shown, 0, list.as_mut_ptr(), list.len()), 1);
        assert_eq!(list[0].kind, READER_MARKUP_HIGHLIGHT);
        assert_eq!(text(shown, 0, 0, READER_ANNOT_CONTENTS), "Why mobile?");
        assert_eq!(text(shown, 0, 0, READER_ANNOT_QUOTE), "mobile");
        // Its marker beside the line, nearer its words (the line's start), clear of the text.
        let m = markers(shown, 1.0, 0.0);
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].index, m[0].comment, m[0].side), (0, 1, 16.0));
        assert!(m[0].x >= 0.0 && m[0].x + m[0].side <= 72.0, "{:?}", m[0]);
        reader_close(shown);

        // A sticky note stays where it was put, at any zoom; the change added it.
        assert_eq!(reader_edit_add_note(e, 0, 400.0, 150.0, c"Sticky".as_ptr(), &YELLOW, &mut st), ReaderStatus::Ok);
        assert!(reader_edit_last_added(e, &mut page, &mut index, &mut id));
        assert_eq!((page, index), (0, 1));
        let shown = edited(e);
        let m = markers(shown, 2.0, 0.0);
        let note = m.iter().find(|m| m.comment == 0).expect("the note's marker");
        assert_eq!((note.index, note.x, note.y, note.side), (1, 800.0, 300.0, 20.0));
        // Drawn without notes, the page loses the note's icon and keeps the highlight.
        let (all, without) = (inked(shown, 0), inked(shown, READER_RENDER_NO_NOTES));
        let plain = inked(d, 0);
        assert!(without < all && without > plain, "plain {plain}, without notes {without}, all {all}");
        reader_close(shown);

        // Undone, nothing was added last.
        assert_eq!(reader_edit_undo(e, &mut st), ReaderStatus::Ok);
        assert!(!reader_edit_last_added(e, &mut page, &mut index, &mut id));

        // Hostile arguments: nothing, never a panic.
        assert!(markers(d, f32::NAN, 0.0).is_empty() && markers(d, 0.0, 0.0).is_empty() && markers(d, 1.0, -1.0).is_empty());
        assert_eq!(reader_document_note_markers(ptr::null(), 0, 1.0, 0.0, 20.0, 16.0, 12.0, ptr::null_mut(), 0), 0);
        assert_eq!(reader_document_note_markers(d, 99, 1.0, 0.0, 20.0, 16.0, 12.0, ptr::null_mut(), 0), 0);
        assert!(!reader_edit_last_added(ptr::null(), ptr::null_mut(), ptr::null_mut(), ptr::null_mut()));
        assert_eq!(text(d, 0, 0, 99), "");

        reader_edit_end(e);
        reader_close(d);
    }
}
