//! Camera scanning through the C interface: a phone's photo of a page (made here: a page drawn,
//! set in perspective on a dark desk) cut out, flattened, encoded in each mode, given its words,
//! kept in a draft that survives a close, then put into a document as one undo step and written
//! as a new one; and hostile photos, corners, drafts and frames refused with a status.

use super::pdf;
use reader::*;
use std::ffi::CString;
use std::ptr;

fn dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("reader-scan-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn c(p: &std::path::Path) -> CString {
    CString::new(p.to_str().unwrap()).unwrap()
}

/// A text page (612 x 792 pt).
fn page_pdf(text: &str) -> Vec<u8> {
    let content = format!("BT /F1 36 Tf 72 680 Td ({text}) Tj ET BT /F1 14 Tf 72 600 Td (Signed by both parties on the date below.) Tj ET");
    pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ])
}

/// The page's corners in the photo, normalised: a Letter page seen from a little below.
const CORNERS: [f32; 8] = [0.30, 0.12, 0.70, 0.12, 0.72, 0.88, 0.28, 0.88];

/// A 1600 x 1200 photo of page_pdf's page on a dark desk, its corners at CORNERS (each photo
/// pixel inside the page takes the page's pixel the inverse map gives); `signed`, with a short
/// stroke of blue ink near its foot.
fn photo(signed: bool) -> Vec<u8> {
    let (d, (pw, ph)) = (super::open(&page_pdf("Scanned contract")).1, (918u32, 1188u32));
    let mut px = vec![0u8; (pw * ph * 4) as usize];
    assert_eq!(unsafe { reader_render(d, 0, 1.5, 0, 0, pw, ph, px.as_mut_ptr(), (pw * 4) as usize, px.len(), ptr::null(), READER_RENDER_RGBX, ptr::null_mut()) }, ReaderStatus::Ok);
    unsafe { reader_close(d) };
    if signed {
        for i in 0..400u32 {
            let (x, y) = (500 + i / 2, 1000 + ((i as f32 / 20.0).sin() * 18.0) as u32);
            for (dx, dy) in (0..5).flat_map(|a| (0..5).map(move |b| (a, b))) {
                px[(((y + dy) * pw + x + dx) * 4) as usize..][..3].copy_from_slice(&[25, 45, 160]);
            }
        }
    }
    let (fw, fh) = (1600usize, 1200usize);
    let q: Vec<[f64; 2]> = (0..4).map(|i| [CORNERS[i * 2] as f64 * fw as f64, CORNERS[i * 2 + 1] as f64 * fh as f64]).collect();
    let mut out = vec![0u8; fw * fh * 3];
    for y in 0..fh {
        for x in 0..fw {
            // Bilinear inverse of the quad (close enough for a fixture): solve for (u, v) by a few
            // Newton steps on the bilinear patch.
            let (mut u, mut v) = (0.5f64, 0.5f64);
            let p = [x as f64 + 0.5, y as f64 + 0.5];
            for _ in 0..6 {
                let f = |u: f64, v: f64, k: usize| (1.0 - u) * (1.0 - v) * q[0][k] + u * (1.0 - v) * q[1][k] + u * v * q[2][k] + (1.0 - u) * v * q[3][k];
                let (fx, fy) = (f(u, v, 0) - p[0], f(u, v, 1) - p[1]);
                let du = [(1.0 - v) * (q[1][0] - q[0][0]) + v * (q[2][0] - q[3][0]), (1.0 - v) * (q[1][1] - q[0][1]) + v * (q[2][1] - q[3][1])];
                let dv = [(1.0 - u) * (q[3][0] - q[0][0]) + u * (q[2][0] - q[1][0]), (1.0 - u) * (q[3][1] - q[0][1]) + u * (q[2][1] - q[1][1])];
                let det = du[0] * dv[1] - du[1] * dv[0];
                u -= (fx * dv[1] - fy * dv[0]) / det;
                v -= (du[0] * fy - du[1] * fx) / det;
            }
            let o = &mut out[(y * fw + x) * 3..][..3];
            if (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) {
                let s = &px[(((v * ph as f64) as u32 * pw + (u * pw as f64) as u32) * 4) as usize..][..3];
                o.copy_from_slice(&[s[0].saturating_sub(12), s[1].saturating_sub(14), s[2].saturating_sub(20)]);
            } else {
                o.copy_from_slice(&[52, 44, 38]);
            }
        }
    }
    let mut jpeg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpeg, 88).encode(&out, fw as u16, fh as u16, jpeg_encoder::ColorType::Rgb).unwrap();
    jpeg
}

