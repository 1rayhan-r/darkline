//! OCR words as text: what to recognise on a page, and how recognised words join the page's
//! own text so selection, copy and search treat them the same.
//!
//! The core decides *what* to OCR ([`plan`]) and *how the result merges*
//! ([`TextPage::with_ocr`]); recognition itself is a [`Recognizer`]. With the `ocr` feature,
//! [`OcrEngine`] is one, backed by the `reader-ocr` crate (Apple Vision on macOS and iOS,
//! PP-OCR elsewhere). [`crate::Document::recognize`] ties them together.

use crate::error::Result;
use crate::geom::{Point, Quad, Rect, Size};
use crate::render::{Bitmap, CancelToken};
use crate::text::{TextChar, TextLine, TextPage, TextSource, TextWord};

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct OcrWord {
    pub text: String,
    /// In page space; corners in reading order (top-left, top-right, bottom-right,
    /// bottom-left of the text as read), so rotated text keeps its direction.
    pub quad: Quad,
    /// 0..=1.
    pub confidence: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct OcrLine {
    pub words: Vec<OcrWord>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub rtl: bool,
    /// Ends in a hyphen that splits a word continued on the next line.
    #[cfg_attr(feature = "serde", serde(default))]
    pub hyphenated: bool,
    /// Lines of one block (a paragraph or label) share a number.
    #[cfg_attr(feature = "serde", serde(default))]
    pub block: u32,
}

impl OcrLine {
    pub fn text(&self) -> String {
        self.words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
    }
    pub fn bbox(&self) -> Rect {
        self.words.iter().fold(Rect::EMPTY, |r, w| r.union(&w.quad.bbox()))
    }
}

/// A part of a page that was (or should be) recognised.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct OcrRegion {
    /// In page space.
    pub rect: Rect,
    /// The whole page (a scan), rather than one image on it.
    pub whole_page: bool,
}

/// Recognised text of one page, in reading order, in page space.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct OcrPage {
    pub lines: Vec<OcrLine>,
    /// The engine that produced it (`"vision"`, `"paddle:…"`).
    #[cfg_attr(feature = "serde", serde(default))]
    pub engine: String,
    #[cfg_attr(feature = "serde", serde(default))]
    pub regions: Vec<OcrRegion>,
    /// Milliseconds spent rendering and recognising.
    #[cfg_attr(feature = "serde", serde(default))]
    pub ms: f32,
}

impl OcrPage {
    pub fn word_count(&self) -> usize {
        self.lines.iter().map(|l| l.words.len()).sum()
    }
}

/// Turns an image into words. The OCR crate implements it (see [`OcrEngine`]); the core only
/// calls it.
pub trait Recognizer: Send + Sync {
    /// `image` is RGBA; `image.page_to_pixel` maps page space to its pixels. Return the words
    /// in page space.
    fn recognize(&self, image: &Bitmap, cancel: &CancelToken) -> Result<OcrPage>;

    /// Everything about this recogniser that changes its output (engine, model and OS
    /// versions, options), for [`OcrCache`] keys. `None`: results are not cached.
    fn cache_id(&self) -> Option<String> {
        None
    }
}

/// The long side, in pixels, past which OCR renders are scaled down.
pub const OCR_MAX_SIDE: f32 = 6000.0;
/// A page is a scan when its images cover more than this share of it.
const SCAN_IMAGE_COVER: f32 = 0.5;
/// ...and its own text covers less than this share of the area its images cover: none at all,
/// or a stamp, a page number or a "Downloaded from" line over the picture of the page.
const SCAN_MAX_TEXT: f32 = 0.10;
/// A page with this many of its own characters beside its images (a caption, a heading, a
/// paragraph next to a screenshot) has a text layer.
const TEXT_BESIDE_IMAGES: usize = 20;
/// Glyphs drawn invisibly (render mode 3) over a page's images: this many or more is an OCR
/// layer a scanner or archive already added, which is used as it is.
const LAYER_MIN_GLYPHS: usize = 5;

