//! The hayro backend: a pure-Rust PDF parser, interpreter and CPU rasteriser.
//!
//! Why hayro and the numbers behind it are in `docs/decisions.md`.

mod outline;
pub(crate) mod raster;
mod render;
mod strings;
mod text;

use crate::backend::{Backend, DocInfo, PageContent, Rasterizer};
use crate::error::{Error, ErrorKind, Result};
use crate::geom::Size;
use crate::outline::OutlineItem;
use crate::render::{Bitmap, CancelToken, RenderRequest};
use hayro_interpret::InterpreterSettings;
use hayro_interpret::hayro_syntax::{DecryptionError, LoadPdfError, Pdf, PdfData};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// The bytes of an open file: memory-mapped when the platform allows, else read.
pub(crate) enum Bytes {
    Mapped(memmap2::Mmap),
    Owned(Vec<u8>),
}

impl AsRef<[u8]> for Bytes {
    fn as_ref(&self) -> &[u8] {
        match self {
            Bytes::Mapped(m) => m,
            Bytes::Owned(v) => v,
        }
    }
}

pub struct HayroBackend {
    pub(crate) id: u64,
    pub(crate) pdf: Arc<Pdf>,
    pub(crate) settings: InterpreterSettings,
    sizes: Vec<Size>,
}

impl HayroBackend {
    pub(crate) fn open(bytes: Bytes, password: Option<&str>) -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let data: PdfData = Arc::new(bytes).into();
        let pdf = Pdf::new_with_password(data, password.unwrap_or("")).map_err(|e| match e {
            LoadPdfError::Decryption(DecryptionError::PasswordProtected) => {
                Error::new(ErrorKind::Encrypted, "the document is password-protected")
            }
            LoadPdfError::Decryption(e) => Error::new(ErrorKind::Encrypted, format!("cannot decrypt the document: {e:?}")),
            LoadPdfError::Invalid => Error::new(ErrorKind::InvalidPdf, "not a PDF the engine can read"),
        })?;
        let sizes = pdf
            .pages()
            .iter()
            .map(|p| {
                let (w, h) = p.render_dimensions();
                Size::new(w, h)
            })
            .collect::<Vec<_>>();
        if sizes.is_empty() {
            return Err(Error::new(ErrorKind::InvalidPdf, "the document has no pages the engine can read"));
        }
        Ok(Self { id: NEXT.fetch_add(1, Ordering::Relaxed), pdf: Arc::new(pdf), settings: InterpreterSettings::default(), sizes })
    }

    fn check(&self, page: usize) -> Result<()> {
        if page < self.sizes.len() { Ok(()) } else { Err(Error::page(page, self.sizes.len())) }
    }
}

/// Whether the trailer names an encryption dictionary (the engine keeps the trailer private, so
/// look at the file's tail, where trailers and xref streams live).
fn has_encrypt_key(data: &[u8]) -> bool {
    let tail = &data[data.len().saturating_sub(64 * 1024)..];
    tail.windows(8).any(|w| w == b"/Encrypt")
}

impl Drop for HayroBackend {
    fn drop(&mut self) {
        raster::forget_lists(self.id);
    }
}

impl Backend for HayroBackend {
    fn name(&self) -> &'static str {
        "hayro"
    }

    fn page_count(&self) -> usize {
        self.sizes.len()
    }

    fn page_size(&self, page: usize) -> Result<Size> {
        self.check(page)?;
        Ok(self.sizes[page])
    }

    fn info(&self) -> DocInfo {
        let m = self.pdf.metadata();
        let s = |v: &Option<Box<[u8]>>| v.as_deref().map(strings::decode_text_string).filter(|s| !s.is_empty());
        let date = |d: &Option<hayro_interpret::hayro_syntax::object::DateTime>| d.as_ref().map(strings::format_date);
        DocInfo {
            title: s(&m.title),
            author: s(&m.author),
            subject: s(&m.subject),
            keywords: s(&m.keywords),
            creator: s(&m.creator),
            producer: s(&m.producer),
            creation_date: date(&m.creation_date),
            modification_date: date(&m.modification_date),
            pdf_version: strings::version(self.pdf.version()),
            encrypted: has_encrypt_key(self.pdf.data().as_ref()),
        }
    }

    fn outline(&self) -> Vec<OutlineItem> {
        outline::read(&self.pdf)
    }

    fn content(&self, page: usize) -> Result<PageContent> {
        self.check(page)?;
        Ok(text::content(self, page))
    }

    fn rasterizer(&self) -> &dyn Rasterizer {
        self
    }
}

impl Rasterizer for HayroBackend {
    fn render(&self, req: &RenderRequest, cancel: &CancelToken) -> Result<Bitmap> {
        self.check(req.page)?;
        if !(req.scale.is_finite() && req.scale > 0.0 && req.scale <= 64.0) {
            return Err(Error::new(ErrorKind::InvalidArgument, format!("scale {} is outside 0..64", req.scale)));
        }
        raster::render(self, req, cancel)
    }
}
