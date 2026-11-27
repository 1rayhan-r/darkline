//! Writing new PDFs with lopdf.
//!
//! Two kinds of edit:
//! - [`assemble`] builds a new document from pages of one or more sources (split, merge,
//!   select, reorder, duplicate), copying only the objects those pages reach and carrying the
//!   outline, links, form fields, layers and attachments across.
//! - The rest change a loaded document in place (rotate, crop, metadata, compress, encrypt,
//!   stamp, redact), which keeps everything else in the file as it was.
//!
//! Inputs are decrypted on load; outputs are unencrypted unless [`encrypt`] is applied.

mod assemble;
mod compress;
mod crypt;
mod images;
mod pages;
pub mod redact;
mod stamp;

pub use assemble::{AssembleOptions, OutlineMode, Pick, assemble};
pub use compress::{CompressOptions, CompressReport, compress, replace_image};
pub use crypt::{EncryptOptions, Method, encrypt};
pub use images::{ImageInput, PageSize, images_to_pdf};
pub use pages::{Metadata, crop, get_metadata, rotate, set_metadata};
pub use redact::{RedactImage, RedactReport, redact};
pub use stamp::{Anchor, StampFont, StampSpec, stamp};

use crate::util::bad_pdf;
use kurbo::Affine;
use lopdf::{Dictionary, Document, Object, ObjectId};
use reader_core::{Error, ErrorKind, Result};

/// Load a document for editing, decrypting it with `password` when it is encrypted.
pub fn load(bytes: &[u8], password: Option<&str>) -> Result<Document> {
    let opts = |reconstruct: bool| lopdf::LoadOptions {
        password: password.map(String::from),
        max_decompressed_size: Some(reader_core_decode_cap()),
        force_reconstruct: reconstruct,
        ..Default::default()
    };
    // A damaged cross-reference table: rebuild it by scanning the file.
    let r = Document::load_mem_with_options(bytes, opts(false)).or_else(|e| {
        let lower = e.to_string().to_lowercase();
        if lower.contains("password") || lower.contains("decrypt") { Err(e) } else { Document::load_mem_with_options(bytes, opts(true)) }
    });
    let doc = r.map_err(|e| {
        let msg = e.to_string();
        let lower = msg.to_lowercase();
        if lower.contains("password") || lower.contains("decrypt") || lower.contains("encrypt") {
            Error::new(ErrorKind::Encrypted, format!("cannot decrypt the document: {msg}"))
        } else {
            bad_pdf(format!("the writer can't read this file: {msg}"))
        }
    })?;
    if doc.get_pages().is_empty() {
        return Err(bad_pdf("the writer found no pages in this file (it may be damaged; the `info` command shows what the reader recovers)"));
    }
    Ok(doc)
}

/// The most a single stream may decode to while loading (the reader uses the same cap).
fn reader_core_decode_cap() -> usize {
    512 << 20
}

/// How to write a document.
#[derive(Clone, Copy, Debug, Default)]
pub struct SaveOptions {
    /// Pack small objects into compressed object streams and write a cross-reference stream
    /// (PDF 1.5+): smaller files.
    pub object_streams: bool,
    /// Flate-compress streams that aren't compressed.
    pub compress_streams: bool,
    /// Spend more time for smaller object streams (zlib level 9 instead of 6).
    pub best: bool,
}

/// Serialise `doc`.
pub fn save(doc: &mut Document, o: SaveOptions) -> Result<Vec<u8>> {
    if o.compress_streams {
        doc.compress();
    }
    let mut out = Vec::new();
    let r = if o.object_streams {
        doc.save_with_options(&mut out, lopdf::SaveOptions::builder().use_object_streams(true).use_xref_streams(true).compression_level(if o.best { 9 } else { 6 }).build())
    } else {
        doc.save_to(&mut out)
    };
    r.map_err(|e| Error::new(ErrorKind::Io, format!("writing the PDF failed: {e}")))?;
    Ok(out)
}

/// Page object ids in page order.
pub fn page_ids(doc: &Document) -> Vec<ObjectId> {
    doc.get_pages().into_values().collect()
}

pub(crate) fn resolve<'a>(doc: &'a Document, o: &'a Object) -> &'a Object {
    let mut cur = o;
    for _ in 0..32 {
        match cur {
            Object::Reference(id) => match doc.get_object(*id) {
                Ok(next) => cur = next,
                Err(_) => return &Object::Null,
            },
            _ => return cur,
        }
    }
    &Object::Null
}

pub(crate) fn dict_get<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    d.get(key).ok().map(|o| resolve(doc, o)).filter(|o| !matches!(o, Object::Null))
}

