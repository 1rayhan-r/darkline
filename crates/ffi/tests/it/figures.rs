//! reader_figures and reader_figure_image: the figures listed as reader_flow places them (the same
//! page and rect, so a tile finds its index), and a figure's own image file when it's one image.

use crate::{open, pdf};
use reader::*;
use std::ffi::CString;
use std::ptr;

fn string(s: *mut ReaderString) -> String {
    let mut n = 0;
    let out = unsafe { String::from_utf8_lossy(std::slice::from_raw_parts(reader_string_utf8(s, &mut n), n)).into_owned() };
    unsafe { reader_string_free(s) };
    out
}

unsafe fn figures(d: *const ReaderDocument, cancel: *const ReaderCancel) -> Result<serde_json::Value, ReaderStatus> {
    let mut t = ptr::null_mut();
    match unsafe { reader_figures(d, cancel, &mut t) } {
        ReaderStatus::Ok => Ok(serde_json::from_str(&string(t)).unwrap()),
        s => Err(s),
    }
}

/// The figures' (page, rect) in reader_flow's regions, the pages flowed `window` at a time.
unsafe fn flow_regions(d: *const ReaderDocument, window: u32) -> Vec<serde_json::Value> {
    let n = unsafe { reader_page_count(d) };
    let mut out = Vec::new();
    for first in (0..n).step_by(window as usize) {
        let mut t = ptr::null_mut();
        assert_eq!(unsafe { reader_flow(d, first, window.min(n - first), ptr::null(), &mut t) }, ReaderStatus::Ok);
        let flow: serde_json::Value = serde_json::from_str(&string(t)).unwrap();
        for b in flow["blocks"].as_array().unwrap() {
            if b["kind"] == "figure" {
                out.push(b["region"].clone());
            }
        }
    }
    out
}

unsafe fn image(d: *const ReaderDocument, page: u32, r: &serde_json::Value, cancel: *const ReaderCancel) -> (ReaderStatus, Option<(Vec<u8>, u32)>) {
    let f = |i: usize| r[i].as_f64().unwrap() as f32;
    let rect = ReaderRect { x0: f(0), y0: f(1), x1: f(2), y1: f(3) };
    let (mut b, mut kind) = (ptr::null_mut(), 99u32);
    let s = unsafe { reader_figure_image(d, page, rect, cancel, &mut b, &mut kind) };
    if b.is_null() {
        assert_eq!(kind, 0, "no image, no format");
        return (s, None);
    }
    let mut n = 0;
    let bytes = unsafe { std::slice::from_raw_parts(reader_bytes_data(b, &mut n), n).to_vec() };
    unsafe { reader_bytes_free(b) };
    (s, Some((bytes, kind)))
}

/// A page with a photograph (a JPEG, 8 x 6) over its caption, a paragraph, and a picture stored
/// as pixels (2 x 2 RGB) over its own; the photograph's file.
fn page() -> (Vec<u8>, Vec<u8>) {
    let px: Vec<u8> = (0..8 * 6).flat_map(|i| [(i * 5) as u8, 120, 200 - i as u8]).collect();
    let mut jpeg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpeg, 90).encode(&px, 8, 6, jpeg_encoder::ColorType::Rgb).unwrap();
    let line = |x: i32, y: i32, s: &str| format!("BT /F1 10 Tf {x} {y} Td ({s}) Tj ET\n");
    let mut content = String::from("q 160 0 0 120 72 560 cm /Im1 Do Q\n");
    content += &line(72, 540, "Figure 1: A photograph of the harbour at dawn, stored as the camera wrote it.");
    for (k, words) in ["The text between the figures reads as a paragraph of the page, long enough", "to be the body of the document and not a label on a figure or a caption."].iter().enumerate() {
        content += &line(72, 500 - 14 * k as i32, words);
    }
    content += "q 150 0 0 150 72 250 cm /Im2 Do Q\n";
    content += &line(72, 230, "Figure 2: Four pixels.");
    let mut im1 = format!("<< /Type /XObject /Subtype /Image /Width 8 /Height 6 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n", jpeg.len()).into_bytes();
    im1.extend_from_slice(&jpeg);
    im1.extend_from_slice(b"\nendstream");
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /XObject << /Im1 5 0 R /Im2 6 0 R >> /Font << /F1 7 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "@@IM1@@".into(),
        "<< /Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length 25 >>\nstream\nff000000ff000000ffffffff>\nendstream".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ];
    // The JPEG's bytes aren't text: spliced in where its placeholder is.
    let text = pdf(&objs);
    let at = text.windows(7).position(|w| w == b"@@IM1@@").unwrap();
    let mut out = text[..at].to_vec();
    out.extend_from_slice(&im1);
    out.extend_from_slice(&text[at + 7..]);
    // The cross-reference offsets after it moved by the difference: the table is rebuilt by scanning.
    (out, jpeg)
}