/// What automatic OCR recognises on a page: the whole page when it needs it, nothing otherwise.
///
/// A page needs it when it is mostly image (images cover more than half of it), has no usable
/// text of its own (under 20 characters beside its images, and glyphs over them covering under
/// 10% of their area: none, or a stamp or page number on the picture) and no OCR layer already
/// (fewer than 5 invisible glyphs over its images).
/// Born-digital pages, with a text layer, are never recognised automatically, figures and
/// screenshots on them included; `OcrParams::force` recognises a whole page on request.
/// `invisible`: glyph boxes drawn in render mode 3.
pub fn plan(size: Size, text: &TextPage, images: &[Rect], invisible: &[Rect]) -> Vec<OcrRegion> {
    let page = Rect::new(0.0, 0.0, size.w, size.h);
    // Merge overlapping image placements (a picture drawn as strips, a mask under an image).
    let mut rects: Vec<Rect> = Vec::new();
    for r in images.iter().map(|r| r.intersect(&page)).filter(|r| !r.is_empty()) {
        let mut r = r;
        while let Some(i) = rects.iter().position(|o| o.intersects(&r.inflate(1.0, 1.0))) {
            r = r.union(&rects.remove(i));
        }
        rects.push(r);
    }
    let image_area: f32 = rects.iter().map(|r| r.area()).sum();
    if image_area <= SCAN_IMAGE_COVER * page.area().max(1.0) {
        return Vec::new();
    }
    // The page's own glyphs over its images (invisible ones count too: an OCR layer is text).
    let in_images = |g: &Rect| rects.iter().map(|r| g.intersect(r).area()).sum::<f32>();
    let own: f32 = text.chars.iter().filter(|c| !c.synthetic).map(|c| in_images(&c.quad.bbox())).sum();
    let beside = text.chars.iter().filter(|c| !c.synthetic && !c.c.is_whitespace() && !rects.iter().any(|r| r.contains(c.quad.bbox().center()))).count();
    let layered = invisible.iter().filter(|g| rects.iter().any(|r| r.contains(g.center()))).count() >= LAYER_MIN_GLYPHS;
    if layered || beside >= TEXT_BESIDE_IMAGES || own >= SCAN_MAX_TEXT * image_area {
        return Vec::new();
    }
    vec![OcrRegion { rect: page, whole_page: true }]
}

fn iou(a: &Rect, b: &Rect) -> f32 {
    let i = a.intersect(b).area();
    if i <= 0.0 { 0.0 } else { i / (a.area() + b.area() - i) }
}

/// Split a quad into `n` equal parts along its reading direction.
fn split(q: &Quad, n: usize) -> Vec<Quad> {
    let [tl, tr, br, bl] = q.points;
    let lerp = |a: Point, b: Point, t: f32| Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
    (0..n.max(1))
        .map(|i| {
            let (t0, t1) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
            Quad { points: [lerp(tl, tr, t0), lerp(tl, tr, t1), lerp(bl, br, t1), lerp(bl, br, t0)] }
        })
        .collect()
}

impl TextPage {
    /// Build a text layer from OCR lines alone.
    pub fn from_ocr(page: usize, size: Size, ocr: &OcrPage) -> TextPage {
        TextPage::empty(page, size).with_ocr(ocr)
    }