pub(crate) fn num(o: &Object) -> Option<f64> {
    match o {
        Object::Integer(i) => Some(*i as f64),
        Object::Real(r) => Some(*r as f64),
        _ => None,
    }
}

pub(crate) fn rect_of(doc: &Document, o: &Object) -> Option<[f64; 4]> {
    let a = resolve(doc, o).as_array().ok()?;
    let v: Vec<f64> = a.iter().filter_map(|x| num(resolve(doc, x))).collect();
    (v.len() >= 4).then(|| [v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])])
}

/// A page attribute, inherited from the page tree when the page doesn't set it.
pub(crate) fn inherited<'a>(doc: &'a Document, page: ObjectId, key: &[u8]) -> Option<&'a Object> {
    let mut cur = doc.get_dictionary(page).ok()?;
    for _ in 0..64 {
        if let Ok(v) = cur.get(key) {
            return Some(v);
        }
        let parent = cur.get(b"Parent").ok()?.as_reference().ok()?;
        cur = doc.get_dictionary(parent).ok()?;
    }
    None
}

/// A page's boxes and rotation, resolved through inheritance.
#[derive(Clone, Copy, Debug)]
pub struct PageGeom {
    pub media: [f64; 4],
    pub crop: [f64; 4],
    pub rotate: i32,
}

impl PageGeom {
    pub fn of(doc: &Document, page: ObjectId) -> PageGeom {
        let media = inherited(doc, page, b"MediaBox").and_then(|o| rect_of(doc, o)).unwrap_or([0.0, 0.0, 612.0, 792.0]);
        let crop = inherited(doc, page, b"CropBox").and_then(|o| rect_of(doc, o)).unwrap_or(media);
        let rotate = inherited(doc, page, b"Rotate").and_then(|o| num(resolve(doc, o))).unwrap_or(0.0) as i32;
        PageGeom { media, crop, rotate: rotate.rem_euclid(360) / 90 * 90 }
    }

    /// The visible box: the crop box clipped to the media box.
    pub fn visible(&self) -> [f64; 4] {
        let (m, c) = (self.media, self.crop);
        let b = [c[0].max(m[0]), c[1].max(m[1]), c[2].min(m[2]), c[3].min(m[3])];
        if b[2] - b[0] < 1.0 || b[3] - b[1] < 1.0 { m } else { b }
    }

    /// Displayed width and height (after rotation).
    pub fn size(&self) -> (f64, f64) {
        let v = self.visible();
        let (w, h) = (v[2] - v[0], v[3] - v[1]);
        if self.rotate % 180 == 90 { (h, w) } else { (w, h) }
    }

    /// PDF user space to page space (the displayed page, origin top-left, y down), the same
    /// transform the reader uses.
    pub fn to_page(&self) -> Affine {
        let v = self.visible();
        let base_h = v[3] - v[1];
        let (w, h) = self.size();
        let cw90 = Affine::new([0.0, 1.0, -1.0, 0.0, 0.0, 0.0]);
        let ccw90 = Affine::new([0.0, -1.0, 1.0, 0.0, 0.0, 0.0]);
        let rot = match self.rotate {
            90 => cw90 * Affine::translate((0.0, -w)),
            180 => Affine::scale(-1.0) * Affine::translate((-w, -h)),
            270 => Affine::translate((0.0, h)) * ccw90,
            _ => Affine::IDENTITY,
        };
        rot * Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, base_h]) * Affine::translate((-v[0], -v[1]))
    }

    /// A page-space rectangle in user space.
    pub fn user_rect(&self, r: [f64; 4]) -> [f64; 4] {
        let inv = self.to_page().inverse();
        let pts = [(r[0], r[1]), (r[2], r[1]), (r[2], r[3]), (r[0], r[3])].map(|(x, y)| inv * kurbo::Point::new(x, y));
        let xs = pts.map(|p| p.x);
        let ys = pts.map(|p| p.y);
        [xs.iter().cloned().fold(f64::INFINITY, f64::min), ys.iter().cloned().fold(f64::INFINITY, f64::min), xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max), ys.iter().cloned().fold(f64::NEG_INFINITY, f64::max)]
    }
}

pub(crate) fn real(v: f64) -> Object {
    let r = (v * 1000.0).round() / 1000.0;
    if r.fract() == 0.0 && r.abs() < 1e9 { Object::Integer(r as i64) } else { Object::Real(r as f32) }
}

pub(crate) fn rect_obj(r: [f64; 4]) -> Object {
    Object::Array(r.iter().map(|v| real(*v)).collect())
}
