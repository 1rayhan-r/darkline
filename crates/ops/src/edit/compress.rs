//! Making files smaller without changing how they look: drop unreachable objects, merge
//! identical streams and font dictionaries, recompress Flate streams at the best level, and
//! (from the CLI, with decoded pixels from the reader) re-encode oversized images as JPEG.

use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use rayon::prelude::*;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};

#[derive(Clone, Copy, Debug)]
pub struct CompressOptions {
    /// Remove objects nothing refers to.
    pub prune: bool,
    /// Merge identical streams and font dictionaries.
    pub dedupe: bool,
    /// Recompress Flate streams (and compress uncompressed ones) at the best level.
    pub recompress: bool,
}

impl Default for CompressOptions {
    fn default() -> Self {
        Self { prune: true, dedupe: true, recompress: true }
    }
}

/// What `compress` changed.
#[derive(Clone, Debug, Default, Serialize, schemars::JsonSchema)]
pub struct CompressReport {
    pub input_bytes: u64,
    pub output_bytes: u64,
    /// Negative when the result is larger (then the CLI keeps the original unless forced).
    pub saved_bytes: i64,
    pub saved_percent: f32,
    pub unused_removed: usize,
    pub duplicates_removed: usize,
    pub streams_recompressed: usize,
    pub images_recompressed: usize,
    /// Bytes saved on images alone.
    pub image_bytes_saved: i64,
}

fn filters(s: &Stream) -> Vec<Vec<u8>> {
    match s.dict.get(b"Filter") {
        Ok(Object::Name(n)) => vec![n.clone()],
        Ok(Object::Array(a)) => a.iter().filter_map(|x| x.as_name().ok().map(|n| n.to_vec())).collect(),
        _ => vec![],
    }
}

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::ZlibEncoder::new(Vec::with_capacity(data.len() / 2), flate2::Compression::best());
    let _ = e.write_all(data);
    e.finish().unwrap_or_default()
}

fn inflate(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len() * 3);
    flate2::read::ZlibDecoder::new(data).take(1 << 30).read_to_end(&mut out).ok()?;
    Some(out)
}

fn is_type(d: &Dictionary, t: &[u8]) -> bool {
    d.get(b"Type").and_then(|x| x.as_name()).is_ok_and(|n| n == t)
}

/// Recompress one stream if that makes it smaller.
fn recompress(s: &mut Stream) -> bool {
    if is_type(&s.dict, b"Metadata") || is_type(&s.dict, b"XRef") || is_type(&s.dict, b"ObjStm") {
        return false;
    }
    let f = filters(s);
    let plain = match f.iter().map(|x| x.as_slice()).collect::<Vec<_>>()[..] {
        [] => {
            if !s.allows_compression {
                return false;
            }
            s.content.clone()
        }
        // Inflate only: predictor-encoded data stays predictor-encoded, so DecodeParms holds.
        [b"FlateDecode"] | [b"Fl"] => match inflate(&s.content) {
            Some(p) => p,
            None => return false,
        },
        _ => return false,
    };
    let packed = deflate(&plain);
    if packed.len() + 16 < s.content.len() {
        if f.is_empty() {
            s.dict.set("Filter", Object::Name(b"FlateDecode".to_vec()));
        }
        s.set_content(packed);
        return true;
    }
    false
}

fn replace_refs(o: &mut Object, map: &HashMap<ObjectId, ObjectId>) {
    match o {
        Object::Reference(id) => {
            if let Some(n) = map.get(id) {
                *id = *n;
            }
        }
        Object::Array(a) => a.iter_mut().for_each(|x| replace_refs(x, map)),
        Object::Dictionary(d) => d.iter_mut().for_each(|(_, v)| replace_refs(v, map)),
        Object::Stream(s) => s.dict.iter_mut().for_each(|(_, v)| replace_refs(v, map)),
        _ => {}
    }
}

