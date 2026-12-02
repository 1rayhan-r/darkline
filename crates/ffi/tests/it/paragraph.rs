//! Paragraphs edited through the C interface: a page's blocks told, a paragraph opened and its
//! text as typed previewed (carets by UTF-16 code unit, glyphs drawn) and set, one undo step,
//! offering to close up the space it left, and closed up; hostile arguments refused with a status.

use super::pdf;
use reader::*;
use std::ffi::CString;
use std::ptr;

/// A page with two paragraphs in Helvetica: four lines, a gap, and two.
fn doc(dir: &std::path::Path) -> std::path::PathBuf {
    let a = "BT /F1 12 Tf 14 TL 72 700 Td (The quick brown fox jumps over the lazy dog again and) Tj T* (again, while the reader watches the page go by in the) Tj T* (morning light, and the text keeps flowing along the) Tj T* (column until it ends here.) Tj 0 -28 Td (A second paragraph follows below the first one, and it) Tj T* (also runs over two lines of the page.) Tj ET";
    let bytes = pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{a}\nendstream", a.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
    ]);
    std::fs::create_dir_all(dir).unwrap();
    let f = dir.join("doc.pdf");
    std::fs::write(&f, bytes).unwrap();
    f
}

fn c(p: &std::path::Path) -> CString {
    CString::new(p.to_str().unwrap()).unwrap()
}

/// Page 0's blocks: each one's lines, whether it's a paragraph's edit, and why not.
unsafe fn blocks(e: *const ReaderEdit) -> Vec<(Vec<ReaderRect>, bool, String)> {
    let mut b = ptr::null_mut();
    assert_eq!(unsafe { reader_edit_text_blocks(e, 0, ptr::null(), 0, ptr::null(), &mut b) }, ReaderStatus::Ok);
    let (mut n, mut ln, mut sn) = (0, 0, 0);
    let items = unsafe { std::slice::from_raw_parts(reader_text_blocks_items(b, &mut n), n) }.to_vec();
    let lines = unsafe { std::slice::from_raw_parts(reader_text_blocks_lines(b, &mut ln), ln) }.to_vec();
    let s = unsafe { std::slice::from_raw_parts(reader_text_blocks_strings(b, &mut sn), sn) }.to_vec();
    unsafe { reader_text_blocks_free(b) };
    items.iter().map(|i| (lines[i.lines_offset as usize..][..i.lines_count as usize].to_vec(), i.editable == 1, String::from_utf8_lossy(&s[i.why_offset as usize..][..i.why_len as usize]).into_owned())).collect()
}

