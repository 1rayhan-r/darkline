//! The C interface end to end, called as C calls it: a tiny PDF opened (from bytes, a file
//! descriptor, encrypted with and without its password), rendered, its text, search, outline,
//! links and a selection across its pages read; and hostile input (garbage, a looping page tree, deep nesting,
//! null pointers, buffers too small, absurd sizes) failing cleanly with a status, never a panic.

// The crate is empty on Windows (src/lib.rs); these run on Linux and macOS.
#![cfg(not(windows))]

mod content;
mod copy;
mod edit;
mod figures;
mod header;
mod notes;
mod paragraph;
mod scan;
mod stamps;
mod text_box;

use reader::*;
use std::ptr;

/// A PDF of `objs` (the first the catalog), with its cross-reference table.
fn pdf(objs: &[String]) -> Vec<u8> {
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

fn open(bytes: &[u8]) -> (ReaderStatus, *mut ReaderDocument) {
    let mut d = ptr::null_mut();
    let s = unsafe { reader_open_bytes(bytes.as_ptr(), bytes.len(), ptr::null(), 0, &mut d) };
    (s, d)
}

fn string(s: *mut ReaderString) -> String {
    let mut n = 0;
    let out = unsafe { std::str::from_utf8(std::slice::from_raw_parts(reader_string_utf8(s, &mut n), n)) }.unwrap().to_string();
    unsafe { reader_string_free(s) };
    out
}

fn selected(sel: *const ReaderSelection) -> String {
    let mut s = ptr::null_mut();
    assert_eq!(unsafe { reader_selection_text(sel, &mut s) }, ReaderStatus::Ok);
    string(s)
}

fn bytes<'a>(p: *const u8, off: u32, len: u32) -> &'a str {
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(p.add(off as usize), len as usize) }).unwrap()
}