    /// This page's text with OCR words joined in:
    /// - OCR words that overlap the page's own words (IoU > 0.5) or whose middle falls on one
    ///   of its glyphs are dropped, so live text over an image isn't doubled;
    /// - each OCR block goes into reading order where it sits: before the first native line
    ///   that starts below its top and overlaps it horizontally (else the first line below it,
    ///   else the end).
    pub fn with_ocr(&self, ocr: &OcrPage) -> TextPage {
        let native_words: Vec<Rect> = self.words.iter().map(|w| w.bbox).collect();
        let glyphs: Vec<Rect> = self.chars.iter().filter(|c| !c.synthetic).map(|c| c.quad.bbox()).collect();
        let lines: Vec<OcrLine> = ocr
            .lines
            .iter()
            .map(|l| OcrLine {
                words: l
                    .words
                    .iter()
                    .filter(|w| !w.text.trim().is_empty())
                    .filter(|w| {
                        let b = w.quad.bbox();
                        let c = b.center();
                        !native_words.iter().any(|n| iou(n, &b) > 0.5) && !glyphs.iter().any(|g| g.contains(c))
                    })
                    .cloned()
                    .collect(),
                ..l.clone()
            })
            .filter(|l| !l.words.is_empty())
            .collect();
        if lines.is_empty() {
            return self.clone();
        }
        // Where each block goes: an index into the native lines (len = after the last).
        let mut blocks: Vec<(u32, Rect, usize)> = Vec::new();
        for l in &lines {
            match blocks.iter_mut().find(|(b, ..)| *b == l.block) {
                Some((_, r, _)) => *r = r.union(&l.bbox()),
                None => blocks.push((l.block, l.bbox(), 0)),
            }
        }
        for (_, r, at) in &mut blocks {
            // Prefer a line in the same column; else any line below; else the end.
            *at = self
                .lines
                .iter()
                .position(|n| n.bbox.y0 >= r.y0 - 1.0 && n.bbox.x0 < r.x1 && n.bbox.x1 > r.x0)
                .or_else(|| self.lines.iter().position(|n| n.bbox.y0 >= r.y0 - 1.0))
                .unwrap_or(self.lines.len());
        }
        let anchor = |l: &OcrLine| blocks.iter().find(|(b, ..)| *b == l.block).map_or(self.lines.len(), |b| b.2);
        let mut tp = TextPage::empty(self.page, self.size);
        tp.styles = self.styles.clone();
        for i in 0..=self.lines.len() {
            for l in lines.iter().filter(|l| anchor(l) == i) {
                tp.push_ocr_line(l);
            }
            if let Some(n) = self.lines.get(i) {
                tp.push_line_from(self, n);
            }
        }
        tp.source = if self.chars.is_empty() { TextSource::Ocr } else { TextSource::Mixed };
        tp
    }

    fn push_line_from(&mut self, src: &TextPage, line: &TextLine) {
        let (c0, w0) = (self.chars.len(), self.words.len());
        self.chars.extend_from_slice(&src.chars[line.chars.clone()]);
        let shift = c0 as isize - line.chars.start as isize;
        let at = |i: usize| (i as isize + shift) as usize;
        self.words.extend(src.words[line.words.clone()].iter().map(|w| TextWord { chars: at(w.chars.start)..at(w.chars.end), bbox: w.bbox }));
        self.lines.push(TextLine { chars: c0..self.chars.len(), words: w0..self.words.len(), ..line.clone() });
    }

    fn push_ocr_line(&mut self, l: &OcrLine) {
        let (c0, w0) = (self.chars.len(), self.words.len());
        let mut bbox = Rect::EMPTY;
        let mut prev: Option<&OcrWord> = None;
        for w in &l.words {
            let size = {
                let [tl, _, _, bl] = w.quad.points;
                ((tl.x - bl.x).powi(2) + (tl.y - bl.y).powi(2)).sqrt().max(1.0) / 1.1
            };
            if let Some(p) = prev {
                let [_, ptr, pbr, _] = p.quad.points;
                let [wtl, _, _, wbl] = w.quad.points;
                self.chars.push(TextChar { c: ' ', quad: Quad { points: [ptr, wtl, wbl, pbr] }, size, synthetic: true, style: 0 });
            }
            let chars: Vec<char> = w.text.chars().filter(|c| !c.is_whitespace()).collect();
            let start = self.chars.len();
            for (c, q) in chars.iter().zip(split(&w.quad, chars.len())) {
                self.chars.push(TextChar { c: *c, quad: q, size, synthetic: false, style: 0 });
            }
            let wb = w.quad.bbox();
            bbox = bbox.union(&wb);
            self.words.push(TextWord { chars: start..self.chars.len(), bbox: wb });
            prev = Some(w);
        }
        self.lines.push(TextLine { chars: c0..self.chars.len(), words: w0..self.words.len(), bbox, rtl: l.rtl, hyphenated: l.hyphenated, ocr: true });
    }
}

#[cfg(feature = "ocr")]
pub use cache::OcrCache;

/// What [`crate::Document::recognize_cached`] takes: [`OcrCache`] with the `ocr` feature
/// (without it there is nothing to cache and only `None` can be passed).
#[cfg(feature = "ocr")]
pub type OcrCacheRef = OcrCache;
#[cfg(not(feature = "ocr"))]
pub enum OcrCacheRef {}

#[cfg(feature = "ocr")]
mod cache {
    use super::OcrPage;
    use std::path::{Path, PathBuf};
    use std::time::SystemTime;

