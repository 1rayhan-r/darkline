//! The C interface end to end, called as C calls it: a tiny PDF opened, rendered, its text,
//! search, outline and links read; and hostile input (garbage, a looping page tree, deep nesting,
//! null pointers, buffers too small, absurd sizes) failing cleanly with a status, never a panic.

use derringer::*;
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

fn bytes<'a>(p: *const u8, off: u32, len: u32) -> &'a str {
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(p.add(off as usize), len as usize) }).unwrap()
}

#[test]
fn open_render_text_search_outline_links() {
    let content = "BT /F1 24 Tf 72 700 Td (Hello mobile reader) Tj ET";
    let doc = pdf(&[
        "<< /Type /Catalog /Pages 2 0 R /Outlines 6 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> /Annots [8 0 R] >>".into(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        "<< /Type /Outlines /First 7 0 R /Last 7 0 R /Count 1 >>".into(),
        "<< /Title (Start) /Parent 6 0 R /Dest [3 0 R /XYZ 0 792 0] >>".into(),
        "<< /Type /Annot /Subtype /Link /Rect [72 690 300 730] /A << /S /URI /URI (https://example.com/) >> >>".into(),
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
    unsafe {
        assert_eq!(reader_page_count(d), 1);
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
        assert_eq!(px[w as usize * 4], 7, "the stride's padding is left alone");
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
        reader_close(d);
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
            reader_close(d);
        }
        // No document: every call says so.
        assert_eq!(reader_page_count(ptr::null()), 0);
        assert_eq!(reader_search(ptr::null(), c"x".as_ptr(), 0, 0, 1, 0, ptr::null(), &mut ptr::null_mut()), ReaderStatus::InvalidArgument);
        assert!(reader_text_chars(ptr::null(), &mut 0).is_null());
        reader_close(ptr::null_mut());
        reader_text_free(ptr::null_mut());
    }
}