#[test]
fn figures_are_listed_where_the_flow_puts_them_and_give_their_images() {
    let (bytes, jpeg) = page();
    unsafe {
        let (s, d) = open(&bytes);
        assert_eq!(s, ReaderStatus::Ok);
        let all = figures(d, ptr::null()).unwrap();
        assert_eq!(all["schema"], "reader.figures/1");
        let list = all["figures"].as_array().unwrap();
        assert_eq!(list.len(), 2, "{all}");
        assert_eq!(list[0]["caption"].as_str().unwrap_or(""), "Figure 1: A photograph of the harbour at dawn, stored as the camera wrote it.", "{all}");
        assert_eq!(list[1]["caption"].as_str().unwrap_or(""), "Figure 2: Four pixels.", "{all}");
        // The same page and rect as the flow's regions, number for number.
        let regions = flow_regions(d, 6);
        let listed: Vec<serde_json::Value> = list.iter().map(|f| serde_json::json!({"page": f["page"], "rect": f["rect"]})).collect();
        assert_eq!(listed, regions);
        // The photograph: its file as stored. The pixels: a PNG of them.
        let page = |f: &serde_json::Value| f["page"].as_u64().unwrap() as u32 - 1;
        let (s, got) = image(d, page(&list[0]), &list[0]["rect"], ptr::null());
        assert_eq!(s, ReaderStatus::Ok);
        assert_eq!(got, Some((jpeg, READER_IMAGE_JPEG)));
        let (s, got) = image(d, page(&list[1]), &list[1]["rect"], ptr::null());
        assert_eq!(s, ReaderStatus::Ok);
        let (png, kind) = got.expect("the pixels' image");
        assert_eq!(kind, READER_IMAGE_PNG);
        let info = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap().info().clone();
        assert_eq!((info.width, info.height, info.color_type), (2, 2, png::ColorType::Rgb));
        // Over both, or over nothing: no image, and that's no failure.
        let (s, got) = image(d, 0, &serde_json::json!([60, 80, 300, 560]), ptr::null());
        assert_eq!((s, got), (ReaderStatus::Ok, None));
        let (s, got) = image(d, 0, &serde_json::json!([400, 600, 500, 700]), ptr::null());
        assert_eq!((s, got), (ReaderStatus::Ok, None));
        // A page past the end, an empty rect, nowhere to put it.
        assert_eq!(image(d, 1, &list[0]["rect"], ptr::null()).0, ReaderStatus::PageOutOfRange);
        assert_eq!(image(d, 0, &serde_json::json!([100, 100, 100, 200]), ptr::null()).0, ReaderStatus::InvalidArgument);
        let mut kind = 0;
        assert_eq!(reader_figure_image(d, 0, ReaderRect::default(), ptr::null(), ptr::null_mut(), &mut kind), ReaderStatus::InvalidArgument);
        assert_eq!(reader_figures(ptr::null(), ptr::null(), &mut ptr::null_mut()), ReaderStatus::InvalidArgument);
        assert_eq!(reader_bytes_data(ptr::null(), ptr::null_mut()), ptr::null());
        reader_bytes_free(ptr::null_mut());
        reader_close(d);
    }
}

#[test]
fn a_cancelled_call_stops() {
    let (bytes, _) = page();
    unsafe {
        let c = reader_cancel_new();
        reader_cancel_cancel(c);
        let (_, d) = open(&bytes);
        // Before the document's measures are taken, and after.
        assert_eq!(figures(d, c).err(), Some(ReaderStatus::Cancelled));
        let list = figures(d, ptr::null()).unwrap()["figures"].clone();
        assert_eq!(figures(d, c).err(), Some(ReaderStatus::Cancelled));
        let (s, got) = image(d, 0, &list[0]["rect"], c);
        assert_eq!((s, got), (ReaderStatus::Cancelled, None));
        reader_close(d);
        reader_cancel_free(c);
    }
}

/// attention.pdf (when `corpus/` is there): every figure where the flow puts it, read six pages
/// at a time (as the readers do) and the whole document at once; each figure's image asked for.
#[test]
fn attentions_figures_are_the_flows() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/attention.pdf");
    if !path.exists() {
        return;
    }
    unsafe {
        let mut d = ptr::null_mut();
        let p = CString::new(path.to_str().unwrap()).unwrap();
        assert_eq!(reader_open_path(p.as_ptr(), ptr::null(), 0, &mut d), ReaderStatus::Ok);
        let all = figures(d, ptr::null()).unwrap();
        let listed: Vec<serde_json::Value> = all["figures"].as_array().unwrap().iter().map(|f| serde_json::json!({"page": f["page"], "rect": f["rect"]})).collect();
        assert!(listed.len() >= 3, "{all}");
        assert_eq!(listed, flow_regions(d, 6), "six pages at a time");
        assert_eq!(listed, flow_regions(d, reader_page_count(d)), "the whole document");
        for f in all["figures"].as_array().unwrap() {
            let (s, _) = image(d, f["page"].as_u64().unwrap() as u32 - 1, &f["rect"], ptr::null());
            assert_eq!(s, ReaderStatus::Ok, "{f}");
        }
        reader_close(d);
    }
}

