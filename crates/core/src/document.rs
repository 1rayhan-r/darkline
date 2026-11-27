//! An open document: the engine plus lazily built, bounded text and analysis caches.

use crate::backend::{Backend, DocInfo, PageContent};
use crate::error::{Error, ErrorKind, Result};
use crate::geom::{Rect, Size};
use crate::hayro::{Bytes, HayroBackend};
use crate::ocr::OcrPage;
use crate::outline::OutlineItem;
use crate::render::{Bitmap, CancelToken, RenderRequest};
use crate::search::{SearchHit, SearchOptions};
use crate::selection::Selection;
use crate::text::TextPage;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Text pages kept in memory per document; older ones are rebuilt on demand.
const TEXT_CACHE_PAGES: usize = 48;

/// What a page is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum PageKind {
    /// Has text (visible or an invisible OCR layer).
    Text,
    /// No text and mostly covered by images: a scan. OCR it to select text.
    ImageOnly,
    /// No text, drawn with vector paths (or small images).
    Graphics,
    /// Draws nothing.
    Empty,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct PageAnalysis {
    pub kind: PageKind,
    pub chars: usize,
    pub images: usize,
    /// Fraction of the page area covered by images (0..=1, overlaps counted once per image).
    pub image_coverage: f32,
    pub paths: usize,
    /// The page's text includes OCR words.
    pub ocr: bool,
}

fn analyze(size: Size, c: &PageContent) -> PageAnalysis {
    let chars = c.glyphs.iter().filter(|g| !g.text.trim().is_empty()).count();
    let page = Rect::new(0.0, 0.0, size.w, size.h);
    let covered: f32 = c.images.iter().map(|q| q.bbox().intersect(&page).area()).sum();
    let image_coverage = if page.area() > 0.0 { (covered / page.area()).clamp(0.0, 1.0) } else { 0.0 };
    let kind = if chars > 0 {
        PageKind::Text
    } else if image_coverage > 0.5 {
        PageKind::ImageOnly
    } else if c.paths > 0 || !c.images.is_empty() {
        PageKind::Graphics
    } else {
        PageKind::Empty
    };
    PageAnalysis { kind, chars, images: c.images.len(), image_coverage, paths: c.paths, ocr: false }
}

struct TextCache {
    pages: HashMap<usize, (Arc<TextPage>, u64)>,
    tick: u64,
}

struct Inner {
    backend: Box<dyn Backend>,
    path: Option<PathBuf>,
    id: u64,
    text: Mutex<TextCache>,
    analysis: Mutex<HashMap<usize, PageAnalysis>>,
    ocr: Mutex<HashMap<usize, Arc<OcrPage>>>,
}

/// An open PDF. Cheap to clone and safe to share across threads.
#[derive(Clone)]
pub struct Document {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Document {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Document({}, {} pages)", self.inner.id, self.page_count())
    }
}

