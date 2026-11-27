//! The hook where OCR results become selectable text.
//!
//! The OCR crate turns a page image into words with quads; the app (or the CLI) renders the
//! image with [`crate::Document::render`], whose [`crate::Bitmap::page_to_pixel`] says how
//! pixels map back to page space, runs OCR, and hands the words to
//! [`crate::Document::set_ocr`] in page space. From then on the words take part in
//! selection, copy and search like PDF text. The core never runs OCR itself.

use crate::error::Result;
use crate::geom::{Quad, Rect};
use crate::render::{Bitmap, CancelToken};
use crate::text::{TextPage, TextSource};

/// Turns a page image into words. The OCR crate implements it; the core only calls it.
pub trait Recognizer: Send + Sync {
    /// `image` is RGBA; `image.page_to_pixel` maps page space to its pixels. Return the
    /// words in page space (apply the inverse of `page_to_pixel` to pixel quads).
    fn recognize(&self, image: &Bitmap, cancel: &CancelToken) -> Result<OcrPage>;
}

/// The long side, in pixels, past which OCR renders are scaled down.
pub const OCR_MAX_SIDE: f32 = 6000.0;

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct OcrWord {
    pub text: String,
    /// In page space.
    pub quad: Quad,
    /// 0..=1.
    pub confidence: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct OcrLine {
    pub words: Vec<OcrWord>,
}

/// Recognised text of one page (or of image regions on it), in reading order.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct OcrPage {
    pub lines: Vec<OcrLine>,
}

impl TextPage {
    /// Build a text layer from OCR lines.
    pub fn from_ocr(page: usize, size: crate::geom::Size, ocr: &OcrPage) -> TextPage {
        let glyphs = ocr_glyphs(ocr, None);
        let mut tp = TextPage::from_glyphs(page, size, &glyphs);
        tp.source = TextSource::Ocr;
        tp
    }

    /// Add OCR lines that don't overlap this page's own text (image regions in a mixed page).
    pub fn with_ocr(&self, ocr: &OcrPage) -> TextPage {
        if self.chars.is_empty() {
            return TextPage::from_ocr(self.page, self.size, ocr);
        }
        let taken: Vec<Rect> = self.lines.iter().map(|l| l.bbox).collect();
        let extra = ocr_glyphs(ocr, Some(&taken));
        if extra.is_empty() {
            return self.clone();
        }
        let more = TextPage::from_glyphs(self.page, self.size, &extra);
        let mut tp = self.clone();
        let (c0, w0) = (tp.chars.len(), tp.words.len());
        tp.chars.extend(more.chars);
        tp.words.extend(more.words.into_iter().map(|mut w| {
            w.chars = w.chars.start + c0..w.chars.end + c0;
            w
        }));
        tp.lines.extend(more.lines.into_iter().map(|mut l| {
            l.chars = l.chars.start + c0..l.chars.end + c0;
            l.words = l.words.start + w0..l.words.end + w0;
            l
        }));
        tp.source = TextSource::Mixed;
        tp
    }
}

/// OCR words as glyph runs: one glyph per word, a space glyph between words.
fn ocr_glyphs(ocr: &OcrPage, skip_overlapping: Option<&[Rect]>) -> Vec<crate::backend::RawGlyph> {
    let mut out = Vec::new();
    for line in &ocr.lines {
        let words: Vec<&OcrWord> = line
            .words
            .iter()
            .filter(|w| !w.text.trim().is_empty())
            .filter(|w| skip_overlapping.is_none_or(|taken| !taken.iter().any(|t| t.intersects(&w.quad.bbox().inflate(-0.5, -0.5)))))
            .collect();
        for (i, w) in words.iter().enumerate() {
            let size = w.quad.bbox().height().max(1.0) / 1.1;
            if i > 0 {
                out.push(crate::backend::RawGlyph { text: " ".into(), quad: w.quad, size, invisible: true });
            }
            out.push(crate::backend::RawGlyph { text: w.text.clone(), quad: w.quad, size, invisible: true });
        }
    }
    out
}