    const FORMAT: &str = "reader-ocr-cache/1";

    /// Recognised pages on disk, so a reopened scan isn't recognised again.
    ///
    /// One small file per page result, named by its key: a BLAKE3 hash of the file's bytes,
    /// the page, the render settings and the recogniser's [`super::Recognizer::cache_id`]
    /// (engine, model, OS and crate versions, options). Any change to the file, the engine or
    /// a version gives a new key, so a stale entry is never read; it ages out. Each entry
    /// carries its key and a checksum of its content: one that doesn't match, doesn't parse
    /// or can't be read is deleted and the page recognised again. Writes go to a temporary
    /// file renamed into place, and after each write the oldest entries (by last use) are
    /// removed until the folder is under its size bound. Call it from a worker thread.
    #[derive(Clone, Debug)]
    pub struct OcrCache {
        dir: PathBuf,
        max_bytes: u64,
    }

    impl OcrCache {
        /// The default bound: about 1,000 dense pages.
        pub const DEFAULT_MAX_BYTES: u64 = 128 << 20;

        pub fn new(dir: impl Into<PathBuf>, max_bytes: u64) -> Self {
            Self { dir: dir.into(), max_bytes }
        }

        pub fn dir(&self) -> &Path {
            &self.dir
        }

        /// The cache folder an app with this id uses, as `rune::dirs::AppDirs::cache` places
        /// it (so a CLI without Rune finds the app's cache): `~/Library/Caches/<id>` on macOS,
        /// `%LOCALAPPDATA%\<id>\Cache` on Windows, `$XDG_CACHE_HOME/<id>` (`~/.cache`)
        /// elsewhere, `<RUNE_DIRS_ROOT>/cache/<id>` when that is set; then `ocr` inside.
        pub fn default_dir(app_id: &str) -> Option<PathBuf> {
            let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
            if let Some(root) = var("RUNE_DIRS_ROOT") {
                return Some(root.join("cache").join(app_id).join("ocr"));
            }
            let home = var("HOME").or_else(|| var("USERPROFILE"));
            let base = if cfg!(target_os = "macos") || cfg!(target_os = "ios") {
                home?.join("Library/Caches").join(app_id)
            } else if cfg!(windows) {
                var("LOCALAPPDATA").or_else(|| home.map(|h| h.join("AppData").join("Local")))?.join(app_id).join("Cache")
            } else {
                var("XDG_CACHE_HOME").filter(|p| p.is_absolute()).or_else(|| home.map(|h| h.join(".cache")))?.join(app_id)
            };
            Some(base.join("ocr"))
        }

        /// The key of one page's result.
        pub(crate) fn key(file: &[u8; 32], page: usize, settings: &str, recognizer: &str) -> String {
            let mut h = blake3::Hasher::new();
            h.update(FORMAT.as_bytes());
            h.update(file);
            h.update(&(page as u64).to_le_bytes());
            h.update(settings.as_bytes());
            h.update(&[0]);
            h.update(recognizer.as_bytes());
            h.finalize().to_hex().to_string()
        }

        fn path(&self, key: &str) -> PathBuf {
            self.dir.join(format!("{key}.json"))
        }

        /// The stored result for `key`, if there is a sound one.
        pub fn get(&self, key: &str) -> Option<OcrPage> {
            let path = self.path(key);
            let bytes = std::fs::read(&path).ok()?;
            match Self::decode(key, &bytes) {
                Some(page) => {
                    // Last use, for eviction.
                    if let Ok(f) = std::fs::File::options().append(true).open(&path) {
                        let _ = f.set_modified(SystemTime::now());
                    }
                    Some(page)
                }
                None => {
                    let _ = std::fs::remove_file(&path);
                    None
                }
            }
        }

        fn decode(key: &str, bytes: &[u8]) -> Option<OcrPage> {
            let v: serde_json::Value = serde_json::from_slice(bytes).ok()?;
            if v["format"] != FORMAT || v["key"] != key {
                return None;
            }
            let page = v["page"].as_str()?;
            if v["sum"] != blake3::hash(page.as_bytes()).to_hex().as_str() {
                return None;
            }
            serde_json::from_str(page).ok()
        }

