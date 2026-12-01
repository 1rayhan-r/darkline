//! Stamps through the C interface: the library (kept, named, exported and imported, its
//! pictures drawn), a stamp placed (listed as turnable, its words for a screen reader), turned,
//! undone, recovered from a crash with its image, and hostile arguments refused.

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

unsafe fn string(f: impl Fn(*mut u8, usize) -> usize) -> String {
    let n = f(ptr::null_mut(), 0);
    let mut b = vec![0u8; n];
    let m = f(b.as_mut_ptr(), b.len());
    String::from_utf8(b[..m.min(n)].to_vec()).unwrap()
}

/// A 40 x 20 PNG, its left half opaque red.
fn half_red() -> Vec<u8> {
    let mut px = vec![0u8; 40 * 20 * 4];
    for y in 0..20 {
        for x in 0..20 {
            px[(y * 40 + x) * 4..(y * 40 + x) * 4 + 4].copy_from_slice(&[220, 30, 30, 255]);
        }
    }
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, 40, 20);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(&px).unwrap();
    }
    out
}

/// Page 0's annotations as edited: (id, kind, abilities, text).
unsafe fn listed(e: *const ReaderEdit) -> Vec<(u64, u32, u32, String)> {
    let mut a = ptr::null_mut();
    assert_eq!(unsafe { reader_edit_annots(e, 0, &mut a) }, ReaderStatus::Ok);
    let (mut n, mut sl) = (0, 0);
    let items = unsafe { std::slice::from_raw_parts(reader_annots_items(a, &mut n), n) };
    let strings = unsafe { reader_annots_strings(a, &mut sl) };
    let out = items.iter().map(|i| (i.id, i.kind, i.abilities, unsafe { String::from_utf8(std::slice::from_raw_parts(strings.add(i.text_offset as usize), i.text_len as usize).to_vec()).unwrap() })).collect();
    unsafe { reader_annots_free(a) };
    out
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
fn the_library_is_kept_exported_and_imported() {
    let (_, _, dir) = setup("lib");
    let dir_c = c(dir.to_str().unwrap());
    unsafe {
        let mut l = ptr::null_mut();
        assert_eq!(reader_stamps_open(dir_c.as_ptr(), &mut l), ReaderStatus::Ok);
        assert_eq!(reader_stamps_count(l), 0);
        assert_eq!(reader_stamps_set_name(l, c"Ada Lovelace".as_ptr()), ReaderStatus::Ok);
        let red = [0.75f32, 0.22, 0.17];
        assert_eq!(reader_stamps_add_words(l, c"Paid".as_ptr(), c"Paid {date}".as_ptr(), red.as_ptr(), READER_STAMP_BORDER_DOUBLE), ReaderStatus::Ok);
        let png = half_red();
        assert_eq!(reader_stamps_add_image(l, c"Seal".as_ptr(), png.as_ptr(), png.len(), false, 0.8), ReaderStatus::Ok);
        reader_stamps_free(l);
        // Opened again: kept.
        let mut l = ptr::null_mut();
        assert_eq!(reader_stamps_open(dir_c.as_ptr(), &mut l), ReaderStatus::Ok);
        assert_eq!(reader_stamps_count(l), 2);
        assert_eq!(string(|b, n| reader_stamps_name(l, b, n)), "Ada Lovelace");
        assert_eq!(string(|b, n| reader_stamps_label(l, 0, b, n)), "Paid");
        assert_eq!((reader_stamps_kind(l, 0), reader_stamps_kind(l, 1), reader_stamps_kind(l, 2)), (READER_STAMP_WORDS, READER_STAMP_IMAGE, 0));
        let id = string(|b, n| reader_stamps_id(l, 0, b, n));
        assert!(id.starts_with("reader-"));
        // Its picture: the size first, then the pixels, transparent around it.
        let fill = ReaderStampFill { word: ptr::null(), name: ptr::null(), date: c"1 Dec 2026".as_ptr() };
        let key = c(&id);
        let (mut w, mut h) = (0u32, 0u32);
        assert_eq!(reader_stamps_render(l, key.as_ptr(), &fill, 48, 400, ptr::null_mut(), 0, 0, &mut w, &mut h), ReaderStatus::Ok);
        assert!(w > h && h > 40, "{w} x {h}");
        let mut px = vec![0u8; (w * h * 4) as usize];
        assert_eq!(reader_stamps_render(l, key.as_ptr(), &fill, 48, 400, px.as_mut_ptr(), (w * 4) as usize, px.len(), &mut w, &mut h), ReaderStatus::Ok);
        assert_eq!(px[3], 0);
        assert!(px.chunks(4).filter(|p| p[3] > 200).count() > 200);
        // A standard stamp draws too, with no library stamp of that name.
        let word = ReaderStampFill { word: c"Genehmigt".as_ptr(), name: c"Ada".as_ptr(), date: c"1. Dez. 2026".as_ptr() };
        assert_eq!(reader_stamps_render(l, c"approved".as_ptr(), &word, 48, 400, ptr::null_mut(), 0, 0, &mut w, &mut h), ReaderStatus::Ok);
        // Exported, imported elsewhere once.
        let file = dir.with_extension("stamps");
        let file_c = c(file.to_str().unwrap());
        assert_eq!(reader_stamps_export(l, file_c.as_ptr()), ReaderStatus::Ok);
        let other = c(dir.with_file_name("other").to_str().unwrap());
        let mut o = ptr::null_mut();
        assert_eq!(reader_stamps_open(other.as_ptr(), &mut o), ReaderStatus::Ok);
        let mut added = 0u32;
        assert_eq!(reader_stamps_import(o, file_c.as_ptr(), &mut added), ReaderStatus::Ok);
        assert_eq!((added, reader_stamps_count(o)), (2, 2));
        assert_eq!(reader_stamps_import(o, file_c.as_ptr(), &mut added), ReaderStatus::Ok);
        assert_eq!(added, 0);
        reader_stamps_free(o);
        // Removed.
        assert_eq!(reader_stamps_remove(l, key.as_ptr()), ReaderStatus::Ok);
        assert_eq!(reader_stamps_count(l), 1);
        // Hostile: a status each, never a panic.
        let nan = [f32::NAN, 0.0, 0.0];
        assert_eq!(reader_stamps_add_words(l, ptr::null(), c"x".as_ptr(), nan.as_ptr(), 0), ReaderStatus::InvalidArgument);
        assert_eq!(reader_stamps_add_words(l, ptr::null(), c"x".as_ptr(), red.as_ptr(), 9), ReaderStatus::InvalidArgument);
        assert_ne!(reader_stamps_add_image(l, ptr::null(), b"junk".as_ptr(), 4, true, 1.0), ReaderStatus::Ok);
        assert_eq!(reader_stamps_add_image(l, ptr::null(), ptr::null(), 0, true, 1.0), ReaderStatus::InvalidArgument);
        assert_eq!(reader_stamps_render(l, c"no-such".as_ptr(), &fill, 48, 400, ptr::null_mut(), 0, 0, &mut w, &mut h), ReaderStatus::InvalidArgument);
        assert_eq!(reader_stamps_render(l, c"approved".as_ptr(), &fill, 0, 400, ptr::null_mut(), 0, 0, &mut w, &mut h), ReaderStatus::InvalidArgument);
        assert_eq!(reader_stamps_render(l, c"approved".as_ptr(), &fill, 48, 400, px.as_mut_ptr(), 4, 4, &mut w, &mut h), ReaderStatus::InvalidArgument);
        assert_eq!(reader_stamps_remove(l, c"no-such".as_ptr()), ReaderStatus::InvalidArgument);
        assert_eq!(reader_stamps_count(ptr::null()), 0);
        assert_eq!(reader_stamps_open(ptr::null(), &mut o), ReaderStatus::InvalidArgument);
        reader_stamps_free(l);
        reader_stamps_free(ptr::null_mut());
    }
}

#[test]
fn a_stamp_is_placed_turned_undone_and_recovered() {
    let (file, journals, dir) = setup("place");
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
        let a = listed(e);
        assert_eq!(a.len(), 1);
        assert_eq!((a[0].0, a[0].1, a[0].2), (id, READER_MARKUP_STAMP, READER_ANNOT_MOVABLE | READER_ANNOT_RESIZABLE | READER_ANNOT_TURNABLE));
        assert_eq!(a[0].3, "Approved, Ada Lovelace · 1 Dec 2026");
        let info = |e: *const ReaderEdit, id: u64| {
            let mut i = ReaderStampInfo::default();
            assert!(reader_edit_stamp_info(e, 0, id, &mut i));
            i
        };
        let i = info(e, id);
        assert_eq!((i.angle, i.opacity, i.keepable), (0.0, 1.0, false));
        assert!(i.width > i.height && i.height > 0.0);
        // Turned a quarter, and back by undo; drawn at half.
        assert_eq!(reader_edit_turn_stamp(e, 0, id, 90.0, &mut st), ReaderStatus::Ok);
        assert_eq!(info(e, id).angle, 90.0);
        assert_eq!(reader_edit_undo(e, &mut st), ReaderStatus::Ok);
        assert_eq!(info(e, id).angle, 0.0);
        // Moved and made bigger (a phone's drag and its screen reader's actions), and back.
        let near = |a: ReaderRect, b: ReaderRect| [a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1].iter().all(|d| d.abs() < 0.01);
        let r = rect_of(e, id);
        let moved = ReaderRect { x0: r.x0 + 40.0, y0: r.y0 + 20.0, x1: r.x1 + 40.0, y1: r.y1 + 20.0 };
        assert_eq!(reader_edit_move_annot(e, 0, id, moved, &mut st), ReaderStatus::Ok);
        assert!(near(rect_of(e, id), moved));
        let bigger = ReaderRect { x1: moved.x0 + (r.x1 - r.x0) * 1.5, y1: moved.y0 + (r.y1 - r.y0) * 1.5, ..moved };
        assert_eq!(reader_edit_move_annot(e, 0, id, bigger, &mut st), ReaderStatus::Ok);
        assert!(near(rect_of(e, id), bigger));
        assert_eq!(listed(e)[0].3, "Approved, Ada Lovelace · 1 Dec 2026");
        assert_eq!(reader_edit_undo(e, &mut st), ReaderStatus::Ok);
        assert_eq!(reader_edit_undo(e, &mut st), ReaderStatus::Ok);
        assert!(near(rect_of(e, id), r));
        assert_eq!(reader_edit_stamp_opacity(e, 0, id, 0.5, &mut st), ReaderStatus::Ok);
        assert_eq!(info(e, id).opacity, 0.5);
        // A standard stamp isn't kept (it's always there); words of one's own are, as typed.
        assert_eq!(reader_stamps_add_placed(l, e, 0, id, ptr::null()), ReaderStatus::InvalidArgument);
        let red = [0.75f32, 0.22, 0.17];
        assert_eq!(reader_stamps_add_words(l, c"Paid".as_ptr(), c"Paid {date}".as_ptr(), red.as_ptr(), READER_STAMP_BORDER_BOX), ReaderStatus::Ok);
        let paid = c(&string(|b, n| reader_stamps_id(l, 0, b, n)));
        assert_eq!(reader_edit_place_stamp(e, l, paid.as_ptr(), &fill, 0, 300.0, 150.0, 100.0, 0.0, &mut st), ReaderStatus::Ok);
        let (mut page, mut index, mut placed) = (0u32, 0u32, 0u64);
        assert!(reader_edit_last_added(e, &mut page, &mut index, &mut placed));
        assert!(info(e, placed).keepable);
        assert_eq!(reader_stamps_remove(l, paid.as_ptr()), ReaderStatus::Ok);
        assert_eq!(reader_stamps_add_placed(l, e, 0, placed, c"Paid again".as_ptr()), ReaderStatus::Ok);
        assert_eq!((reader_stamps_count(l), reader_stamps_kind(l, 0)), (1, READER_STAMP_WORDS));
        assert_eq!(string(|b, n| reader_stamps_label(l, 0, b, n)), "Paid again");
        let again = c(&string(|b, n| reader_stamps_id(l, 0, b, n)));
        assert_eq!(reader_stamps_remove(l, again.as_ptr()), ReaderStatus::Ok);
        assert_eq!(reader_edit_undo(e, &mut st), ReaderStatus::Ok);
        // An image stamp, then a crash: the next session brings both back, the image too.
        let png = half_red();
        assert_eq!(reader_stamps_add_image(l, c"Seal".as_ptr(), png.as_ptr(), png.len(), false, 1.0), ReaderStatus::Ok);
        let seal = c(&string(|b, n| reader_stamps_id(l, 0, b, n)));
        assert_eq!(reader_edit_place_stamp(e, l, seal.as_ptr(), &fill, 0, 300.0, 500.0, 80.0, -15.0, &mut st), ReaderStatus::Ok);
        // Listed by its label, what the phones' screen readers call it ("Stamp: Seal").
        assert!(reader_edit_last_added(e, &mut page, &mut index, &mut placed));
        assert_eq!(listed(e).iter().find(|a| a.0 == placed).map(|a| a.3.as_str()), Some("Seal"));
        reader_edit_end(e);
        let mut e = ptr::null_mut();
        assert_eq!(reader_edit_begin(d, ptr::null(), 0, jc.as_ptr(), ptr::null(), &mut e), ReaderStatus::Ok);
        assert_eq!(reader_edit_recoverable(e), 3);
        assert_eq!(reader_edit_recover(e, &mut st), ReaderStatus::Ok);
        let a = listed(e);
        assert_eq!(a.iter().filter(|x| x.1 == READER_MARKUP_STAMP).count(), 2);
        // The image stamp is kept again from the page, its pixels whole.
        let seal_id = a.iter().find(|x| x.1 == READER_MARKUP_STAMP && x.3 == "Seal").map(|x| x.0).unwrap();
        assert_eq!(reader_stamps_add_placed(l, e, 0, seal_id, ptr::null()), ReaderStatus::Ok);
        assert_eq!(reader_stamps_kind(l, 1), READER_STAMP_IMAGE);
        // With no label it keeps the name it was placed with.
        assert_eq!(string(|b, n| reader_stamps_label(l, 1, b, n)), "Seal");
        let again = c(&string(|b, n| reader_stamps_id(l, 1, b, n)));
        let (mut w, mut h) = (0u32, 0u32);
        assert_eq!(reader_stamps_render(l, again.as_ptr(), &fill, 40, 400, ptr::null_mut(), 0, 0, &mut w, &mut h), ReaderStatus::Ok);
        let (mut w0, mut h0) = (0u32, 0u32);
        assert_eq!(reader_stamps_render(l, seal.as_ptr(), &fill, 40, 400, ptr::null_mut(), 0, 0, &mut w0, &mut h0), ReaderStatus::Ok);
        assert_eq!((w, h), (w0, h0));
        let mut shown = ptr::null_mut();
        assert_eq!(reader_edit_document(e, &mut shown), ReaderStatus::Ok);
        let (w, h) = (612u32, 792u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        assert_eq!(reader_render(shown, 0, 1.0, 0, 0, w, h, px.as_mut_ptr(), (w * 4) as usize, px.len(), ptr::null(), READER_RENDER_RGBX, ptr::null_mut()), ReaderStatus::Ok);
        let red = px.chunks(4).enumerate().filter(|(i, p)| (i / w as usize) > 250 && p[0] > 180 && p[1] < 80 && p[2] < 80).count();
        assert!(red > 300, "the recovered image stamp is drawn: {red}");
        reader_close(shown);
        // Hostile: a status each.
        assert_eq!(reader_edit_place_stamp(e, l, c"nope".as_ptr(), &fill, 0, 300.0, 300.0, 140.0, 0.0, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_place_stamp(e, l, c"approved".as_ptr(), &fill, 0, f32::NAN, 300.0, 140.0, 0.0, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_place_stamp(e, l, c"approved".as_ptr(), &fill, 0, 300.0, 300.0, 1.0, 0.0, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_place_stamp(e, l, c"approved".as_ptr(), &fill, 7, 300.0, 300.0, 140.0, 0.0, &mut st), ReaderStatus::PageOutOfRange);
        assert_eq!(reader_edit_place_stamp(e, ptr::null(), c"approved".as_ptr(), ptr::null(), 0, 300.0, 300.0, 140.0, 0.0, &mut st), ReaderStatus::InvalidArgument);
        assert_ne!(reader_edit_turn_stamp(e, 0, 12345, 10.0, &mut st), ReaderStatus::Ok);
        assert!(!reader_edit_stamp_info(e, 0, 12345, ptr::null_mut()));
        assert_eq!(reader_edit_stamp_opacity(e, 0, seal_id, 0.0, &mut st), ReaderStatus::InvalidArgument);
        assert_eq!(reader_edit_stamp_opacity(e, 0, seal_id, f32::NAN, &mut st), ReaderStatus::InvalidArgument);
        assert_ne!(reader_stamps_add_placed(l, e, 0, 12345, ptr::null()), ReaderStatus::Ok);
        reader_edit_end(e);
        reader_stamps_free(l);
        reader_close(d);
    }
}