unsafe fn info(s: *const ReaderScan, page: u32) -> ReaderScanPageInfo {
    let mut i = ReaderScanPageInfo::default();
    assert_eq!(unsafe { reader_scan_page(s, page, &mut i) }, ReaderStatus::Ok);
    i
}

unsafe fn hits(d: *const ReaderDocument, q: &std::ffi::CStr) -> Vec<u32> {
    let mut r = ptr::null_mut();
    assert_eq!(unsafe { reader_search(d, q.as_ptr(), 0, 0, reader_page_count(d), 0, ptr::null(), &mut r) }, ReaderStatus::Ok);
    let mut n = 0;
    let h = unsafe { reader_search_hits(r, &mut n) };
    let pages = (0..n).map(|i| unsafe { (*h.add(i)).page }).collect();
    unsafe { reader_search_free(r) };
    pages
}

/// A JPEG's luma, sampled to `w` × `h` (a camera's analysis frame), by drawing it as a page.
fn luma(jpeg: &[u8], w: u32, h: u32) -> Vec<u8> {
    let draw = format!("q {w} 0 0 {h} 0 0 cm /I Do Q");
    let mut objs: Vec<Vec<u8>> = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Contents 4 0 R /Resources << /XObject << /I 5 0 R >> >> >>"),
        format!("<< /Length {} >>\nstream\n{draw}\nendstream", draw.len()),
    ]
    .map(String::into_bytes)
    .to_vec();
    let mut image = format!("<< /Type /XObject /Subtype /Image /Width 1600 /Height 1200 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n", jpeg.len()).into_bytes();
    image.extend_from_slice(jpeg);
    image.extend_from_slice(b"\nendstream");
    objs.push(image);
    let mut doc = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(doc.len());
        doc.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        doc.extend_from_slice(o);
        doc.extend_from_slice(b"\nendobj\n");
    }
    let x = doc.len();
    doc.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f\r\n", objs.len() + 1).as_bytes());
    for o in offs {
        doc.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
    }
    doc.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    let d = super::open(&doc).1;
    let mut px = vec![0u8; (w * h * 4) as usize];
    assert_eq!(unsafe { reader_render(d, 0, 1.0, 0, 0, w, h, px.as_mut_ptr(), (w * 4) as usize, px.len(), ptr::null(), READER_RENDER_RGBX, ptr::null_mut()) }, ReaderStatus::Ok);
    unsafe { reader_close(d) };
    px.chunks(4).map(|p| ((p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8) as u8).collect()
}

fn last_error() -> String {
    unsafe { std::ffi::CStr::from_ptr(reader_last_error()) }.to_string_lossy().into_owned()
}