#[test]
fn open_render_text_search_outline_links_select() {
    let content = "BT /F1 24 Tf 72 700 Td (Hello mobile reader) Tj ET";
    let second = "BT /F1 24 Tf 72 700 Td (Second page) Tj ET";
    let doc = pdf(&[
        "<< /Type /Catalog /Pages 2 0 R /Outlines 6 0 R /PageLayout /TwoPageRight /ViewerPreferences << /Direction /R2L >> >>".into(),
        "<< /Type /Pages /Kids [3 0 R 9 0 R] /Count 2 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> /Annots [8 0 R] >>".into(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        "<< /Type /Outlines /First 7 0 R /Last 7 0 R /Count 1 >>".into(),
        "<< /Title (Start) /Parent 6 0 R /Dest [3 0 R /XYZ 0 792 0] >>".into(),
        "<< /Type /Annot /Subtype /Link /Rect [72 690 300 730] /A << /S /URI /URI (https://example.com/) >> >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 10 0 R /Resources << /Font << /F1 5 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{second}\nendstream", second.len()),
    ]);
    let (s, d) = open(&doc);
    assert_eq!(s, ReaderStatus::Ok);
    #[cfg(unix)]
    {
        // From a file descriptor (Android's content:// documents): read from the start whatever
        // its offset, usable after the caller has closed its own.
        use std::io::{Seek, Write};
        use std::os::fd::AsRawFd;
        let path = std::env::temp_dir().join(format!("reader-ffi-{}.pdf", std::process::id()));
        let mut f = std::fs::File::options().read(true).write(true).create(true).truncate(true).open(&path).unwrap();
        f.write_all(&doc).unwrap();
        f.seek(std::io::SeekFrom::End(0)).unwrap();
        let mut fd_doc = ptr::null_mut();
        assert_eq!(unsafe { reader_open_fd(f.as_raw_fd(), ptr::null(), 0, &mut fd_doc) }, ReaderStatus::Ok);
        drop(f);
        let _ = std::fs::remove_file(&path);
        let mut size = ReaderSize::default();
        assert_eq!(unsafe { reader_page_size(fd_doc, 0, &mut size) }, ReaderStatus::Ok);
        assert_eq!(size.width, 612.0);
        unsafe { reader_close(fd_doc) };
        assert_eq!(unsafe { reader_open_fd(-1, ptr::null(), 0, &mut ptr::null_mut()) }, ReaderStatus::InvalidArgument);
    }
    // Encrypted: no password asks for one, a wrong one says so, the right one opens it.
    {
        use reader_ops::edit::{EncryptOptions, Method, SaveMode, SaveOptions};
        let e = EncryptOptions { user_password: "sesame".into(), owner_password: "sesame".into(), method: Method::Aes256, print: true, print_high_quality: true, modify: true, copy: true, annotate: true, fill_forms: true, accessibility: true, assemble: true, encrypt_metadata: true };
        let src = reader_ops::edit::open(std::sync::Arc::new(reader_ops::Bytes::Owned(doc.clone())), None, None).unwrap();
        let locked = src.to_bytes(&SaveOptions { mode: SaveMode::Rewrite, encrypt: Some(e), ..Default::default() }).unwrap();
        let with = |pw: &[u8]| {
            let mut d = ptr::null_mut();
            let s = unsafe { reader_open_bytes(locked.as_ptr(), locked.len(), pw.as_ptr(), pw.len(), &mut d) };
            unsafe { reader_close(d) };
            s
        };
        assert_eq!(open(&locked).0, ReaderStatus::PasswordNeeded);
        assert_eq!(with(b""), ReaderStatus::PasswordNeeded);
        assert_eq!(with(b"open sesame"), ReaderStatus::PasswordWrong);
        assert_eq!(with(b"sesame"), ReaderStatus::Ok);
        assert_eq!(with(b"\xff"), ReaderStatus::InvalidArgument);
    }
    unsafe {
        assert_eq!(reader_page_count(d), 2);
        assert_eq!(reader_page_hints(d), READER_HINT_TWO_PAGES | READER_HINT_COVER_ALONE | READER_HINT_RIGHT_TO_LEFT);
        assert_eq!(reader_page_hints(ptr::null()), 0);
        let mut size = ReaderSize::default();
        assert_eq!(reader_page_size(d, 0, &mut size), ReaderStatus::Ok);
        assert_eq!((size.width, size.height), (612.0, 792.0));
        // The text's tile at 2x (y down: the baseline at 792 - 700 = 92 points).
        let (w, h, stride) = (480u32, 80u32, 480 * 4 + 64);
        let mut px = vec![7u8; stride * h as usize];
        let mut done = 9;
        assert_eq!(reader_render(d, 0, 2.0, 140, 120, w, h, px.as_mut_ptr(), stride, px.len(), ptr::null(), 0, &mut done), ReaderStatus::Ok);
        let dark = (0..h as usize).flat_map(|y| (0..w as usize).map(move |x| (x, y))).filter(|&(x, y)| px[y * stride + x * 4] < 100).count();
        assert!(dark > 500 && done == 0 && px[3] == 255, "{dark} dark pixels");
        // Opaque formats: the same pixels, red and blue swapped for BGRX; a blank tile is solid.
        let (mut rgbx, mut bgrx) = (vec![0u8; px.len()], vec![0u8; px.len()]);
        assert_eq!(reader_render(d, 0, 2.0, 140, 120, w, h, rgbx.as_mut_ptr(), stride, px.len(), ptr::null(), READER_RENDER_RGBX, &mut done), ReaderStatus::Ok);
        assert_eq!(reader_render(d, 0, 2.0, 140, 120, w, h, bgrx.as_mut_ptr(), stride, px.len(), ptr::null(), READER_RENDER_BGRX, &mut done), ReaderStatus::Ok);
        for y in 0..h as usize {
            let row = y * stride..y * stride + w as usize * 4;
            assert_eq!(rgbx[row.clone()], px[row.clone()]);
            assert!(rgbx[row.clone()].chunks(4).zip(bgrx[row].chunks(4)).all(|(a, b)| a == [b[2], b[1], b[0], b[3]] && a[3] == 255));
        }
        assert_eq!(done & READER_RENDERED_SOLID, 0);
        // Straight into the buffer (whole rows) and through a copy (a last row without its
        // padding) agree, over the page and past its right edge (x 1224 at 2x): transparent, or
        // white when opaque.
        for (x0, f) in [(140, 0), (1100, 0), (1100, READER_RENDER_RGBX), (1100, READER_RENDER_BGRX)] {
            let (mut direct, mut copied) = (vec![1u8; px.len()], vec![1u8; px.len()]);
            assert_eq!(reader_render(d, 0, 2.0, x0, 120, w, h, direct.as_mut_ptr(), stride, px.len(), ptr::null(), f, ptr::null_mut()), ReaderStatus::Ok);
            let short = stride * (h as usize - 1) + w as usize * 4;
            assert_eq!(reader_render(d, 0, 2.0, x0, 120, w, h, copied.as_mut_ptr(), stride, short, ptr::null(), f, ptr::null_mut()), ReaderStatus::Ok);
            for y in 0..h as usize {
                let row = y * stride..y * stride + w as usize * 4;
                assert_eq!(direct[row.clone()], copied[row], "row {y} at x {x0}, flags {f}");
            }
            if x0 == 1100 {
                assert_eq!(&direct[300 * 4..300 * 4 + 4], if f == 0 { [0u8; 4] } else { [255u8; 4] });
            }
        }
        assert_eq!(reader_render(d, 0, 2.0, 0, 1200, w, h, px.as_mut_ptr(), stride, px.len(), ptr::null(), READER_RENDER_BGRX, &mut done), ReaderStatus::Ok);
        assert_eq!((done, &px[..4]), (READER_RENDERED_SOLID, &[255u8; 4][..]));
        assert_eq!(reader_render(d, 0, 2.0, 0, 0, 8, 8, px.as_mut_ptr(), 32, px.len(), ptr::null(), READER_RENDER_RGBX | READER_RENDER_BGRX, ptr::null_mut()), ReaderStatus::InvalidArgument);
        // Every page's size in one call, quick (exact: a short document's are known) or read.
        let mut sizes = [ReaderSize::default(); 2];
        let mut exact = 9;
        assert_eq!(reader_page_sizes(d, 0, ptr::null(), 0, sizes.as_mut_ptr(), 2, &mut exact), ReaderStatus::Ok);
        assert_eq!((sizes[1].width, sizes[1].height, exact), (612.0, 792.0, 1));
        assert_eq!(reader_page_sizes(d, READER_PAGE_SIZES_EXACT, [1].as_ptr(), 1, sizes.as_mut_ptr(), 2, &mut exact), ReaderStatus::Ok);
        assert_eq!(reader_page_sizes(d, 0, ptr::null(), 0, sizes.as_mut_ptr(), 1, &mut exact), ReaderStatus::InvalidArgument);
        // Text with glyph boxes, and a selection's text.
        let mut t = ptr::null_mut();
        assert_eq!(reader_text_open(d, 0, &mut t), ReaderStatus::Ok);
        let mut n = 0;
        let chars = std::slice::from_raw_parts(reader_text_chars(t, &mut n), n);
        let s: String = chars.iter().filter_map(|c| char::from_u32(c.codepoint)).collect();
        assert!(s.contains("Hello mobile reader"), "{s:?}");
        let h0 = chars[s.find('H').unwrap()];
        assert!((70.0..80.0).contains(&h0.quad[0]) && h0.quad[1] < 92.0 && h0.quad[5] > 85.0, "{:?}", h0.quad);
        let mut buf = [0u8; 64];
        let len = reader_text_range(t, 0, 5, buf.as_mut_ptr(), buf.len());
        assert_eq!(&buf[..len], b"Hello");
        reader_text_free(t);
        // Search: one hit, one rectangle over the word.
        let mut r = ptr::null_mut();
        assert_eq!(reader_search(d, c"MOBILE".as_ptr(), 0, 0, 1, 0, ptr::null(), &mut r), ReaderStatus::Ok);
        let (mut hits, mut rects) = (0, 0);
        let hit = *reader_search_hits(r, &mut hits);
        let rect = *reader_search_rects(r, &mut rects);
        assert_eq!((hits, rects, hit.page, hit.end - hit.start), (1, 1, 0, 6));
        assert!(rect.x0 > 100.0 && rect.y1 > 85.0, "{rect:?}");
        reader_search_free(r);
        assert_eq!(reader_search(d, c"(".as_ptr(), READER_SEARCH_REGEX, 0, 1, 0, ptr::null(), &mut r), ReaderStatus::InvalidArgument);
        // Outline and links.
        let mut o = ptr::null_mut();
        assert_eq!(reader_outline_open(d, &mut o), ReaderStatus::Ok);
        let (mut items, mut sl) = (0, 0);
        let it = *reader_outline_items(o, &mut items);
        let strings = reader_outline_strings(o, &mut sl);
        assert_eq!((items, it.page, it.depth, bytes(strings, it.title_offset, it.title_len)), (1, 0, 0, "Start"));
        reader_outline_free(o);
        let mut l = ptr::null_mut();
        assert_eq!(reader_links_open(d, 0, &mut l), ReaderStatus::Ok);
        let mut links = 0;
        let link = *reader_links_items(l, &mut links);
        assert_eq!((links, link.page, bytes(reader_links_strings(l, &mut sl), link.uri_offset, link.uri_len)), (1, -1, "https://example.com/"));
        reader_links_free(l);
        // A selection across the pages, core's model: the word under a long press ("mobile",
        // about x 133-208 at 24 points), extended onto the next page to the end of its first word,
        // the start handle dragged back to the line's start, then everything.
        let mut sel = ptr::null_mut();
        assert_eq!(reader_selection_new(d, &mut sel), ReaderStatus::Ok);
        assert_eq!(reader_selection_start(sel, 0, 170.0, 85.0, READER_SELECT_WORD), ReaderStatus::Ok);
        assert_eq!(selected(sel), "mobile");
        assert_eq!(reader_selection_extend(sel, 1, 140.0, 85.0), ReaderStatus::Ok);
        assert_eq!(selected(sel), "mobile reader\nSecond");
        let mut range = ReaderSelectionRange::default();
        assert_eq!(reader_selection_range(sel, &mut range), 1);
        assert_eq!((range.start_page, range.start_index, range.end_page, range.end_index), (0, 6, 1, 6));
        let mut h = ptr::null_mut();
        assert_eq!(reader_selection_rects(sel, 0, 2, &mut h), ReaderStatus::Ok);
        let (mut n, mut rn) = (0, 0);
        let hits = std::slice::from_raw_parts(reader_search_hits(h, &mut n), n);
        let rects = std::slice::from_raw_parts(reader_search_rects(h, &mut rn), rn);
        let spans: Vec<_> = hits.iter().map(|h| (h.page, h.start, h.end, h.rect_count)).collect();
        assert_eq!(spans, [(0, 6, 19, 1), (1, 0, 6, 1)]);
        assert!(rects[0].x0 > 120.0 && rects[1].x0 < 80.0 && rects[1].x1 < 160.0, "{rects:?}");
        reader_search_free(h);
        // Only the pages in view.
        assert_eq!(reader_selection_rects(sel, 1, 1, &mut h), ReaderStatus::Ok);
        let only = *reader_search_hits(h, &mut n);
        assert_eq!((n, only.page, only.start, only.end), (1, 1, 0, 6));
        reader_search_free(h);
        assert_eq!(reader_selection_move(sel, READER_SELECTION_START, 0, 60.0, 85.0), ReaderStatus::Ok);
        assert_eq!(selected(sel), "Hello mobile reader\nSecond");
        assert_eq!(reader_selection_all(sel), ReaderStatus::Ok);
        assert_eq!(selected(sel), "Hello mobile reader\nSecond page");
        assert_eq!(reader_selection_range(sel, &mut range), 1);
        assert_eq!((range.end_page, range.end_index), (1, 11));
        reader_selection_clear(sel);
        assert_eq!(reader_selection_range(sel, &mut range), 0);
        reader_close(d);
        // The selection keeps what it needs of the document past its handle's close.
        assert_eq!(reader_selection_start(sel, 1, 150.0, 85.0, READER_SELECT_LINE), ReaderStatus::Ok);
        assert_eq!(selected(sel), "Second page");
        reader_selection_free(sel);
    }
}