        /// Store a result. Failures are ignored: the cache only ever saves work.
        pub fn put(&self, key: &str, page: &OcrPage) {
            let Ok(json) = serde_json::to_string(page) else { return };
            let entry = serde_json::json!({ "format": FORMAT, "key": key, "sum": blake3::hash(json.as_bytes()).to_hex().as_str(), "page": json });
            let path = self.path(key);
            let tmp = self.dir.join(format!("{key}.{}.tmp", std::process::id()));
            let ok = std::fs::create_dir_all(&self.dir).is_ok()
                && std::fs::write(&tmp, entry.to_string()).is_ok()
                && std::fs::rename(&tmp, &path).is_ok();
            if !ok {
                let _ = std::fs::remove_file(&tmp);
                return;
            }
            self.evict();
        }

        /// Remove the least recently used entries until the folder is under 80% of the bound,
        /// once it is over the bound.
        fn evict(&self) {
            let Ok(rd) = std::fs::read_dir(&self.dir) else { return };
            let mut files: Vec<(SystemTime, u64, PathBuf)> = rd
                .flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
                .filter_map(|e| {
                    let m = e.metadata().ok()?;
                    Some((m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len(), e.path()))
                })
                .collect();
            let mut total: u64 = files.iter().map(|f| f.1).sum();
            if total <= self.max_bytes {
                return;
            }
            files.sort();
            for (_, len, p) in files {
                if total <= self.max_bytes / 5 * 4 {
                    break;
                }
                if std::fs::remove_file(&p).is_ok() {
                    total -= len;
                }
            }
        }
    }
}

#[cfg(feature = "ocr")]
pub use engine::OcrEngine;

#[cfg(feature = "ocr")]
mod engine {
    use super::{OcrLine, OcrPage, OcrWord, Recognizer};
    use crate::error::{Error, ErrorKind, Result};
    use crate::geom::{Point, Quad};
    use crate::render::{Bitmap, CancelToken};
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// The `reader-ocr` crate as a [`Recognizer`]: Apple Vision on macOS and iOS, PP-OCR
    /// elsewhere (and as Apple's fallback when its models are installed).
    #[derive(Clone)]
    pub struct OcrEngine {
        ocr: reader_ocr::Ocr,
        options: reader_ocr::OcrOptions,
    }

    impl OcrEngine {
        /// The platform's default engines; `models_dir` holds PP-OCR models (default
        /// `$READER_OCR_MODELS` or `~/.cache/reader-ocr/models`). `languages` are BCP-47 tags
        /// (empty: automatic); `fast` trades accuracy for speed.
        pub fn platform_default(models_dir: Option<&Path>, languages: Vec<String>, fast: bool) -> Result<Self> {
            let ocr = reader_ocr::Ocr::platform_default(models_dir).map_err(|e| Error::new(ErrorKind::Unsupported, e.to_string()))?;
            let options = reader_ocr::OcrOptions {
                languages,
                quality: if fast { reader_ocr::Quality::Fast } else { reader_ocr::Quality::Accurate },
                ..Default::default()
            };
            Ok(Self { ocr, options })
        }

        /// Use this engine (`"vision"`, `"paddle"`) instead of the platform default.
        pub fn with_engine(mut self, id: Option<String>) -> Self {
            self.options.engine = id;
            self
        }

        /// The engine a recognition would use.
        pub fn engine_name(&self) -> String {
            self.ocr.pick(&self.options).map(|e| e.id().to_string()).unwrap_or_default()
        }
    }