/// Merge identical streams (and font, font descriptor and graphics state dictionaries, which
/// become identical once their streams merge). Pages and annotations are never merged.
fn dedupe(doc: &mut Document) -> usize {
    let mut removed = 0;
    for _ in 0..3 {
        let mut seen: HashMap<u64, Vec<ObjectId>> = HashMap::new();
        let mut map = HashMap::new();
        for (id, o) in &doc.objects {
            let key = match o {
                Object::Stream(s) if !is_type(&s.dict, b"XRef") && !is_type(&s.dict, b"ObjStm") => {
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    s.content.hash(&mut h);
                    format!("{:?}", s.dict.iter().filter(|(k, _)| k.as_slice() != b"Length").collect::<Vec<_>>()).hash(&mut h);
                    h.finish()
                }
                Object::Dictionary(d) if is_type(d, b"Font") || is_type(d, b"FontDescriptor") || is_type(d, b"ExtGState") => {
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    format!("{d:?}").hash(&mut h);
                    h.finish()
                }
                _ => continue,
            };
            let bucket = seen.entry(key).or_default();
            let same = bucket.iter().find(|other| match (doc.objects.get(other), o) {
                (Some(Object::Stream(a)), Object::Stream(b)) => a.content == b.content && format!("{:?}", a.dict.iter().filter(|(k, _)| k.as_slice() != b"Length").collect::<Vec<_>>()) == format!("{:?}", b.dict.iter().filter(|(k, _)| k.as_slice() != b"Length").collect::<Vec<_>>()),
                (Some(Object::Dictionary(a)), Object::Dictionary(b)) => format!("{a:?}") == format!("{b:?}"),
                _ => false,
            });
            match same {
                Some(first) => {
                    map.insert(*id, *first);
                }
                None => bucket.push(*id),
            }
        }
        if map.is_empty() {
            break;
        }
        for o in doc.objects.values_mut() {
            replace_refs(o, &map);
        }
        let mut trailer = Object::Dictionary(std::mem::take(&mut doc.trailer));
        replace_refs(&mut trailer, &map);
        if let Object::Dictionary(t) = trailer {
            doc.trailer = t;
        }
        for id in map.keys() {
            doc.objects.remove(id);
        }
        removed += map.len();
    }
    removed
}

/// Shrink `doc` in place. The caller saves it (with object streams) and fills in the sizes.
pub fn compress(doc: &mut Document, o: &CompressOptions) -> CompressReport {
    let mut r = CompressReport::default();
    if o.prune {
        r.unused_removed = doc.prune_objects().len();
    }
    if o.dedupe {
        r.duplicates_removed = dedupe(doc);
        if o.prune {
            r.unused_removed += doc.prune_objects().len();
        }
    }
    if o.recompress {
        r.streams_recompressed = doc
            .objects
            .par_iter_mut()
            .filter(|(_, o)| matches!(o, Object::Stream(_)))
            .map(|(_, o)| if let Object::Stream(s) = o { recompress(s) as usize } else { 0 })
            .sum();
    }
    r
}

/// Replace image `id` with a JPEG (`gray`: one channel, else RGB). Keeps its soft mask; drops
/// what no longer applies (decode arrays, colour-key masks, predictor parameters).
pub fn replace_image(doc: &mut Document, id: ObjectId, width: u32, height: u32, gray: bool, jpeg: Vec<u8>) -> bool {
    let Ok(Object::Stream(s)) = doc.get_object(id) else { return false };
    let old = s.dict.clone();
    let mut d = Dictionary::new();
    d.set("Type", Object::Name(b"XObject".to_vec()));
    d.set("Subtype", Object::Name(b"Image".to_vec()));
    d.set("Width", Object::Integer(width as i64));
    d.set("Height", Object::Integer(height as i64));
    d.set("ColorSpace", Object::Name(if gray { b"DeviceGray".to_vec() } else { b"DeviceRGB".to_vec() }));
    d.set("BitsPerComponent", Object::Integer(8));
    d.set("Filter", Object::Name(b"DCTDecode".to_vec()));
    for k in [b"SMask".as_slice(), b"Interpolate", b"OC", b"Metadata", b"Intent", b"StructParent", b"Name"] {
        if let Ok(v) = old.get(k) {
            d.set(k, v.clone());
        }
    }
    if let Ok(m @ Object::Reference(_)) = old.get(b"Mask") {
        d.set("Mask", m.clone());
    }
    doc.objects.insert(id, Object::Stream(Stream::new(d, jpeg).with_compression(false)));
    true
}

#[allow(dead_code)]
fn _unused(_: HashSet<u8>) {}
