//! Compression beyond the lossless rewrite (`options`): images drawn above a resolution, or stored
//! without lossy compression, re-encoded as JPEG. Shared by the CLI's `compress --images` and the app.

use super::{EditDoc, Op, ReplaceImage};
use crate::inspect::{ExtractMode, Inspector, PixelData};
use crate::pdf::{CompressOptions, Data, Obj, Ref, SaveMode, SaveOptions};
use crate::util::{Bytes, par_map};
use reader_core::{Error, ErrorKind, Result};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// How a compressed copy is written: a rewrite with object streams, identical streams merged
/// and every Flate stream recompressed at level 9. Lossless.
pub fn options() -> SaveOptions {
    SaveOptions { mode: SaveMode::Rewrite, object_streams: Some(true), compress: Some(CompressOptions { dedupe: true, recompress: true, level: 9 }), ..Default::default() }
}

fn io(e: std::io::Error) -> Error {
    Error::new(ErrorKind::Io, e.to_string())
}

/// Downsample `channels`-sample pixels by a box filter to `nw` x `nh`.
fn downsample(data: &[u8], w: u32, h: u32, ch: usize, nw: u32, nh: u32) -> Vec<u8> {
    let mut out = vec![0u8; (nw * nh) as usize * ch];
    for y in 0..nh {
        let (sy0, sy1) = ((y as u64 * h as u64 / nh as u64) as u32, (((y + 1) as u64 * h as u64).div_ceil(nh as u64) as u32).min(h).max(1));
        for x in 0..nw {
            let (sx0, sx1) = ((x as u64 * w as u64 / nw as u64) as u32, (((x + 1) as u64 * w as u64).div_ceil(nw as u64) as u32).min(w).max(1));
            let mut acc = [0u32; 4];
            let mut n = 0u32;
            for sy in sy0..sy1.max(sy0 + 1) {
                for sx in sx0..sx1.max(sx0 + 1) {
                    let i = ((sy.min(h - 1) * w + sx.min(w - 1)) as usize) * ch;
                    for c in 0..ch {
                        acc[c] += data[i + c] as u32;
                    }
                    n += 1;
                }
            }
            let o = ((y * nw + x) as usize) * ch;
            for c in 0..ch {
                out[o + c] = (acc[c] / n.max(1)) as u8;
            }
        }
    }
    out
}

