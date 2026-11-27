//! PDFs from images: JPEG embedded as it is (no re-encoding), PNG losslessly (Flate, with
//! its alpha channel as a soft mask).

use crate::pdf::{Data, Dict, EditDoc, Obj, StreamObj};
use crate::util::invalid;
use reader_core::Result;

pub struct ImageInput {
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug)]
pub enum PageSize {
    /// The page is the image's size at `dpi` (default: the resolution the file records, else 96).
    Fit { dpi: Option<f64> },
    /// A fixed page (points), the image scaled to fit inside the margin and centred.
    Fixed { w: f64, h: f64, margin: f64 },
}

struct Decoded {
    w: u32,
    h: u32,
    dpi: Option<f64>,
    dict: Dict,
    data: Vec<u8>,
    smask: Option<Vec<u8>>,
}

fn jpeg(b: &[u8]) -> Option<Decoded> {
    if !b.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let (mut i, mut dpi, mut adobe) = (2usize, None, false);
    while i + 4 <= b.len() {
        if b[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = b[i + 1];
        if m == 0xD8 || (0xD0..=0xD7).contains(&m) || m == 0x01 || m == 0xFF {
            i += if m == 0xFF { 1 } else { 2 };
            continue;
        }
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        let seg = b.get(i + 4..i + 2 + len)?;
        match m {
            0xE0 if seg.starts_with(b"JFIF\0") && seg.len() >= 12 => {
                let (unit, x) = (seg[7], u16::from_be_bytes([seg[8], seg[9]]) as f64);
                dpi = match unit {
                    1 if x > 1.0 => Some(x),
                    2 if x > 1.0 => Some(x * 2.54),
                    _ => dpi,
                };
            }
            0xEE if seg.starts_with(b"Adobe") => adobe = true,
            0xC0..=0xCF if !matches!(m, 0xC4 | 0xC8 | 0xCC) && seg.len() >= 6 => {
                let h = u16::from_be_bytes([seg[1], seg[2]]) as u32;
                let w = u16::from_be_bytes([seg[3], seg[4]]) as u32;
                let comps = seg[5];
                let mut d = Dict::new();
                d.set("ColorSpace", Obj::Name(match comps {
                    1 => b"DeviceGray".to_vec(),
                    4 => b"DeviceCMYK".to_vec(),
                    _ => b"DeviceRGB".to_vec(),
                }));
                if comps == 4 && adobe {
                    // Adobe CMYK JPEGs store inverted values.
                    d.set("Decode", Obj::Array([1, 0, 1, 0, 1, 0, 1, 0].iter().map(|v| Obj::Int(*v)).collect()));
                }
                d.set("BitsPerComponent", Obj::Int(8));
                d.set("Filter", Obj::Name(b"DCTDecode".to_vec()));
                return Some(Decoded { w, h, dpi, dict: d, data: b.to_vec(), smask: None });
            }
            0xDA => break,
            _ => {}
        }
        i += 2 + len;
    }
    None
}

fn png(b: &[u8]) -> Option<std::result::Result<Decoded, String>> {
    if !b.starts_with(b"\x89PNG") {
        return None;
    }
    Some((|| {
        let mut dec = png::Decoder::new(std::io::Cursor::new(b));
        dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut r = dec.read_info().map_err(|e| e.to_string())?;
        let mut buf = vec![0; r.output_buffer_size().ok_or("image too large")?];
        let info = r.next_frame(&mut buf).map_err(|e| e.to_string())?;
        buf.truncate(info.buffer_size());
        let dpi = r.info().pixel_dims.and_then(|p| (p.unit == png::Unit::Meter && p.xppu > 0).then_some(p.xppu as f64 * 0.0254));
        let (w, h) = (info.width, info.height);
        let (data, smask, gray) = match info.color_type {
            png::ColorType::Grayscale => (buf, None, true),
            png::ColorType::GrayscaleAlpha => (buf.as_chunks::<2>().0.iter().map(|c| c[0]).collect(), Some(buf.as_chunks::<2>().0.iter().map(|c| c[1]).collect::<Vec<u8>>()), true),
            png::ColorType::Rgb => (buf, None, false),
            png::ColorType::Rgba => (buf.as_chunks::<4>().0.iter().flat_map(|c| [c[0], c[1], c[2]]).collect(), Some(buf.as_chunks::<4>().0.iter().map(|c| c[3]).collect()), false),
            png::ColorType::Indexed => return Err("indexed PNG was not expanded".into()),
        };
        let smask = smask.filter(|a: &Vec<u8>| a.iter().any(|&v| v != 255));
        let mut d = Dict::new();
        d.set("ColorSpace", Obj::Name(if gray { b"DeviceGray".to_vec() } else { b"DeviceRGB".to_vec() }));
        d.set("BitsPerComponent", Obj::Int(8));
        Ok(Decoded { w, h, dpi, dict: d, data, smask })
    })())
}

/// One page per image, in order.
pub fn images_to_pdf(images: &[ImageInput], size: PageSize) -> Result<EditDoc> {
    if images.is_empty() {
        return Err(invalid("no images given"));
    }
    let mut doc = EditDoc::blank();
    let pages_id = doc.add(Obj::Null);
    let mut kids = Vec::new();
    for img in images {
        let (im, dec) = image_object(&mut doc, &img.name, &img.bytes)?;
        let (pw, ph, x, y, dw, dh) = match size {
            PageSize::Fit { dpi } => {
                let dpi = dpi.or(dec.dpi).unwrap_or(96.0);
                let (w, h) = (dec.w as f64 * 72.0 / dpi, dec.h as f64 * 72.0 / dpi);
                (w, h, 0.0, 0.0, w, h)
            }
            PageSize::Fixed { w, h, margin } => {
                let (aw, ah) = ((w - 2.0 * margin).max(1.0), (h - 2.0 * margin).max(1.0));
                let k = (aw / dec.w as f64).min(ah / dec.h as f64);
                let (dw, dh) = (dec.w as f64 * k, dec.h as f64 * k);
                (w, h, (w - dw) / 2.0, (h - dh) / 2.0, dw, dh)
            }
        };
        let content = format!("q {} 0 0 {} {} {} cm /Im0 Do Q\n", fmt(dw), fmt(dh), fmt(x), fmt(y));
        let contents = super::stamp::new_stream(&mut doc, content.as_bytes());
        let mut xo = Dict::new();
        xo.set("Im0", im);
        let mut res = Dict::new();
        res.set("XObject", Obj::Dict(xo));
        let mut page = Dict::new();
        page.set("Type", Obj::name(b"Page"));
        page.set("Parent", pages_id);
        page.set("MediaBox", super::rect_obj([0.0, 0.0, pw, ph]));
        page.set("Resources", Obj::Dict(res));
        page.set("Contents", contents);
        kids.push(Obj::Ref(doc.add(Obj::Dict(page))));
    }
    let mut pages = Dict::new();
    pages.set("Type", Obj::name(b"Pages"));
    pages.set("Count", Obj::Int(kids.len() as i64));
    pages.set("Kids", Obj::Array(kids));
    doc.set(pages_id, Obj::Dict(pages));
    let mut cat = Dict::new();
    cat.set("Type", Obj::name(b"Catalog"));
    cat.set("Pages", pages_id);
    let root = doc.add(Obj::Dict(cat));
    doc.st.root = Some(root);
    Ok(doc)
}

pub(crate) fn fmt(v: f64) -> String {
    let s = format!("{:.4}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" { "0".into() } else { s.to_string() }
}

/// What [`image_object`] made: the image's size in pixels and the resolution its file records.
pub(crate) struct ImageMade {
    pub(crate) w: u32,
    pub(crate) h: u32,
    pub(crate) dpi: Option<f64>,
}

/// An image XObject (and its soft mask) from a JPEG (kept as it is) or a PNG (Flate).
pub(crate) fn image_object(doc: &mut EditDoc, name: &str, bytes: &[u8]) -> Result<(crate::pdf::Ref, ImageMade)> {
    let dec = match jpeg(bytes) {
        Some(d) => d,
        None => match png(bytes) {
            Some(Ok(d)) => d,
            Some(Err(e)) => return Err(invalid(format!("{}: {e}", name))),
            None => return Err(invalid(format!("{}: only JPEG and PNG images are supported", name))),
        },
    };
    if dec.w == 0 || dec.h == 0 {
        return Err(invalid(format!("{}: the image has no pixels", name)));
    }
    let mut dict = dec.dict;
    dict.set("Type", Obj::name(b"XObject"));
    dict.set("Subtype", Obj::name(b"Image"));
    dict.set("Width", Obj::Int(dec.w as i64));
    dict.set("Height", Obj::Int(dec.h as i64));
    let jpeg_data = dict.has(b"Filter");
    if let Some(a) = dec.smask {
        let mut md = Dict::new();
        md.set("Type", Obj::name(b"XObject"));
        md.set("Subtype", Obj::name(b"Image"));
        md.set("Width", Obj::Int(dec.w as i64));
        md.set("Height", Obj::Int(dec.h as i64));
        md.set("ColorSpace", Obj::name(b"DeviceGray"));
        md.set("BitsPerComponent", Obj::Int(8));
        md.set("Filter", Obj::name(b"FlateDecode"));
        let m = doc.add(Obj::Stream(Box::new(StreamObj { dict: md, data: Data::Bytes(crate::pdf::write::deflate(&a, 6)) })));
        dict.set("SMask", m);
    }
    let data = if jpeg_data {
        dec.data
    } else {
        dict.set("Filter", Obj::name(b"FlateDecode"));
        crate::pdf::write::deflate(&dec.data, 6)
    };
    let im = doc.add(Obj::Stream(Box::new(StreamObj { dict, data: Data::Bytes(data) })));
    Ok((im, ImageMade { w: dec.w, h: dec.h, dpi: dec.dpi }))
}