impl Document {
    /// Open a file. Parses only the cross-reference table and page tree; pages, text and
    /// pixels come later, on demand.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_with_password(path, None)
    }

    pub fn open_with_password(path: impl AsRef<Path>, password: Option<&str>) -> Result<Self> {
        let path = path.as_ref();
        let file = std::fs::File::open(path).map_err(|e| Error::new(ErrorKind::Io, format!("{}: {e}", path.display())))?;
        // Memory-map so a 500 MB scan opens without reading it; fall back to reading.
        // SAFETY: the map is read-only; a file truncated by another process while open can
        // fault, the same trade every mmap-based reader makes.
        #[allow(unsafe_code)]
        let bytes = match unsafe { memmap2::Mmap::map(&file) } {
            Ok(m) => Bytes::Mapped(m),
            Err(_) => Bytes::Owned(std::fs::read(path)?),
        };
        let mut doc = Self::from_backend(Box::new(HayroBackend::open(bytes, password)?));
        Arc::get_mut(&mut doc.inner).expect("fresh").path = Some(path.to_path_buf());
        Ok(doc)
    }

    /// Open from bytes (stdin, network).
    pub fn from_bytes(bytes: Vec<u8>, password: Option<&str>) -> Result<Self> {
        Ok(Self::from_backend(Box::new(HayroBackend::open(Bytes::Owned(bytes), password)?)))
    }

    /// Wrap any backend.
    pub fn from_backend(backend: Box<dyn Backend>) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Document {
            inner: Arc::new(Inner {
                backend,
                path: None,
                id: NEXT.fetch_add(1, Ordering::Relaxed),
                text: Mutex::new(TextCache { pages: HashMap::new(), tick: 0 }),
                analysis: Mutex::new(HashMap::new()),
                ocr: Mutex::new(HashMap::new()),
            }),
        }
    }

    /// A process-unique id, for cache keys.
    pub fn id(&self) -> u64 {
        self.inner.id
    }
    pub fn path(&self) -> Option<&Path> {
        self.inner.path.as_deref()
    }
    pub fn engine(&self) -> &'static str {
        self.inner.backend.name()
    }
    pub fn page_count(&self) -> usize {
        self.inner.backend.page_count()
    }
    pub fn page_size(&self, page: usize) -> Result<Size> {
        self.inner.backend.page_size(page)
    }
    pub fn page_sizes(&self) -> Vec<Size> {
        (0..self.page_count()).map(|i| self.page_size(i).unwrap_or_default()).collect()
    }
    pub fn info(&self) -> DocInfo {
        self.inner.backend.info()
    }
    pub fn outline(&self) -> Vec<OutlineItem> {
        self.inner.backend.outline()
    }

    /// Rasterise a page region. Call from any thread.
    pub fn render(&self, req: &RenderRequest, cancel: &CancelToken) -> Result<Bitmap> {
        self.inner.backend.rasterizer().render(req, cancel)
    }

    fn build(&self, page: usize) -> Result<(TextPage, PageAnalysis)> {
        let size = self.page_size(page)?;
        let content = self.inner.backend.content(page)?;
        let mut analysis = analyze(size, &content);
        let mut tp = TextPage::from_glyphs(page, size, &content.glyphs);
        if let Some(ocr) = self.inner.ocr.lock().unwrap().get(&page).cloned() {
            tp = tp.with_ocr(&ocr);
            analysis.ocr = true;
        }
        Ok((tp, analysis))
    }

    /// The page's text layer (PDF text, plus OCR words once [`Document::set_ocr`] gave them).
    pub fn text_page(&self, page: usize) -> Result<Arc<TextPage>> {
        {
            let mut c = self.inner.text.lock().unwrap();
            c.tick += 1;
            let tick = c.tick;
            if let Some((tp, t)) = c.pages.get_mut(&page) {
                *t = tick;
                return Ok(tp.clone());
            }
        }
        let (tp, analysis) = self.build(page)?;
        let tp = Arc::new(tp);
        self.inner.analysis.lock().unwrap().insert(page, analysis);
        let mut c = self.inner.text.lock().unwrap();
        let tick = c.tick;
        c.pages.insert(page, (tp.clone(), tick));
        if c.pages.len() > TEXT_CACHE_PAGES
            && let Some(old) = c.pages.iter().min_by_key(|(_, (_, t))| *t).map(|(k, _)| *k)
        {
            c.pages.remove(&old);
        }
        Ok(tp)
    }

    /// What the page is made of (text, scan, graphics). Interprets the page once.
    pub fn analyze(&self, page: usize) -> Result<PageAnalysis> {
        if let Some(a) = self.inner.analysis.lock().unwrap().get(&page) {
            return Ok(*a);
        }
        self.text_page(page)?;
        Ok(self.inner.analysis.lock().unwrap()[&page])
    }

    /// The page's analysis if it has been computed (never interprets the page).
    pub fn cached_analysis(&self, page: usize) -> Option<PageAnalysis> {
        self.inner.analysis.lock().unwrap().get(&page).copied()
    }

    /// The OCR hook: words recognised on `page`, in page space, become part of its text
    /// layer (whole page if it has no text, else only where it has none).
    pub fn set_ocr(&self, page: usize, ocr: OcrPage) -> Result<()> {
        self.page_size(page)?;
        self.inner.ocr.lock().unwrap().insert(page, Arc::new(ocr));
        self.inner.text.lock().unwrap().pages.remove(&page);
        self.inner.analysis.lock().unwrap().remove(&page);
        Ok(())
    }

    /// Render `page` at `dpi` (capped at [`crate::ocr::OCR_MAX_SIDE`] pixels), recognise it,
    /// and add the words to its text layer. Returns how many words were found.
    pub fn recognize(&self, page: usize, dpi: f32, r: &dyn crate::ocr::Recognizer, cancel: &CancelToken) -> Result<usize> {
        let size = self.page_size(page)?;
        let scale = (dpi / 72.0).min(crate::ocr::OCR_MAX_SIDE / size.w.max(size.h).max(1.0));
        let image = self.render(&RenderRequest { annotations: false, ..RenderRequest::page(page, scale) }, cancel)?;
        let ocr = r.recognize(&image, cancel)?;
        let words = ocr.lines.iter().map(|l| l.words.len()).sum();
        self.set_ocr(page, ocr)?;
        Ok(words)
    }

    /// Search `pages` in order, calling `on_hit` per page with its hits; stops early when
    /// `cancel` is set or `on_hit` returns false.
    pub fn search(
        &self,
        query: &str,
        opts: SearchOptions,
        pages: impl IntoIterator<Item = usize>,
        cancel: &CancelToken,
        mut on_hit: impl FnMut(usize, Vec<SearchHit>) -> bool,
    ) -> Result<()> {
        for p in pages {
            if cancel.is_cancelled() {
                return Err(Error::cancelled());
            }
            let cached = self.inner.text.lock().unwrap().pages.get(&p).map(|(t, _)| t.clone());
            // Don't flood the text cache with every page of a long search.
            let tp = match cached {
                Some(t) => t,
                None => Arc::new(self.build(p)?.0),
            };
            if !on_hit(p, tp.find(query, opts)) {
                break;
            }
        }
        Ok(())
    }

    /// The text a selection covers, pages joined by a newline.
    pub fn selection_text(&self, sel: &Selection) -> Result<String> {
        let (a, b) = sel.range();
        let mut out = String::new();
        for p in a.page..=b.page.min(self.page_count().saturating_sub(1)) {
            let tp = self.text_page(p)?;
            if let Some(r) = sel.page_range(p, tp.chars.len()) {
                let s = tp.text_range(r);
                if !s.is_empty() {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(&s);
                }
            }
        }
        Ok(out)
    }
}