    impl Recognizer for OcrEngine {
        fn recognize(&self, image: &Bitmap, cancel: &CancelToken) -> Result<OcrPage> {
            let img = reader_ocr::ImageRef::new(&image.data, image.width, image.height, image.width as usize * 4)
                .map_err(|e| Error::new(ErrorKind::InvalidArgument, e.to_string()))?;
            let inv = image.page_to_pixel.invert().ok_or_else(|| Error::new(ErrorKind::InvalidArgument, "singular page transform"))?;
            let t = reader_ocr::Affine { a: inv.a, b: inv.b, c: inv.c, d: inv.d, e: inv.e, f: inv.f };
            let req = reader_ocr::OcrRequest::new(img).with_transform(t).with_options(self.options.clone());
            // Bridge our cancel flag to the OCR crate's token.
            let token = reader_ocr::CancelToken::new();
            let done = Arc::new(AtomicBool::new(false));
            let watcher = {
                let (token, done, cancel) = (token.clone(), done.clone(), cancel.clone());
                std::thread::spawn(move || {
                    while !done.load(Ordering::Acquire) {
                        if cancel.is_cancelled() {
                            token.cancel();
                            return;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(15));
                    }
                })
            };
            let layer = self.ocr.recognize_cancellable(&req, &token);
            done.store(true, Ordering::Release);
            let _ = watcher.join();
            let layer = layer.map_err(|e| match e {
                reader_ocr::OcrError::Cancelled => Error::cancelled(),
                e => Error::new(ErrorKind::Unsupported, format!("OCR failed: {e}")),
            })?;
            let quad = |q: &reader_ocr::Quad| Quad { points: q.0.map(|p| Point::new(p.x, p.y)) };
            let mut lines = Vec::new();
            for (bi, block) in layer.blocks.iter().enumerate() {
                for l in &block.lines {
                    lines.push(OcrLine {
                        words: l.words.iter().map(|w| OcrWord { text: w.text.clone(), quad: quad(&w.quad), confidence: w.confidence }).collect(),
                        rtl: matches!(l.direction, reader_ocr::Direction::Rtl),
                        hyphenated: l.hyphenated,
                        block: bi as u32,
                    });
                }
            }
            Ok(OcrPage { lines, engine: layer.engine.clone(), regions: Vec::new(), ms: 0.0 })
        }

        fn cache_id(&self) -> Option<String> {
            self.ocr.fingerprint(&self.options).ok()
        }
    }
}

#[cfg(test)]
mod plan_tests {
    use super::*;
    use crate::text::TextChar;

    fn page_with(chars: &[(char, Rect)]) -> TextPage {
        let mut tp = TextPage::empty(0, Size::new(600.0, 800.0));
        for (c, r) in chars {
            tp.chars.push(TextChar { c: *c, quad: Quad::from_rect(*r), size: 10.0, synthetic: false, style: 0 });
        }
        tp
    }
    const SIZE: Size = Size { w: 600.0, h: 800.0 };
    fn line(y: f32, n: usize) -> Vec<(char, Rect)> {
        (0..n).map(|i| ('x', Rect::new(50.0 + 6.0 * i as f32, y, 56.0 + 6.0 * i as f32, y + 10.0))).collect()
    }

    #[test]
    fn scans_are_recognised() {
        let full = [Rect::new(0.0, 0.0, 600.0, 800.0)];
        assert_eq!(plan(SIZE, &page_with(&[]), &full, &[]).len(), 1);
        // A page number or a stamp on the picture of the page doesn't make it text.
        let stamp = line(780.0, 60);
        assert_eq!(plan(SIZE, &page_with(&stamp), &full, &[]).len(), 1);
        // Image strips that together cover the page.
        let strips: Vec<Rect> = (0..8).map(|i| Rect::new(0.0, 100.0 * i as f32, 600.0, 100.0 * (i + 1) as f32)).collect();
        assert_eq!(plan(SIZE, &page_with(&[]), &strips, &[]).len(), 1);
    }

    #[test]
    fn born_digital_pages_are_not() {
        // Text only; text with a figure; a screenshot taking most of the page with a caption.
        assert!(plan(SIZE, &page_with(&line(100.0, 80)), &[], &[]).is_empty());
        assert!(plan(SIZE, &page_with(&line(100.0, 80)), &[Rect::new(50.0, 200.0, 550.0, 500.0)], &[]).is_empty());
        let shot = [Rect::new(20.0, 60.0, 580.0, 700.0)];
        assert!(plan(SIZE, &page_with(&line(720.0, 30)), &shot, &[]).is_empty());
        // A scan with an OCR layer (invisible glyphs) already.
        let full = [Rect::new(0.0, 0.0, 600.0, 800.0)];
        let layer: Vec<Rect> = line(100.0, 10).iter().map(|c| c.1).collect();
        assert!(plan(SIZE, &page_with(&[]), &full, &layer).is_empty());
        // A full-page picture under a page of live text.
        let text: Vec<(char, Rect)> = (0..60).flat_map(|k| line(20.0 + 12.0 * k as f32, 80)).collect();
        assert!(plan(SIZE, &page_with(&text), &full, &[]).is_empty());
    }
}