#[test]
fn a_damaged_file_reports_its_repairs() {
    let page = "BT /F1 12 Tf 72 700 Td (Mended) Tj ET";
    let sound = pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R >>".into(),
        format!("<< /Length {} >>\nstream\n{page}\nendstream", page.len()),
    ]);
    // The cross-reference table and trailer cut off: the objects are found by scanning.
    let cut = &sound[..sound.windows(4).position(|w| w == b"xref").unwrap()];
    unsafe {
        let (s, d) = open(&sound);
        assert_eq!(s, ReaderStatus::Ok);
        assert_eq!(reader_document_repairs(d, ptr::null_mut(), 0), 0);
        reader_close(d);
        let (s, d) = open(cut);
        assert_eq!(s, ReaderStatus::Ok);
        let mut r = [ReaderRepair::default(); 8];
        let n = reader_document_repairs(d, r.as_mut_ptr(), r.len());
        assert!(n > 0 && r[..n].iter().any(|r| r.kind == READER_REPAIR_XREF_REBUILT && r.count >= 4), "{:?}", &r[..n.min(8)]);
        // Cut short (no %%EOF at its end either): said as such.
        assert!(r[..n].iter().any(|r| r.kind == READER_REPAIR_TRUNCATED), "{:?}", &r[..n]);
        assert_eq!(reader_document_repairs(d, r.as_mut_ptr(), 0), n);
        assert_eq!(reader_document_repairs(ptr::null(), ptr::null_mut(), 0), 0);
        reader_close(d);
        // Cut before its page (the catalog and the tree are there): a status of its own.
        let before = &sound[..sound.windows(7).position(|w| w == b"3 0 obj").unwrap()];
        let (s, d) = open(before);
        assert!(s == ReaderStatus::Truncated && d.is_null(), "{s:?}");
    }
}