#[test]
fn a_photo_becomes_pages_in_a_document_and_its_draft_survives() {
    let draft = dir("draft");
    let (jpeg, signed) = (photo(false), photo(true));
    unsafe {
        let mut s = ptr::null_mut();
        assert_eq!(reader_scan_open(c(&draft).as_ptr(), &mut s), ReaderStatus::Ok);
        let mut p = 9;
        assert_eq!(reader_scan_add(s, jpeg.as_ptr(), jpeg.len(), CORNERS.as_ptr(), 0, -1, &mut p), ReaderStatus::Ok);
        assert_eq!(p, 0);
        assert_eq!(reader_scan_add(s, signed.as_ptr(), signed.len(), CORNERS.as_ptr(), 0, -1, &mut p), ReaderStatus::Ok);
        // Auto keeps a page in colour for a blue signature (its Auto is its Colour).
        let mut i = ReaderScanPageInfo::default();
        assert_eq!(reader_scan_process(s, 1, ptr::null(), &mut i), ReaderStatus::Ok);
        assert!(i.sizes[0] == i.sizes[2] && i.sizes[1] < i.sizes[2], "{i:?}");
        assert_eq!(reader_scan_set(s, 1, CORNERS.as_ptr(), READER_SCAN_COLOUR, 0), ReaderStatus::Ok);
        // The live detector finds the page in the photo seen as a 640 x 480 frame.
        let frame = luma(&jpeg, 640, 480);
        let (mut det, mut seen) = (ptr::null_mut(), ReaderSeen::default());
        assert_eq!(reader_detector_new(&mut det), ReaderStatus::Ok);
        assert_eq!(reader_detector_look(det, frame.as_ptr(), frame.len(), 640, 480, 640, 0, &mut seen), ReaderStatus::Ok);
        // Taken: not steady again, nor counting towards it, until a page turns.
        let mut again = ReaderSeen::default();
        reader_detector_taken(det);
        assert_eq!(reader_detector_look(det, frame.as_ptr(), frame.len(), 640, 480, 640, 0, &mut again), ReaderStatus::Ok);
        assert!(again.steady == 0 && again.progress == 0.0, "{again:?}");
        reader_detector_free(det);
        assert!(seen.found == 1 && seen.tip == READER_TIP_FOUND && seen.quad.iter().zip(CORNERS).all(|(a, b)| (a - b).abs() < 0.02), "{seen:?}");
        assert!((0.0..=1.0).contains(&seen.progress), "{seen:?}");
        // Made in every mode: a text page's Auto is its Text, far smaller than its Colour; a page
        // Letter's shape, about Letter's size.
        let mut i = ReaderScanPageInfo::default();
        assert_eq!(reader_scan_process(s, 0, ptr::null(), &mut i), ReaderStatus::Ok);
        assert!(i.sizes.iter().all(|&n| n > 0) && i.sizes[0] == i.sizes[1] && i.sizes[1] * 3 < i.sizes[2], "{i:?}");
        assert!((i.height / i.width - 11.0 / 8.5).abs() < 0.02 && (500.0..800.0).contains(&i.width), "{i:?}");
        let (mut w, mut h) = (0, 0);
        let mut px = vec![0u8; 300 * 400 * 4];
        assert_eq!(reader_scan_preview(s, 0, 300, 400, px.as_mut_ptr(), 1200, px.len(), READER_RENDER_RGBX, &mut w, &mut h), ReaderStatus::Ok);
        let ink = px[..(h * 1200) as usize].chunks(4).filter(|p| p[0] < 100).count();
        assert!((w == 300 && h <= 400 || h == 400 && w <= 300) && ink > 200, "{w} x {h}, {ink} dark");
        // The page's words (as Vision gives them), normalised to it as shown.
        let text = CString::new("Scanned").unwrap();
        let word = ReaderScanWord { text: text.as_ptr(), text_len: 7, quad: [0.11, 0.12, 0.45, 0.12, 0.45, 0.17, 0.11, 0.17] };
        assert_eq!(reader_scan_set_words(s, 0, &word, 1), ReaderStatus::Ok);
        assert_eq!(reader_scan_set_target(s, c"{\"uri\":\"content://doc\",\"after\":0}".as_ptr()), ReaderStatus::Ok);
        reader_scan_close(s);

        // Opened again (after a crash or a close): its pages, their modes and words, its target.
        assert_eq!(reader_scan_open(c(&draft).as_ptr(), &mut s), ReaderStatus::Ok);
        assert_eq!(reader_scan_page_count(s), 2);
        let (a, b) = (info(s, 0), info(s, 1));
        assert!(a.words == 1 && a.has_corners == 1 && a.corners == CORNERS && b.mode == READER_SCAN_COLOUR, "{a:?} {b:?}");
        let mut t = ptr::null_mut();
        assert_eq!(reader_scan_target(s, &mut t), ReaderStatus::Ok);
        assert!(super::string(t).contains("content://doc"));
        let mut path = ptr::null_mut();
        assert_eq!(reader_scan_photo_path(s, 0, &mut path), ReaderStatus::Ok);
        assert_eq!(std::fs::read(super::string(path)).unwrap(), jpeg, "the photo as it came");
        assert_eq!(reader_scan_photo_path(s, 9, &mut path), ReaderStatus::PageOutOfRange);
        assert_eq!(reader_scan_move(s, 1, 0), ReaderStatus::Ok);
        assert_eq!(reader_scan_move(s, 0, 1), ReaderStatus::Ok);

        // Into a document after its first page, one undo step; saved and opened again.
        let file = draft.with_extension("pdf");
        std::fs::write(&file, pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>".into(),
        ]))
        .unwrap();
        let mut d = ptr::null_mut();
        assert_eq!(reader_open_path(c(&file).as_ptr(), ptr::null(), 0, &mut d), ReaderStatus::Ok);
        let mut e = ptr::null_mut();
        assert_eq!(reader_edit_begin(d, ptr::null(), 0, ptr::null(), ptr::null(), &mut e), ReaderStatus::Ok);
        let mut st = ReaderEditState::default();
        assert_eq!(reader_edit_insert_scan(e, s, 9, &mut st), ReaderStatus::PageOutOfRange);
        assert_eq!(reader_edit_insert_scan(e, s, 1, &mut st), ReaderStatus::Ok);
        assert!(st.page_count == 4 && st.pages_moved == 1, "{st:?}");
        assert_eq!(reader_edit_undo(e, &mut st), ReaderStatus::Ok);
        assert!(st.page_count == 2 && st.can_undo == 0, "{st:?}");
        assert_eq!(reader_edit_redo(e, &mut st), ReaderStatus::Ok);
        assert_eq!(reader_edit_save(e, -1, ptr::null_mut(), &mut st), ReaderStatus::Ok);
        reader_edit_end(e);
        reader_close(d);
        assert_eq!(reader_open_path(c(&file).as_ptr(), ptr::null(), 0, &mut d), ReaderStatus::Ok);
        assert_eq!((reader_page_count(d), hits(d, c"Scanned")), (4, vec![1]));
        reader_close(d);

        // A new document of the scan.
        let new = draft.with_extension("new.pdf");
        assert_eq!(reader_scan_write_pdf(s, c(&new).as_ptr(), -1, ptr::null()), ReaderStatus::Ok);
        assert_eq!(reader_open_path(c(&new).as_ptr(), ptr::null(), 0, &mut d), ReaderStatus::Ok);
        assert_eq!((reader_page_count(d), hits(d, c"Scanned")), (2, vec![0]));
        reader_close(d);
        assert_eq!(reader_scan_discard(s), ReaderStatus::Ok);
        assert!(!draft.exists());
        let _ = (std::fs::remove_file(file), std::fs::remove_file(new));
    }
}

