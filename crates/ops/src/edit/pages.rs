//! In-place page and document edits: rotation, crop boxes, metadata.

use super::{PageGeom, dict_get, page_ids, rect_obj, resolve};
use crate::util::{decode_text, encode_text, invalid, pdf_date, to_pdf_date};
use lopdf::{Dictionary, Document, Object, StringFormat};
use reader_core::{Error, ErrorKind, Result};
use serde::Serialize;
use std::collections::BTreeMap;

/// Rotate `pages` (0-based) by `degrees` (a multiple of 90), or set their rotation to it with `absolute`.
pub fn rotate(doc: &mut Document, pages: &[usize], degrees: i32, absolute: bool) -> Result<()> {
    if degrees % 90 != 0 {
        return Err(invalid(format!("rotation must be a multiple of 90, not {degrees}")));
    }
    let ids = page_ids(doc);
    for &p in pages {
        let id = *ids.get(p).ok_or_else(|| Error::page(p, ids.len()))?;
        let cur = PageGeom::of(doc, id).rotate;
        let new = if absolute { degrees } else { cur + degrees }.rem_euclid(360);
        let d = doc.get_dictionary_mut(id).map_err(|e| Error::new(ErrorKind::InvalidPdf, e.to_string()))?;
        d.set("Rotate", Object::Integer(new as i64));
    }
    Ok(())
}

/// Set each page's crop box to a page-space rectangle (points from the displayed top-left).
/// Returns the new boxes in user space.
pub fn crop(doc: &mut Document, boxes: &[(usize, [f64; 4])]) -> Result<Vec<[f64; 4]>> {
    let ids = page_ids(doc);
    let mut out = Vec::new();
    for &(p, r) in boxes {
        let id = *ids.get(p).ok_or_else(|| Error::page(p, ids.len()))?;
        let g = PageGeom::of(doc, id);
        let u = g.user_rect(r);
        let m = g.media;
        let b = [u[0].max(m[0]), u[1].max(m[1]), u[2].min(m[2]), u[3].min(m[3])];
        if b[2] - b[0] < 1.0 || b[3] - b[1] < 1.0 {
            return Err(invalid(format!("the crop box for page {} is empty or outside the page", p + 1)));
        }
        let d = doc.get_dictionary_mut(id).map_err(|e| Error::new(ErrorKind::InvalidPdf, e.to_string()))?;
        d.set("CropBox", rect_obj(b));
        // A trim or art box larger than the new crop box would contradict it.
        d.remove(b"TrimBox");
        d.remove(b"ArtBox");
        out.push(b);
    }
    Ok(out)
}

/// Document metadata: the info dictionary, plus XMP when asked for.
#[derive(Clone, Debug, Default, Serialize, schemars::JsonSchema)]
pub struct Metadata {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
    pub creator: Option<String>,
    pub producer: Option<String>,
    /// ISO 8601.
    pub creation_date: Option<String>,
    pub modification_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trapped: Option<String>,
    /// Other info dictionary entries.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub custom: BTreeMap<String, String>,
    /// The XMP packet (with --xmp).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub xmp: Option<String>,
    /// The document has an XMP packet (which viewers may prefer over the info dictionary).
    pub has_xmp: bool,
}

const KEYS: [(&str, &str); 8] = [
    ("title", "Title"),
    ("author", "Author"),
    ("subject", "Subject"),
    ("keywords", "Keywords"),
    ("creator", "Creator"),
    ("producer", "Producer"),
    ("creation_date", "CreationDate"),
    ("modification_date", "ModDate"),
];

fn info_dict(doc: &Document) -> Option<&Dictionary> {
    doc.trailer.get(b"Info").ok().map(|o| resolve(doc, o)).and_then(|o| o.as_dict().ok())
}

fn xmp(doc: &Document) -> Option<Vec<u8>> {
    let cat = doc.catalog().ok()?;
    let s = dict_get(doc, cat, b"Metadata")?.as_stream().ok()?;
    s.decompressed_content().ok().or_else(|| Some(s.content.clone()))
}

pub fn get_metadata(doc: &Document, with_xmp: bool) -> Metadata {
    let mut m = Metadata::default();
    let x = xmp(doc);
    m.has_xmp = x.is_some();
    if with_xmp {
        m.xmp = x.map(|b| String::from_utf8_lossy(&b).into_owned());
    }
    let Some(info) = info_dict(doc) else { return m };
    for (k, v) in info.iter() {
        let text = match resolve(doc, v) {
            Object::String(s, _) => decode_text(s),
            Object::Name(n) => String::from_utf8_lossy(n).into_owned(),
            other => format!("{other:?}"),
        };
        let date = |s: &str| pdf_date(s);
        match k.as_slice() {
            b"Title" => m.title = Some(text),
            b"Author" => m.author = Some(text),
            b"Subject" => m.subject = Some(text),
            b"Keywords" => m.keywords = Some(text),
            b"Creator" => m.creator = Some(text),
            b"Producer" => m.producer = Some(text),
            b"CreationDate" => m.creation_date = Some(date(&text)),
            b"ModDate" => m.modification_date = Some(date(&text)),
            b"Trapped" => m.trapped = Some(text),
            other => {
                m.custom.insert(String::from_utf8_lossy(other).into_owned(), text);
            }
        }
    }
    m
}

/// Apply changes to the info dictionary: `(field, Some(value))` sets, `(field, None)` removes.
/// Fields are the [`Metadata`] names (`title`, `creation_date`...) or any other info key as
/// written (`Company`). `strip_xmp` removes the XMP packet so readers don't show stale values.
pub fn set_metadata(doc: &mut Document, changes: &[(String, Option<String>)], clear: bool, strip_xmp: bool) -> Result<()> {
    let mut info = if clear { Dictionary::new() } else { info_dict(doc).cloned().unwrap_or_default() };
    for (field, value) in changes {
        let key = KEYS.iter().find(|(f, k)| f.eq_ignore_ascii_case(field) || k.eq_ignore_ascii_case(field)).map(|(_, k)| k.to_string()).unwrap_or_else(|| field.clone());
        if key.is_empty() || key.contains(['/', ' ', '(', ')', '<', '>', '[', ']', '{', '}', '%']) {
            return Err(invalid(format!("`{field}` is not a usable metadata key")));
        }
        match value {
            None => {
                info.remove(key.as_bytes());
            }
            Some(v) => {
                let bytes = if key == "CreationDate" || key == "ModDate" {
                    let d = if v == "now" { now_pdf_date() } else { to_pdf_date(v).ok_or_else(|| invalid(format!("`{v}` is not a date (use ISO 8601, e.g. 2024-05-01T12:00:00Z, or now)")))? };
                    d.into_bytes()
                } else {
                    encode_text(v)
                };
                info.set(key.as_bytes().to_vec(), Object::String(bytes, StringFormat::Literal));
            }
        }
    }
    let id = match doc.trailer.get(b"Info").and_then(|o| o.as_reference()) {
        Ok(id) => {
            doc.objects.insert(id, Object::Dictionary(info));
            id
        }
        Err(_) => doc.add_object(Object::Dictionary(info)),
    };
    doc.trailer.set("Info", Object::Reference(id));
    if strip_xmp && let Ok(cat) = doc.catalog_mut() {
        cat.remove(b"Metadata");
    }
    Ok(())
}

fn now_pdf_date() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("D:{y:04}{m:02}{d:02}{:02}{:02}{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}