#[test]
fn hostile_input_fails_with_a_status_and_never_panics() {
    let not_internal = |s: ReaderStatus| assert_ne!(s, ReaderStatus::Internal, "a panic reached the boundary");
    unsafe {
        // Garbage, and nothing at all.
        let (s, d) = open(b"%PDF-1.7\n\x00\xff garbage");
        assert!(s == ReaderStatus::InvalidPdf && d.is_null(), "{s:?}");
        assert!(!std::ffi::CStr::from_ptr(reader_last_error()).to_bytes().is_empty());
        assert_eq!(reader_open_bytes(ptr::null(), 10, ptr::null(), 0, &mut ptr::null_mut()), ReaderStatus::InvalidArgument);
        assert_eq!(reader_open_path(ptr::null(), ptr::null(), 0, &mut ptr::null_mut()), ReaderStatus::InvalidArgument);
        // A page tree that points back at itself, and a page drawing 100,000 nested saves.
        let deep = "q ".repeat(100_000);
        let looped = pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            "<< /Type /Pages /Kids [2 0 R 3 0 R] /Count 2 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1e30 -1e30] /Contents 4 0 R >>".into(),
            format!("<< /Length {} >>\nstream\n{deep}\nendstream", deep.len()),
        ]);
        let (s, d) = open(&looped);
        not_internal(s);
        if s == ReaderStatus::Ok {
            let mut px = vec![0u8; 64 * 64 * 4];
            for p in 0..reader_page_count(d) + 1 {
                let mut size = ReaderSize::default();
                not_internal(reader_page_size(d, p, &mut size));
                not_internal(reader_render(d, p, 1.0, 0, 0, 64, 64, px.as_mut_ptr(), 256, px.len(), ptr::null(), 0, ptr::null_mut()));
                let mut t = ptr::null_mut();
                not_internal(reader_text_open(d, p, &mut t));
                reader_text_free(t);
            }
            // A buffer too small, a stride too short, absurd sizes and scales, a page past the end.
            assert_eq!(reader_render(d, 0, 1.0, 0, 0, 64, 64, px.as_mut_ptr(), 256, px.len() - 1, ptr::null(), 0, ptr::null_mut()), ReaderStatus::InvalidArgument);
            assert_eq!(reader_render(d, 0, 1.0, 0, 0, 64, 64, px.as_mut_ptr(), 255, px.len(), ptr::null(), 0, ptr::null_mut()), ReaderStatus::InvalidArgument);
            assert_eq!(reader_render(d, 0, 1.0, 0, 0, 70_000, 1, px.as_mut_ptr(), 280_000, px.len(), ptr::null(), 0, ptr::null_mut()), ReaderStatus::InvalidArgument);
            assert_eq!(reader_render(d, 0, f32::NAN, 0, 0, 64, 64, px.as_mut_ptr(), 256, px.len(), ptr::null(), 0, ptr::null_mut()), ReaderStatus::InvalidArgument);
            assert_eq!(reader_render(d, 0, 1.0, 0, 0, 64, 64, ptr::null_mut(), 256, px.len(), ptr::null(), 0, ptr::null_mut()), ReaderStatus::InvalidArgument);
            assert_eq!(reader_render(d, 99, 1.0, 0, 0, 64, 64, px.as_mut_ptr(), 256, px.len(), ptr::null(), 0, ptr::null_mut()), ReaderStatus::PageOutOfRange);
            // A selection given points that aren't numbers, pages past the end, ends and
            // granularities that don't exist; and everything selected on a hostile page.
            let mut sel = ptr::null_mut();
            assert_eq!(reader_selection_new(d, &mut sel), ReaderStatus::Ok);
            assert_eq!(reader_selection_start(sel, 0, f32::NAN, 0.0, READER_SELECT_CHAR), ReaderStatus::InvalidArgument);
            assert_eq!(reader_selection_start(sel, 99, 0.0, 0.0, READER_SELECT_CHAR), ReaderStatus::PageOutOfRange);
            assert_eq!(reader_selection_start(sel, 0, 0.0, 0.0, 7), ReaderStatus::InvalidArgument);
            not_internal(reader_selection_start(sel, 0, 1e30, -1e30, READER_SELECT_LINE));
            not_internal(reader_selection_all(sel));
            not_internal(reader_selection_move(sel, 5, 0, 0.0, 0.0));
            let mut h = ptr::null_mut();
            not_internal(reader_selection_rects(sel, 0, u32::MAX, &mut h));
            reader_search_free(h);
            let mut s = ptr::null_mut();
            not_internal(reader_selection_text(sel, &mut s));
            reader_string_free(s);
            reader_selection_free(sel);
            reader_close(d);
        }
        // No document: every call says so.
        assert_eq!(reader_page_count(ptr::null()), 0);
        assert_eq!(reader_search(ptr::null(), c"x".as_ptr(), 0, 0, 1, 0, ptr::null(), &mut ptr::null_mut()), ReaderStatus::InvalidArgument);
        assert!(reader_text_chars(ptr::null(), &mut 0).is_null());
        assert_eq!(reader_selection_new(ptr::null(), &mut ptr::null_mut()), ReaderStatus::InvalidArgument);
        assert_eq!(reader_selection_extend(ptr::null_mut(), 0, 0.0, 0.0), ReaderStatus::InvalidArgument);
        assert_eq!(reader_selection_range(ptr::null(), ptr::null_mut()), 0);
        reader_selection_free(ptr::null_mut());
        reader_trim(READER_TRIM_ALL);
        reader_trim(99);
        reader_close(ptr::null_mut());
        reader_text_free(ptr::null_mut());
    }
}
