//! Text boxes typed in place through the C interface (the phones' as the desktop's): how the text
//! is set as it's typed (its lines and carets in UTF-16 code units), its glyphs drawn as the page
//! will draw them, the box kept as one edit, and the page under it drawn without it.

use super::edit::{annots, begin, open, setup};
use reader::*;
use std::ptr;

#[test]
fn a_text_box_is_set_drawn_kept_and_left_out() {
    let (file, journals) = setup("text-box");
    unsafe {
        // Set as typed: wrapped at the box's width, a line break kept, "é" one code unit.
        let text = "Caf\u{e9} au lait, wrapped across lines\nand a second paragraph";
        let ctext = std::ffi::CString::new(text).unwrap();
        let rect = ReaderRect { x0: 72.0, y0: 100.0, x1: 200.0, y1: 160.0 };
        let mut l = ptr::null_mut();
        assert_eq!(reader_text_box_layout(ctext.as_ptr(), rect, 12.0, &mut l), ReaderStatus::Ok);
        let (mut n, mut nc) = (0, 0);
        let lines = std::slice::from_raw_parts(reader_text_box_lines(l, &mut n), n).to_vec();
        let carets = std::slice::from_raw_parts(reader_text_box_carets(l, &mut nc), nc).to_vec();
        assert!(lines.len() >= 3, "{lines:?}");
        assert_eq!((lines[0].start, lines.last().unwrap().end), (0, text.encode_utf16().count() as u32));
        for (k, line) in lines.iter().enumerate() {
            let c = &carets[line.carets_offset as usize..][..(line.end - line.start + 1) as usize];
            assert!(c.windows(2).all(|w| w[0] <= w[1]) && c[0] >= rect.x0, "line {k}: {c:?}");
            assert!(line.top < line.bottom && (k == 0 || line.top >= lines[k - 1].bottom - 0.5), "{lines:?}");
        }
        let (mut w, mut h) = (0.0, 0.0);
        reader_text_box_extent(l, &mut w, &mut h);
        assert!(w > 0.0 && w <= 128.0 + 1.0 && (h - (lines.last().unwrap().bottom - rect.y0)).abs() < 4.0, "{w} x {h}");
        // Drawn in red where its glyphs are, at 2 pixels a point; nothing elsewhere.
        let (pw, ph) = ((w * 2.0).ceil() as u32, (h * 2.0).ceil() as u32);
        let mut px = vec![0u8; (pw * ph * 4) as usize];
        assert_eq!(reader_text_box_draw(l, [1.0f32, 0.0, 0.0].as_ptr(), 2.0, rect.x0, rect.y0, pw, ph, px.as_mut_ptr(), (pw * 4) as usize, px.len()), ReaderStatus::Ok);
        let ink: Vec<&[u8]> = px.chunks(4).filter(|p| p[3] > 0).collect();
        assert!(ink.len() > 500 && ink.iter().all(|p| p[1] == 0 && p[2] == 0 && p[0] <= p[3]), "{}", ink.len());
        reader_text_box_free(l);
        // What can't be set: no size, a letter no font has.
        assert_eq!(reader_text_box_layout(ctext.as_ptr(), rect, 0.0, &mut l), ReaderStatus::InvalidArgument);
        assert_eq!(reader_text_box_layout(c"\u{10FFFD}".as_ptr(), rect, 12.0, &mut l), ReaderStatus::Unsupported);

        // Kept: a box added, then its text, rectangle, size and colour set as one edit.
        let d = open(&file);
        let e = begin(d, &journals);
        let mut st = ReaderEditState::default();
        let red = ReaderMarkupStyle { color: [1.0, 0.0, 0.0], opacity: 1.0, width: 12.0 };
        assert_eq!(reader_edit_add_text_box(e, 0, rect, c"First".as_ptr(), &red, &mut st), ReaderStatus::Ok);
        let (mut page, mut index, mut id) = (0, 0, 0);
        assert!(reader_edit_last_added(e, &mut page, &mut index, &mut id));
        let mut place = u32::MAX;
        assert_eq!((reader_edit_annot_place(e, 0, id, &mut place), place), (ReaderStatus::Ok, index));
        assert_eq!(reader_edit_annot_place(e, 0, id + 999, &mut place), ReaderStatus::InvalidArgument);
        let blue = ReaderMarkupStyle { color: [0.0, 0.0, 1.0], opacity: 1.0, width: 18.0 };
        let to = ReaderRect { x0: 100.0, y0: 300.0, x1: 260.0, y1: 330.0 };
        assert_eq!(reader_edit_set_text_box(e, 0, id, to, c"Second".as_ptr(), &blue, &mut st), ReaderStatus::Ok);
        let a = annots(e, 0);
        assert_eq!((a.len(), a[0].1, a[0].3.as_str()), (1, READER_MARKUP_TEXT_BOX, "Second"));
        assert!((a[0].2.x0 - to.x0).abs() < 1.0 && (a[0].2.y1 - to.y1).abs() < 1.0, "{:?}", a[0].2);
        assert_eq!(reader_edit_undo(e, &mut st), ReaderStatus::Ok);
        assert_eq!(annots(e, 0)[0].3, "First");
        assert_eq!(reader_edit_set_text_box(e, 0, id, to, c"".as_ptr(), &blue, &mut st), ReaderStatus::InvalidArgument);

        // The page under the box without it: as the file was, where the box is drawn.
        let mut shown = ptr::null_mut();
        assert_eq!(reader_edit_document(e, &mut shown), ReaderStatus::Ok);
        let tile = |doc: *const ReaderDocument, hidden: Option<u32>| {
            let (w, h) = (300u32, 140u32);
            let mut px = vec![0u8; (w * h * 4) as usize];
            let s = match hidden {
                Some(i) => reader_render_hiding(doc, 0, 2.0, 120, 180, w, h, px.as_mut_ptr(), (w * 4) as usize, px.len(), ptr::null(), READER_RENDER_RGBX, i, ptr::null_mut()),
                None => reader_render(doc, 0, 2.0, 120, 180, w, h, px.as_mut_ptr(), (w * 4) as usize, px.len(), ptr::null(), READER_RENDER_RGBX, ptr::null_mut()),
            };
            assert_eq!(s, ReaderStatus::Ok);
            px
        };
        assert!(tile(shown, None) != tile(d, None), "the box is drawn");
        assert!(tile(shown, Some(index)) == tile(d, None), "left out, the page as it was");
        reader_close(shown);
        reader_edit_end(e);
        reader_close(d);
    }
}