#[test]
fn a_paragraph_is_previewed_set_and_closed_up_and_hostile_calls_are_refused() {
    let dir = std::env::temp_dir().join(format!("reader-paragraph-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let f = doc(&dir);
    unsafe {
        let mut d = ptr::null_mut();
        assert_eq!(reader_open_path(c(&f).as_ptr(), ptr::null(), 0, &mut d), ReaderStatus::Ok);
        let mut e = ptr::null_mut();
        assert_eq!(reader_edit_begin(d, ptr::null(), 0, c(&dir.join("journals")).as_ptr(), ptr::null(), &mut e), ReaderStatus::Ok);
        // The four lines are one paragraph's edit.
        let all = blocks(e);
        let (lines, _, _) = all.iter().find(|b| b.0.len() == 4).cloned().unwrap_or_else(|| panic!("no four-line block in {all:?}"));
        assert!(all.iter().any(|b| b.0.len() == 4 && b.1), "{all:?}");
        let mut p = ptr::null_mut();
        assert_eq!(reader_paragraph_open(e, 0, lines.as_ptr(), lines.len(), 2.0, &mut p), ReaderStatus::Ok);
        let mut buf = vec![0u8; reader_paragraph_text(p, ptr::null_mut(), 0)];
        reader_paragraph_text(p, buf.as_mut_ptr(), buf.len());
        let from = String::from_utf8(buf).unwrap();
        assert!(from.starts_with("The quick brown fox") && from.ends_with("ends here."), "{from}");
        // Shorter, with a letter of two bytes and one code unit: a caret at each code unit's
        // boundary, the lines set anew drawn.
        let short = "The quick brown fox jumps over the lazy dog, café and all, until it ends here.";
        let mut info = ReaderParagraphInfo::default();
        assert_eq!(reader_paragraph_preview(p, CString::new(short).unwrap().as_ptr(), &mut info), ReaderStatus::Ok);
        let mut n = 0;
        let carets = std::slice::from_raw_parts(reader_paragraph_carets(p, &mut n), n);
        assert_eq!(n, short.encode_utf16().count() + 1);
        assert!(carets.windows(2).all(|w| w[1].baseline >= w[0].baseline - 0.01), "carets go back up a line");
        assert!(info.rect.x1 > info.rect.x0 && info.overflow == 0, "{info:?}");
        let (w, h) = (((info.rect.x1 - info.rect.x0) * 2.0).ceil() as u32 + 4, ((info.rect.y1 - info.rect.y0) * 2.0).ceil() as u32 + 4);
        let mut px = vec![0u8; (w * h * 4) as usize];
        assert_eq!(reader_paragraph_draw(p, 2.0, info.rect.x0 - 1.0, info.rect.y0 - 1.0, w, h, px.as_mut_ptr(), (w * 4) as usize, px.len()), ReaderStatus::Ok);
        assert!(px.chunks(4).any(|c| c[3] == 255 && c[0] < 128), "no glyph drawn");
        // Drawn as Fit would set it, a fit out of range refused.
        assert_eq!(reader_paragraph_preview_fit(p, CString::new(short).unwrap().as_ptr(), 0.95, &mut info), ReaderStatus::Ok);
        assert_eq!(reader_paragraph_preview_fit(p, CString::new(short).unwrap().as_ptr(), 0.5, ptr::null_mut()), ReaderStatus::InvalidArgument);
        // A character no font has: refused, nothing previewed anew.
        assert_eq!(reader_paragraph_preview(p, c"The \u{fdd0}\u{fdd1} end.".as_ptr(), ptr::null_mut()), ReaderStatus::InvalidArgument);
        // Set: two lines shorter, closing up offered; closed up, once.
        let mut st = ReaderEditState::default();
        let mut cu = ReaderCloseUp::default();
        assert_eq!(reader_edit_set_paragraph(e, 0, lines.as_ptr(), lines.len(), CString::new(short).unwrap().as_ptr(), READER_GROW_PUSH, 1.0, &mut cu, &mut st), ReaderStatus::Ok);
        assert_eq!(st.can_undo, 1);
        assert!(cu.offered == 1 && (cu.by - 14.0 * (cu.by / 14.0).round()).abs() < 0.01 && cu.by >= 14.0, "{cu:?}");
        assert_eq!(reader_edit_close_up(e, &mut st), ReaderStatus::Ok);
        assert_eq!(reader_edit_close_up(e, &mut st), ReaderStatus::InvalidArgument);
        // A line opened in place: drawn on paper beyond its text too (what it said hidden).
        let mut l = ptr::null_mut();
        assert_eq!(reader_paragraph_open_run(e, 0, 0, 2.0, &mut l), ReaderStatus::Ok);
        assert_eq!(reader_paragraph_preview(l, c"The quick".as_ptr(), &mut info), ReaderStatus::Ok);
        let mut ground = vec![0u8; 40 * 10 * 4];
        assert_eq!(reader_paragraph_draw(l, 1.0, info.rect.x1 + 5.0, info.rect.y0, 40, 10, ground.as_mut_ptr(), 160, ground.len()), ReaderStatus::Ok);
        assert!(ground.chunks(4).all(|c| c == [255; 4]), "a line's drawing isn't paper beyond its text");
        reader_paragraph_free(l);
        // Hostile arguments.
        assert_eq!(reader_paragraph_open(e, 0, ptr::null(), 0, 1.0, &mut p), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_set_paragraph(e, 0, lines.as_ptr(), lines.len(), c"x".as_ptr(), 9, 1.0, ptr::null_mut(), &mut st), ReaderStatus::InvalidArgument);
        let nan = [ReaderRect { x0: f32::NAN, y0: 0.0, x1: 1.0, y1: 1.0 }];
        assert_eq!(reader_edit_set_paragraph(e, 0, nan.as_ptr(), 1, c"x".as_ptr(), READER_GROW_PUSH, 1.0, ptr::null_mut(), &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_paragraph_draw(p, 1.0, 0.0, 0.0, 10, 10, ptr::null_mut(), 40, 400), ReaderStatus::InvalidArgument);
        reader_paragraph_free(p);
        reader_edit_end(e);
        reader_close(d);
    }
}