/// One page drawing one image, 400 pt square at (72, 92) from the top, whose dictionary entries
/// and stored bytes are given.
fn one_image(dict: &str, data: &[u8]) -> Vec<u8> {
    let content = "q 400 0 0 400 72 300 cm /Im1 Do Q";
    let text = pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /XObject << /Im1 5 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "@@IM1@@".into(),
    ]);
    let mut im = format!("<< /Type /XObject /Subtype /Image {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    im.extend_from_slice(data);
    im.extend_from_slice(b"\nendstream");
    let at = text.windows(7).position(|w| w == b"@@IM1@@").unwrap();
    [&text[..at], &im[..], &text[at + 7..]].concat()
}

/// A gray image of `w` x `h` pixels, all one shade, run-length coded (a few hundred KB stored).
fn gray(w: u32, h: u32) -> Vec<u8> {
    let n = w as usize * h as usize;
    let mut data: Vec<u8> = [129u8, 200].repeat(n / 128);
    if !n.is_multiple_of(128) {
        data.extend_from_slice(&[(257 - n % 128) as u8, 200]);
    }
    data.push(128);
    one_image(&format!("/Width {w} /Height {h} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /RunLengthDecode"), &data)
}

/// An image stored decoded and bigger than READER_FIGURE_IMAGE_MAX_PIXELS isn't decoded (the app
/// renders the region); one at the limit is; a JPEG is its file as stored, whatever its size.
#[test]
fn a_decoded_image_over_the_limit_is_left_to_the_region() {
    let rect = serde_json::json!([72, 92, 472, 492]);
    assert_eq!(READER_FIGURE_IMAGE_MAX_PIXELS, 4096 * 4096);
    unsafe {
        let (_, d) = open(&gray(4096, 4096));
        let (s, got) = image(d, 0, &rect, ptr::null());
        let (png, kind) = got.expect("the image at the limit");
        assert_eq!((s, kind), (ReaderStatus::Ok, READER_IMAGE_PNG));
        let info = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap().info().clone();
        assert_eq!((info.width, info.height), (4096, 4096));
        reader_close(d);
        let (_, d) = open(&gray(4096, 4097));
        assert_eq!(image(d, 0, &rect, ptr::null()), (ReaderStatus::Ok, None), "a row past the limit");
        reader_close(d);
        let mut jpeg = Vec::new();
        jpeg_encoder::Encoder::new(&mut jpeg, 50).encode(&vec![200u8; 4097 * 4096], 4097, 4096, jpeg_encoder::ColorType::Luma).unwrap();
        let (_, d) = open(&one_image("/Width 4097 /Height 4096 /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /DCTDecode", &jpeg));
        assert_eq!(image(d, 0, &rect, ptr::null()), (ReaderStatus::Ok, Some((jpeg, READER_IMAGE_JPEG))));
        reader_close(d);
    }
}

/// attention.pdf's Figure 2, two pictures over one caption, is one run in reader_flow's `runs`
/// with that caption shared; reader_justify packs its tiles as the readers do.
#[test]
fn attentions_figure_2_is_one_run_and_reader_justify_packs_it() {
    unsafe {
        let mut j = ptr::null_mut();
        assert_eq!(reader_justify([1.0f32, 1.0, 8.0, 1.0, 1.0].as_ptr(), 5, 400.0, 100.0, 0.0, &mut j), ReaderStatus::Ok);
        assert_eq!(string(j), "[[0,2,true],[2,3,true],[3,5,false]]");
        assert_eq!(reader_justify(ptr::null(), 0, 400.0, 100.0, 0.0, &mut j), ReaderStatus::Ok);
        assert_eq!(string(j), "[]");
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/attention.pdf");
    if !path.exists() {
        return;
    }
    unsafe {
        let mut d = ptr::null_mut();
        let p = CString::new(path.to_str().unwrap()).unwrap();
        assert_eq!(reader_open_path(p.as_ptr(), ptr::null(), 0, &mut d), ReaderStatus::Ok);
        let mut t = ptr::null_mut();
        assert_eq!(reader_flow(d, 0, 6, ptr::null(), &mut t), ReaderStatus::Ok);
        let flow: serde_json::Value = serde_json::from_str(&string(t)).unwrap();
        let blocks = flow["blocks"].as_array().unwrap();
        let runs = flow["runs"].as_array().unwrap();
        let fig2 = runs.iter().find(|r| r["shared"].as_u64().is_some_and(|s| blocks[s as usize]["spans"][0]["text"].as_str().is_some_and(|t| t.starts_with("Figure 2")))).expect("Figure 2's run");
        let figures: Vec<u64> = fig2["figures"].as_array().unwrap().iter().map(|f| f[0].as_u64().unwrap()).collect();
        assert_eq!(figures.len(), 2, "{fig2}");
        assert!(figures.iter().all(|&f| blocks[f as usize]["kind"] == "figure" && blocks[f as usize]["region"]["page"] == 4), "{fig2}");
        assert_eq!(fig2["rtl"], false);
        reader_close(d);
    }
}
