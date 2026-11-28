//! Figures' images saved as files beside the output (\`<name>_images/p003-1.png\`), through
//! \`reader-ops\`' image extraction: JPEG and JPEG 2000 as stored, anything else as PNG.

use crate::ImageWriter;
use reader_core::Rect;
use reader_ops::inspect::{ExtractMode, Inspector, PixelData};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;

/// Images smaller than this on their longer side are icons and rules, not figures.
const MIN_PIXELS: u32 = 32;

pub struct ImageFiles<'a> {
    insp: &'a Inspector,
    /// Where the files go.
    dir: PathBuf,
    /// How the output refers to \`dir\` (relative to the output's folder).
    href: String,
    already: Mutex<HashSet<String>>,
    /// Each image saved once, by id, even when drawn on many pages.
    saved: Mutex<HashMap<String, String>>,
    errors: Mutex<Vec<String>>,
}

impl<'a> ImageFiles<'a> {
    /// Save into \`dir\` (made when the first image is saved); the output refers to it as \`href\`.
    pub fn new(insp: &'a Inspector, dir: impl Into<PathBuf>, href: impl Into<String>) -> Self {
        Self { insp, dir: dir.into(), href: href.into(), already: Mutex::new(HashSet::new()), saved: Mutex::new(HashMap::new()), errors: Mutex::new(Vec::new()) }
    }

    /// Files that couldn't be written.
    pub fn errors(&self) -> Vec<String> {
        self.errors.lock().unwrap().clone()
    }
}

fn png(w: u32, h: u32, channels: u8, data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(match channels {
        1 => png::ColorType::Grayscale,
        2 => png::ColorType::GrayscaleAlpha,
        3 => png::ColorType::Rgb,
        _ => png::ColorType::Rgba,
    });
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::Fast);
    let mut wr = e.write_header().map_err(|e| e.to_string())?;
    wr.write_image_data(data).map_err(|e| e.to_string())?;
    wr.finish().map_err(|e| e.to_string())?;
    Ok(out)
}

impl ImageWriter for ImageFiles<'_> {
    fn page_images(&self, page: usize) -> Vec<(Rect, String)> {
        let Ok(mut r) = self.insp.page_images(page, Some(ExtractMode::Original), &self.already) else { return Vec::new() };
        let big: HashSet<String> = r.images.iter().filter(|i| i.width.max(i.height) >= MIN_PIXELS).map(|i| i.id.clone()).collect();
        for (k, (id, px)) in std::mem::take(&mut r.pixels).into_iter().enumerate() {
            if !big.contains(&id) {
                continue;
            }
            let (ext, bytes) = match px {
                PixelData::Encoded { bytes, ext } => (ext, Ok(bytes)),
                PixelData::Raw { width, height, channels, data } => ("png", png(width, height, channels, &data)),
            };
            let name = format!("p{:03}-{}.{ext}", page + 1, k + 1);
            let written = bytes.and_then(|b| std::fs::create_dir_all(&self.dir).and_then(|_| std::fs::write(self.dir.join(&name), b)).map_err(|e| e.to_string()));
            match written {
                Ok(()) => {
                    self.saved.lock().unwrap().insert(id, format!("{}/{name}", self.href.trim_end_matches('/')));
                }
                Err(e) => self.errors.lock().unwrap().push(format!("{}: {e}", self.dir.join(&name).display())),
            }
        }
        let saved = self.saved.lock().unwrap();
        r.placements
            .iter()
            .filter_map(|p| {
                let [x0, y0, x1, y1] = p.bbox;
                saved.get(&p.image).map(|path| (Rect::new(x0, y0, x1, y1), path.clone()))
            })
            .collect()
    }
}