#[test]
fn hostile_photos_corners_drafts_and_frames_are_refused() {
    let draft = dir("hostile");
    let jpeg = photo(false);
    unsafe {
        let mut s = ptr::null_mut();
        assert_eq!(reader_scan_open(c"".as_ptr(), &mut s), ReaderStatus::InvalidArgument);
        assert_eq!(reader_scan_open(c(&draft).as_ptr(), &mut s), ReaderStatus::Ok);
        let add = |b: &[u8], c: *const f32, exif: u32, replace: i32| reader_scan_add(s, b.as_ptr(), b.len(), c, exif, replace, ptr::null_mut());
        // Photos: none, not a JPEG, past the limit (refused before its bytes are read), turned
        // oddly; a retake of a page that isn't there.
        assert_eq!(reader_scan_add(s, ptr::null(), 10, ptr::null(), 0, -1, ptr::null_mut()), ReaderStatus::InvalidArgument);
        assert_eq!(add(b"GIF89a", ptr::null(), 0, -1), ReaderStatus::InvalidArgument);
        assert_eq!(reader_scan_add(s, jpeg.as_ptr(), 65 << 20, ptr::null(), 0, -1, ptr::null_mut()), ReaderStatus::InvalidArgument);
        assert_eq!(add(&jpeg, ptr::null(), 45, -1), ReaderStatus::InvalidArgument);
        assert_eq!(add(&jpeg, ptr::null(), 0, 3), ReaderStatus::PageOutOfRange);
        // Corners: not numbers, far off the photo; a bow tie and a line are taken but make no page.
        for bad in [[f32::NAN; 8], [0.0, 0.0, 5.0, 0.0, 5.0, 5.0, 0.0, 5.0]] {
            assert_eq!(add(&jpeg, bad.as_ptr(), 0, -1), ReaderStatus::InvalidArgument);
        }
        for shape in [[0.1, 0.1, 0.9, 0.9, 0.9, 0.1, 0.1, 0.9], [0.1, 0.1, 0.5, 0.5, 0.9, 0.9, 0.2, 0.2]] {
            assert_eq!(add(&jpeg, shape.as_ptr(), 0, -1), ReaderStatus::Ok);
        }
        for p in 0..2 {
            assert_eq!(reader_scan_process(s, p, ptr::null(), ptr::null_mut()), ReaderStatus::InvalidArgument);
        }
        // A JPEG whose header claims 15000 x 15000 pixels: refused from the header, never decoded.
        let mut huge = jpeg.clone();
        let sof = huge.windows(2).position(|w| w == [0xff, 0xc0]).unwrap();
        huge[sof + 5..sof + 9].copy_from_slice(&[0x3a, 0x98, 0x3a, 0x98]);
        assert_eq!(add(&huge, ptr::null(), 0, 0), ReaderStatus::Ok);
        assert_eq!(reader_scan_process(s, 0, ptr::null(), ptr::null_mut()), ReaderStatus::InvalidArgument);
        assert!(last_error().contains("too large"), "{}", last_error());
        // A JPEG cut short (decoded as far as it goes, or refused; never a crash), and garbage
        // after a JPEG's first two bytes.
        assert_eq!(add(&jpeg[..jpeg.len() / 3], ptr::null(), 0, 1), ReaderStatus::Ok);
        assert!(matches!(reader_scan_process(s, 1, ptr::null(), ptr::null_mut()), ReaderStatus::Ok | ReaderStatus::InvalidArgument));
        assert_eq!(add(&[0xff, 0xd8, 0x00, 0x13, 0x37], ptr::null(), 0, 1), ReaderStatus::Ok);
        assert_eq!(reader_scan_process(s, 1, ptr::null(), ptr::null_mut()), ReaderStatus::InvalidArgument);
        let mut px = [0u8; 16];
        assert_eq!(reader_scan_preview(s, 1, 2, 2, px.as_mut_ptr(), 8, px.len(), 0, &mut 0, &mut 0), ReaderStatus::InvalidArgument);
        // Arguments out of range.
        assert_eq!(reader_scan_set(s, 0, ptr::null(), 7, 0), ReaderStatus::InvalidArgument);
        assert_eq!(reader_scan_set(s, 0, ptr::null(), 0, 9), ReaderStatus::InvalidArgument);
        assert_eq!(reader_scan_set(s, 99, ptr::null(), 0, 0), ReaderStatus::PageOutOfRange);
        assert_eq!(reader_scan_move(s, 0, 99), ReaderStatus::PageOutOfRange);
        assert_eq!(reader_scan_delete(s, 99), ReaderStatus::PageOutOfRange);
        assert_eq!(reader_scan_set_target(s, c"[1, 2]".as_ptr()), ReaderStatus::InvalidArgument);
        let long = CString::new(format!("{{\"a\":\"{}\"}}", "x".repeat(5000))).unwrap();
        assert_eq!(reader_scan_set_target(s, long.as_ptr()), ReaderStatus::InvalidArgument);
        // Words: too many, not UTF-8, boxes not numbers.
        assert_eq!(reader_scan_set_words(s, 0, ptr::null(), 1 << 20), ReaderStatus::InvalidArgument);
        let bad_utf8 = [0xffu8, 0xfe];
        let w = ReaderScanWord { text: bad_utf8.as_ptr().cast(), text_len: 2, quad: [0.1; 8] };
        assert_eq!(reader_scan_set_words(s, 0, &w, 1), ReaderStatus::InvalidArgument);
        let w = ReaderScanWord { text: c"x".as_ptr(), text_len: 1, quad: [f32::INFINITY; 8] };
        assert_eq!(reader_scan_set_words(s, 0, &w, 1), ReaderStatus::InvalidArgument);
        assert_eq!(reader_scan_page(s, 99, &mut ReaderScanPageInfo::default()), ReaderStatus::PageOutOfRange);
        assert_eq!(reader_scan_page_count(ptr::null()), 0);
        reader_scan_close(s);

        // Drafts: a page whose photo is outside the folder, too many pages, corners off the
        // photo, not JSON, a manifest too large to read: each refused, nothing read past it.
        let manifest = draft.join("manifest.json");
        let refused = |m: &str| {
            std::fs::write(&manifest, m).unwrap();
            let mut s = ptr::null_mut();
            let st = reader_scan_open(c(&draft).as_ptr(), &mut s);
            assert!(s.is_null(), "{m:.60}");
            st
        };
        assert_eq!(refused(r#"{"created":1,"pages":[{"name":"../../../etc/passwd"}]}"#), ReaderStatus::InvalidArgument);
        assert_eq!(refused(r#"{"created":1,"pages":[{"name":"page-0001/../../x"}]}"#), ReaderStatus::InvalidArgument);
        let many = format!(r#"{{"pages":[{}]}}"#, vec![r#"{"name":"page-0001"}"#; 501].join(","));
        assert_eq!(refused(&many), ReaderStatus::InvalidArgument);
        assert_eq!(refused(r#"{"pages":[{"name":"page-0001","corners":[1e9,0,0,0,0,0,0,0]}]}"#), ReaderStatus::InvalidArgument);
        assert_eq!(refused("{not json"), ReaderStatus::InvalidArgument);
        std::fs::File::create(&manifest).unwrap().set_len(17 << 20).unwrap();
        assert_eq!(refused(""), ReaderStatus::InvalidArgument);
        // A page whose photo never reached the disk is left out; its number isn't used again.
        std::fs::write(&manifest, r#"{"created":1,"pages":[{"name":"page-0042","mode":9,"turn":-3}]}"#).unwrap();
        assert_eq!(reader_scan_open(c(&draft).as_ptr(), &mut s), ReaderStatus::Ok);
        assert_eq!(reader_scan_page_count(s), 0);
        assert_eq!(reader_scan_discard(s), ReaderStatus::Ok);

        // Frames shorter than their size, or no size at all.
        let mut det = ptr::null_mut();
        assert_eq!(reader_detector_new(&mut det), ReaderStatus::Ok);
        let frame = vec![128u8; 640 * 480];
        let mut seen = ReaderSeen::default();
        assert_eq!(reader_detector_look(det, frame.as_ptr(), frame.len(), 640, 481, 640, 0, &mut seen), ReaderStatus::InvalidArgument);
        assert_eq!(reader_detector_look(det, frame.as_ptr(), frame.len(), 640, 480, 600, 90, &mut seen), ReaderStatus::InvalidArgument);
        assert_eq!(reader_detector_look(det, frame.as_ptr(), frame.len(), 0, 0, 0, 0, &mut seen), ReaderStatus::InvalidArgument);
        assert_eq!(reader_detector_look(det, frame.as_ptr(), frame.len(), 640, 480, 640, 0, &mut seen), ReaderStatus::Ok);
        assert!(seen.found == 0 && seen.tip == READER_TIP_NO_PAGE, "an even grey frame has no page: {seen:?}");
        reader_detector_free(det);

        // PP-OCR's files: pinned; a file that isn't one is refused, as is a folder without them.
        assert_eq!(reader_ocr_model_count(), 4);
        let mut m = std::mem::zeroed::<ReaderOcrModel>();
        assert_eq!(reader_ocr_model(0, &mut m), ReaderStatus::Ok);
        let (url, sha) = (std::ffi::CStr::from_ptr(m.url).to_str().unwrap(), std::ffi::CStr::from_ptr(m.sha256).to_str().unwrap());
        assert!(url.starts_with("https://huggingface.co/PaddlePaddle/") && sha.len() == 64, "{url} {sha}");
        assert_eq!(reader_ocr_model(4, &mut m), ReaderStatus::InvalidArgument);
        let fake = draft.with_extension("onnx");
        std::fs::write(&fake, b"not a model").unwrap();
        assert_eq!(reader_ocr_check_model(0, c(&fake).as_ptr()), ReaderStatus::InvalidArgument);
        assert_eq!(reader_ocr_set_models(c(&std::env::temp_dir()).as_ptr()), ReaderStatus::InvalidArgument);
        let _ = std::fs::remove_file(fake);
    }
}
/// A frame's luma from a fixture (8-bit grey PNG).
fn frame(name: &str) -> (Vec<u8>, u32, u32) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    let mut r = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap())).read_info().unwrap();
    let mut buf = vec![0; r.output_buffer_size().unwrap()];
    let info = r.next_frame(&mut buf).unwrap();
    buf.truncate((info.width * info.height) as usize);
    (buf, info.width, info.height)
}

/// The detector finds the page on a desk lit from a window at the top left (camera frames from
/// the Android scanner, 240 x 320): one brightness threshold took the lit desk for page, and the
/// page's top-left corner came back as the frame's own, (0, 0).
#[test]
fn the_detector_finds_a_page_on_a_lit_desk() {
    // The page's corners, measured where the paper starts along its sides.
    let cases = [
        ("frame-f1.png", [0.112, 0.093, 0.865, 0.082, 0.919, 0.925, 0.120, 0.937]),
        ("frame-f3.png", [0.108, 0.103, 0.847, 0.085, 0.920, 0.920, 0.128, 0.939]),
    ];
    for (name, truth) in cases {
        let (luma, w, h) = frame(name);
        let (mut det, mut seen) = (ptr::null_mut(), ReaderSeen::default());
        unsafe {
            assert_eq!(reader_detector_new(&mut det), ReaderStatus::Ok);
            for _ in 0..12 {
                assert_eq!(reader_detector_look(det, luma.as_ptr(), luma.len(), w, h, w, 0, &mut seen), ReaderStatus::Ok);
            }
            reader_detector_free(det);
        }
        assert!(seen.found == 1 && seen.quad.iter().zip(truth).all(|(a, b)| (a - b).abs() < 0.02), "{name}: {:?}", seen.quad);
    }
}
/// A photographed page, 600 x 800: paper of a warm white balance, lines of black text, and with
/// §signed§ a thin stroke of navy ink, as a phone's JPEG (4:2:0).
fn warm_page(signed: bool) -> Vec<u8> {
    let (w, h) = (600usize, 800usize);
    let mut px = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let n = ((x * 7 + y * 13) % 5) as u8;
            let text = (80..520).contains(&x) && (100..600).contains(&y) && y % 24 < 3 && (x / 9) % 6 != 0;
            let ink = signed && (330..520).contains(&x) && ((y as f32 - 680.0 - ((x as f32) / 11.0).sin() * 14.0).abs() < 1.6);
            let p = if ink { [40, 55, 110] } else if text { [35, 33, 30] } else { [234 + n, 229 + n, 212 + n] };
            px[(y * w + x) * 3..][..3].copy_from_slice(&p);
        }
    }
    let mut jpeg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpeg, 80).encode(&px, w as u16, h as u16, jpeg_encoder::ColorType::Rgb).unwrap();
    jpeg
}

/// Auto keeps a photographed page in colour for its blue signature (decision 3): navy ink on
/// warm-lit paper is the paper's yellow tint reversed, which the colour test took for the paper's
/// own hue, so no sample was colourful and the page went black and white. A page without it stays
/// black and white.
#[test]
fn auto_keeps_a_photographed_blue_signature() {
    let draft = dir("warm");
    unsafe {
        let mut s = ptr::null_mut();
        assert_eq!(reader_scan_open(c(&draft).as_ptr(), &mut s), ReaderStatus::Ok);
        for (page, signed) in [(0, true), (1, false)] {
            let jpeg = warm_page(signed);
            assert_eq!(reader_scan_add(s, jpeg.as_ptr(), jpeg.len(), ptr::null(), 0, -1, ptr::null_mut()), ReaderStatus::Ok);
            let mut i = ReaderScanPageInfo::default();
            assert_eq!(reader_scan_process(s, page, ptr::null(), &mut i), ReaderStatus::Ok);
            let auto_is = if signed { i.sizes[2] } else { i.sizes[1] };
            assert!(i.sizes[0] == auto_is && i.sizes[1] < i.sizes[2], "signed {signed}: {:?}", i.sizes);
        }
        assert_eq!(reader_scan_discard(s), ReaderStatus::Ok);
    }
}