/// Re-encode images drawn above `max_dpi` or stored without lossy compression, as an operation.
/// Pixels are decoded one batch of pages at a time and the JPEGs go to a spill file, so memory
/// stays bounded however many images the document has. Returns (images replaced, bytes saved).
pub fn recompress_images(insp: &Inspector, bytes: &Bytes, doc: &mut EditDoc, max_dpi: f32, quality: u8, threads: usize) -> Result<(usize, i64)> {
    let pages: Vec<usize> = (0..insp.page_count()).collect();
    // Pass 1: placements, for the resolution each image is drawn at.
    let none = Mutex::new(HashSet::new());
    let mut dpi: HashMap<String, f32> = HashMap::new();
    let mut infos = HashMap::new();
    for chunk in pages.chunks(256) {
        for r in par_map(chunk, threads, |&p| insp.page_images(p, None, &none)) {
            let r = r?;
            for pl in r.placements {
                let d = dpi.entry(pl.image.clone()).or_insert(0.0);
                *d = d.max(pl.dpi[0].max(pl.dpi[1]));
            }
            for i in r.images {
                infos.insert(i.id.clone(), i);
            }
        }
        bytes.release_all();
    }
    let target = |id: &str| -> Option<f32> {
        let i = infos.get(id)?;
        if i.inline || i.stencil || i.width.max(i.height) < 64 || i.bits_per_component.is_some_and(|b| b != 8) && !i.filters.iter().any(|f| f == "JPXDecode") {
            return None;
        }
        let d = *dpi.get(id)?;
        let lossy = i.filters.iter().any(|f| f == "DCTDecode" || f == "JPXDecode");
        if d > max_dpi * 1.1 || !lossy { Some(d) } else { None }
    };
    let wanted: HashSet<String> = infos.keys().filter(|id| target(id).is_some()).cloned().collect();
    if wanted.is_empty() {
        return Ok((0, 0));
    }
    // Pass 2: decode only those, a batch of pages at a time; JPEGs go to the spill file.
    let skip = Mutex::new(infos.keys().filter(|id| !wanted.contains(*id)).cloned().collect::<HashSet<_>>());
    // Images decoded from what may be an encrypted document: a new 0600 file under a random name.
    let (spill_path, spill) = reader_core::private::create_in(&std::env::temp_dir(), &format!("reader-images-{}-", std::process::id()), ".bin").map_err(io)?;
    let mut spill = std::io::BufWriter::new(spill);
    let _cleanup = Cleanup(spill_path.clone());
    let mut placed: Vec<(Ref, u32, u32, bool, u64, usize, i64)> = Vec::new();
    let mut off = 0u64;
    // Decoded pixels are big (a 300 dpi page is ~25 MB): at most 8 pages are decoded at once.
    let batch = if threads > 0 { threads.min(8) } else { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(8) };
    for chunk in pages.chunks(batch) {
        let decoded: Vec<(String, PixelData)> = par_map(chunk, batch, |&p| insp.page_images(p, Some(ExtractMode::Decoded), &skip).map(|r| r.pixels)).into_iter().collect::<Result<Vec<_>>>()?.into_iter().flatten().collect();
        // (image, width, height, gray, JPEG bytes)
        type Jpeg = (Ref, u32, u32, bool, Vec<u8>);
        let encoded: Vec<Option<Jpeg>> = par_map(&decoded, batch, |(id, px)| {
            let PixelData::Raw { width, height, channels, data } = px else { return None };
            let d = target(id)?;
            let k = if d > max_dpi { max_dpi / d } else { 1.0 };
            let (nw, nh) = (((*width as f32 * k).round() as u32).max(1), ((*height as f32 * k).round() as u32).max(1));
            let ch = *channels as usize;
            let gray = ch <= 2;
            let color: Vec<u8> = match ch {
                2 => data.as_chunks::<2>().0.iter().map(|c| c[0]).collect(),
                4 => data.as_chunks::<4>().0.iter().flat_map(|c| [c[0], c[1], c[2]]).collect(),
                _ => data.clone(),
            };
            let cc = if gray { 1 } else { 3 };
            let small = if (nw, nh) != (*width, *height) { downsample(&color, *width, *height, cc, nw, nh) } else { color };
            let mut jpeg = Vec::new();
            jpeg_encoder::Encoder::new(&mut jpeg, quality.clamp(1, 100)).encode(&small, nw.min(65535) as u16, nh.min(65535) as u16, if gray { jpeg_encoder::ColorType::Luma } else { jpeg_encoder::ColorType::Rgb }).ok()?;
            let (n, gn) = id.split_once(' ')?;
            Some((Ref { src: 0, num: n.parse().ok()?, gn: gn.parse().ok()? }, nw, nh, gray, jpeg))
        });
        // The image data just decoded was read through the map: give those pages back.
        bytes.release_all();
        for (r, w, h, gray, jpeg) in encoded.into_iter().flatten() {
            let old = match doc.get(r) {
                Some(Obj::Stream(s)) => doc.stream_raw(&s.data).map_or(0, |d| d.len()) as i64,
                _ => continue,
            };
            if (jpeg.len() as i64) < old * 9 / 10 {
                std::io::Write::write_all(&mut spill, &jpeg).map_err(io)?;
                placed.push((r, w, h, gray, off, jpeg.len(), old - jpeg.len() as i64));
                off += jpeg.len() as u64;
            }
        }
    }
    std::io::Write::flush(&mut spill).map_err(io)?;
    drop(spill);
    let bytes = Arc::new(Bytes::open(&spill_path)?);
    let saved = placed.iter().map(|p| p.6).sum();
    let list: Vec<ReplaceImage> = placed.iter().map(|&(image, width, height, gray, off, len, _)| ReplaceImage { image, width, height, gray, data: Data::Shared { bytes: bytes.clone(), off: off as usize, len } }).collect();
    let n = list.len();
    doc.apply(Op::ReplaceImages(list))?;
    Ok((n, saved))
}

/// Removes a temporary file when dropped (the spill file is mapped, so it goes after saving).
struct Cleanup(std::path::PathBuf);
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

