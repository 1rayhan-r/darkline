//! One small C interface over reader-core for the mobile apps: open, page sizes, tiles rendered
//! into the caller's buffer, thumbnails, a page's text with its glyph boxes, search, outline,
//! links. Coarse calls (a whole page's text, all the hits in a range of pages), so the crossing
//! costs nothing next to the work; opaque handles, plain `#[repr(C)]` records, explicit frees,
//! a status code and a message per failure, and no panic across the boundary. The header
//! (`include/reader.h`, cbindgen) carries the thread and memory rules.
//!
//! Records hold no pointers: strings are offsets into one byte buffer per result, so Swift reads
//! them in place and Kotlin reads the same bytes from a direct `ByteBuffer` (`jni.rs`).

#![allow(clippy::missing_safety_doc)]

#[cfg(feature = "jni")]
mod jni;

use reader_core::{CancelToken, Document, ErrorKind, OutlineItem, PixelRect, Query, RenderRequest, SearchOptions};
use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_int};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

/// The interface's version: bumped when a call or a record changes, so an app can check the
/// library it loaded is the one it was built against.
pub const READER_ABI_VERSION: u32 = 1;

/// Don't draw annotation appearances (form fields, stamps): a render flag.
pub const READER_RENDER_NO_ANNOTATIONS: u32 = 1;
/// The render stopped at its budget (a hostile or absurdly heavy page) and shows what was drawn
/// until then: a flag a render reports.
pub const READER_RENDERED_TRUNCATED: u32 = 1;

/// Search flags.
pub const READER_SEARCH_CASE_SENSITIVE: u32 = 1;
pub const READER_SEARCH_WHOLE_WORD: u32 = 2;
/// "cafe" finds "café".
pub const READER_SEARCH_IGNORE_DIACRITICS: u32 = 4;
/// The query is a regular expression (Rust's `regex` syntax).
pub const READER_SEARCH_REGEX: u32 = 8;

/// What a call did.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReaderStatus {
    Ok = 0,
    /// A null pointer, a buffer too small for what was asked, a scale or size out of range, a bad
    /// regular expression.
    InvalidArgument = 1,
    /// Reading the file failed.
    Io = 2,
    /// Not a PDF the engine can read.
    InvalidPdf = 3,
    /// The password is missing or wrong.
    Encrypted = 4,
    PageOutOfRange = 5,
    Cancelled = 6,
    RenderFailed = 7,
    Unsupported = 8,
    /// A bug: a panic caught at the boundary (the message says where).
    Internal = 9,
}

/// An open document. Opaque.
pub struct ReaderDocument {
    doc: Document,
}

/// A flag to stop renders and searches the caller no longer needs. Opaque.
pub struct ReaderCancel {
    token: CancelToken,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReaderSize {
    pub width: f32,
    pub height: f32,
}

/// `x0, y0` top-left, `x1, y1` bottom-right, page space.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReaderRect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

/// A character of a page's text and its glyph box: `quad` is four corners in page space, x then y
/// each, from the glyph's top-left clockwise (top-right, bottom-right, bottom-left), so a turned
/// or skewed glyph is boxed exactly. Characters are in reading order; selection works on their
/// indices.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReaderChar {
    /// A Unicode scalar value.
    pub codepoint: u32,
    /// The line it's on (an index into the lines).
    pub line: u32,
    pub quad: [f32; 8],
}

/// A run of characters (a line or a word): `first` and `count` index the characters.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReaderSpan {
    pub first: u32,
    pub count: u32,
    pub bbox: ReaderRect,
    /// Lines: 1 for right-to-left. Words: 0.
    pub rtl: u32,
}

/// A search hit: characters `start..end` of page `page`'s text, highlighted by `rect_count`
/// rectangles from `first_rect` (one per line).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReaderHit {
    pub page: u32,
    pub start: u32,
    pub end: u32,
    pub first_rect: u32,
    pub rect_count: u32,
}

/// An outline entry, depth first: `depth` 0 at the top. `page` is 0-based, -1 when it goes
/// nowhere in the document; `top` is the destination's top in page space, NaN when it names none.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReaderOutlineItem {
    pub title_offset: u32,
    pub title_len: u32,
    pub page: i32,
    pub top: f32,
    pub depth: u32,
    /// 1 when the file shows it with its children open.
    pub open: u32,
}

/// A link: its area, and a page (0-based, with `top` or NaN) or a URI (`page` -1, `uri_len` > 0)
/// as the file gives it; callers decide what they open.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReaderLink {
    pub rect: ReaderRect,
    pub page: i32,
    pub top: f32,
    pub uri_offset: u32,
    pub uri_len: u32,
}

/// A page's text. Opaque.
pub struct ReaderText {
    page: Arc<reader_core::TextPage>,
    chars: Vec<ReaderChar>,
    lines: Vec<ReaderSpan>,
    words: Vec<ReaderSpan>,
    utf8: Vec<u8>,
}

/// Search results. Opaque.
pub struct ReaderSearch {
    hits: Vec<ReaderHit>,
    rects: Vec<ReaderRect>,
}

/// A document's outline. Opaque.
pub struct ReaderOutline {
    items: Vec<ReaderOutlineItem>,
    strings: Vec<u8>,
}

/// A page's links. Opaque.
pub struct ReaderLinks {
    links: Vec<ReaderLink>,
    strings: Vec<u8>,
}

// A document is shared across render threads: what the header promises.
const _: fn() = || {
    fn shared<T: Send + Sync>() {}
    shared::<Document>();
    shared::<ReaderText>();
};

thread_local! {
    static LAST_ERROR: RefCell<CString> = RefCell::new(CString::default());
}

struct Fail(ReaderStatus, String);

impl From<reader_core::Error> for Fail {
    fn from(e: reader_core::Error) -> Self {
        let s = match e.kind {
            ErrorKind::Io => ReaderStatus::Io,
            ErrorKind::InvalidPdf => ReaderStatus::InvalidPdf,
            ErrorKind::Encrypted => ReaderStatus::Encrypted,
            ErrorKind::PageOutOfRange => ReaderStatus::PageOutOfRange,
            ErrorKind::InvalidArgument => ReaderStatus::InvalidArgument,
            ErrorKind::Cancelled => ReaderStatus::Cancelled,
            ErrorKind::Render => ReaderStatus::RenderFailed,
            ErrorKind::Unsupported => ReaderStatus::Unsupported,
        };
        Fail(s, e.message)
    }
}

fn bad(what: &str) -> Fail {
    Fail(ReaderStatus::InvalidArgument, what.to_string())
}

/// Run a call: its failure (or a panic) as a status, with the message kept for `reader_last_error`.
fn call(f: impl FnOnce() -> Result<(), Fail>) -> ReaderStatus {
    let r = match catch_unwind(AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(p) => {
            let why = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_default();
            Err(Fail(ReaderStatus::Internal, format!("internal error: {why}")))
        }
    };
    match r {
        Ok(()) => ReaderStatus::Ok,
        Err(Fail(s, m)) => {
            LAST_ERROR.with(|l| *l.borrow_mut() = CString::new(m.replace('\0', " ")).unwrap_or_default());
            s
        }
    }
}

/// A getter that can't fail: its value, or `default` on a panic (none is expected).
fn get<T>(default: T, f: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(default)
}

unsafe fn doc<'a>(d: *const ReaderDocument) -> Result<&'a Document, Fail> {
    // SAFETY: the caller passes a document from reader_open_* not yet closed (the header's rule).
    unsafe { d.as_ref() }.map(|d| &d.doc).ok_or_else(|| bad("no document"))
}

unsafe fn text_arg<'a>(s: *const c_char, what: &str) -> Result<Option<&'a str>, Fail> {
    if s.is_null() {
        return Ok(None);
    }
    // SAFETY: the caller passes a NUL-terminated string.
    unsafe { CStr::from_ptr(s) }.to_str().map(Some).map_err(|_| bad(&format!("{what} isn't UTF-8")))
}

unsafe fn out<T>(o: *mut T, v: T) -> Result<(), Fail> {
    // SAFETY: a caller's out pointer, written once.
    unsafe { o.as_mut() }.map(|o| *o = v).ok_or_else(|| bad("no out pointer"))
}

unsafe fn slice_out<T>(items: &[T], count: *mut usize) -> *const T {
    if let Some(c) = unsafe { count.as_mut() } {
        *c = items.len();
    }
    items.as_ptr()
}

fn page_of(d: &Document, page: u32) -> Result<usize, Fail> {
    let p = page as usize;
    if p >= d.page_count() {
        return Err(Fail(ReaderStatus::PageOutOfRange, format!("page {p} is out of range (the document has {} pages)", d.page_count())));
    }
    Ok(p)
}

/// The interface's version ([`READER_ABI_VERSION`] the library was built with).
#[unsafe(no_mangle)]
pub extern "C" fn reader_abi_version() -> u32 {
    READER_ABI_VERSION
}

/// The message of this thread's last failed call (empty if none): English, for logs.
#[unsafe(no_mangle)]
pub extern "C" fn reader_last_error() -> *const c_char {
    LAST_ERROR.with(|l| l.borrow().as_ptr())
}

/// Open the PDF at `path` (UTF-8), with `password` (null: none). The file is mapped and read as
/// pages are asked for.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_open_path(path: *const c_char, password: *const c_char, document: *mut *mut ReaderDocument) -> ReaderStatus {
    call(|| {
        let path = unsafe { text_arg(path, "the path") }?.ok_or_else(|| bad("no path"))?;
        let password = unsafe { text_arg(password, "the password") }?;
        let doc = Document::open_with_password(path, password)?;
        unsafe { out(document, Box::into_raw(Box::new(ReaderDocument { doc }))) }
    })
}

/// Open a PDF from `len` bytes (copied), with `password` (null: none).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_open_bytes(data: *const u8, len: usize, password: *const c_char, document: *mut *mut ReaderDocument) -> ReaderStatus {
    call(|| {
        if data.is_null() {
            return Err(bad("no data"));
        }
        // SAFETY: `len` readable bytes at `data`, the caller's.
        let bytes = unsafe { std::slice::from_raw_parts(data, len) }.to_vec();
        let password = unsafe { text_arg(password, "the password") }?;
        let doc = Document::from_bytes(bytes, password)?;
        unsafe { out(document, Box::into_raw(Box::new(ReaderDocument { doc }))) }
    })
}

/// Open the PDF an open file descriptor reads (Android's content:// documents, through
/// `ParcelFileDescriptor`), with `password` (null: none), as reader_open_path opens a path:
/// files up to 4 MiB are read, bigger ones mapped, so a large document isn't copied. The
/// descriptor is duplicated, so the caller may close its own once this returns; the file is read
/// from its start (the duplicate shares the descriptor's offset, which may move).
/// READER_STATUS_UNSUPPORTED where there are no file descriptors (Windows).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_open_fd(fd: c_int, password: *const c_char, document: *mut *mut ReaderDocument) -> ReaderStatus {
    call(|| {
        let password = unsafe { text_arg(password, "the password") }?;
        #[cfg(unix)]
        {
            use std::os::fd::BorrowedFd;
            if fd < 0 {
                return Err(bad("no file descriptor"));
            }
            // SAFETY: the caller's open descriptor, borrowed for this call only (duplicated here).
            let own = unsafe { BorrowedFd::borrow_raw(fd) }.try_clone_to_owned().map_err(|e| Fail(ReaderStatus::Io, format!("file descriptor {fd}: {e}")))?;
            let doc = Document::open_file(std::fs::File::from(own), &format!("file descriptor {fd}"), password)?;
            unsafe { out(document, Box::into_raw(Box::new(ReaderDocument { doc }))) }
        }
        #[cfg(not(unix))]
        {
            let _ = (fd, password, document);
            Err(Fail(ReaderStatus::Unsupported, "no file descriptors here".into()))
        }
    })
}

/// Close a document (null does nothing), after every other call on it has returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_close(document: *mut ReaderDocument) {
    if !document.is_null() {
        // SAFETY: a document from reader_open_*, closed once.
        let _ = catch_unwind(AssertUnwindSafe(|| drop(unsafe { Box::from_raw(document) })));
    }
}

/// Pages in the document (0 for null).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_page_count(document: *const ReaderDocument) -> u32 {
    get(0, || unsafe { doc(document) }.map_or(0, |d| d.page_count() as u32))
}

/// Page `page`'s size in points, as displayed (its rotation applied).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_page_size(document: *const ReaderDocument, page: u32, size: *mut ReaderSize) -> ReaderStatus {
    call(|| {
        let d = unsafe { doc(document) }?;
        let s = d.page_size(page_of(d, page)?)?;
        unsafe { out(size, ReaderSize { width: s.w, height: s.h }) }
    })
}

/// A new cancel flag (free it with reader_cancel_free).
#[unsafe(no_mangle)]
pub extern "C" fn reader_cancel_new() -> *mut ReaderCancel {
    Box::into_raw(Box::new(ReaderCancel { token: CancelToken::new() }))
}

/// Stop the renders and searches given this flag (they return READER_STATUS_CANCELLED). Cheap,
/// from any thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_cancel_cancel(cancel: *const ReaderCancel) {
    // SAFETY: a flag from reader_cancel_new, not yet freed.
    if let Some(c) = unsafe { cancel.as_ref() } {
        c.token.cancel();
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_cancel_free(cancel: *mut ReaderCancel) {
    if !cancel.is_null() {
        // SAFETY: a flag from reader_cancel_new, freed once, no call using it still running.
        drop(unsafe { Box::from_raw(cancel) });
    }
}

fn token(cancel: *const ReaderCancel) -> CancelToken {
    // SAFETY: null, or a flag from reader_cancel_new not yet freed.
    unsafe { cancel.as_ref() }.map_or_else(CancelToken::new, |c| c.token.clone())
}

/// Copy `bm` into the caller's buffer at its top-left, premultiplying any pixel not opaque, and
/// clear what it doesn't cover of `w` × `h`.
fn blit(bm: &reader_core::Bitmap, w: u32, h: u32, px: &mut [u8], stride: usize) {
    let row = w as usize * 4;
    for y in 0..h as usize {
        let dst = &mut px[y * stride..y * stride + row];
        if y >= bm.height as usize {
            dst.fill(0);
            continue;
        }
        let n = (bm.width.min(w) as usize) * 4;
        dst[..n].copy_from_slice(&bm.data[y * bm.width as usize * 4..][..n]);
        dst[n..].fill(0);
        for p in dst[..n].as_chunks_mut::<4>().0 {
            let a = p[3] as u32;
            if a != 255 {
                for c in &mut p[..3] {
                    *c = ((*c as u32 * a + 127) / 255) as u8;
                }
            }
        }
    }
}

/// The caller's buffer as a slice, checked to hold `h` rows of `w` pixels at `stride` bytes.
unsafe fn buffer<'a>(pixels: *mut u8, stride: usize, capacity: usize, w: u32, h: u32) -> Result<&'a mut [u8], Fail> {
    if pixels.is_null() || w == 0 || h == 0 {
        return Err(bad("no pixels to draw into"));
    }
    let row = w as usize * 4;
    let need = stride.checked_mul(h as usize - 1).and_then(|n| n.checked_add(row));
    if stride < row || need.is_none_or(|n| n > capacity) {
        return Err(bad(&format!("a {w} x {h} render needs a stride of at least {row} and {} bytes", need.map_or("too many".into(), |n| n.to_string()))));
    }
    // SAFETY: `capacity` writable bytes at `pixels`, the caller's, not used elsewhere meanwhile.
    Ok(unsafe { std::slice::from_raw_parts_mut(pixels, need.unwrap_or(0)) })
}

/// Render the `width` × `height` tile at `x, y` of page `page`'s pixel grid at `scale` (pixels
/// per point) into `pixels`: RGBA, 8 bits a channel, premultiplied alpha, rows `stride` bytes
/// apart, `capacity` bytes in all. The page is drawn on opaque white; what of the tile lies past
/// the page's edge is cleared to transparent. `cancel` may be null; `flags` are READER_RENDER_*;
/// `rendered` (may be null) gets READER_RENDERED_* flags. Tiles of one document render in
/// parallel from several threads.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_render(
    document: *const ReaderDocument,
    page: u32,
    scale: f32,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    pixels: *mut u8,
    stride: usize,
    capacity: usize,
    cancel: *const ReaderCancel,
    flags: u32,
    rendered: *mut u32,
) -> ReaderStatus {
    call(|| {
        let d = unsafe { doc(document) }?;
        let p = page_of(d, page)?;
        if !(scale > 0.0 && scale.is_finite()) || !RenderRequest::fits(width, height) {
            return Err(bad("the scale or the tile's size is out of range"));
        }
        let px = unsafe { buffer(pixels, stride, capacity, width, height) }?;
        let req = RenderRequest { region: Some(PixelRect::new(x, y, width, height)), annotations: flags & READER_RENDER_NO_ANNOTATIONS == 0, ..RenderRequest::page(p, scale) };
        let bm = d.render(&req, &token(cancel))?;
        blit(&bm, width, height, px, stride);
        if let Some(r) = unsafe { rendered.as_mut() } {
            *r = if bm.truncated { READER_RENDERED_TRUNCATED } else { 0 };
        }
        Ok(())
    })
}

/// Render page `page` whole, scaled to fit `max_width` × `max_height` pixels, into `pixels` (as
/// reader_render's), its size in `width` and `height`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_thumbnail(
    document: *const ReaderDocument,
    page: u32,
    max_width: u32,
    max_height: u32,
    pixels: *mut u8,
    stride: usize,
    capacity: usize,
    cancel: *const ReaderCancel,
    width: *mut u32,
    height: *mut u32,
) -> ReaderStatus {
    call(|| {
        let d = unsafe { doc(document) }?;
        let p = page_of(d, page)?;
        if max_width == 0 || max_height == 0 || !RenderRequest::fits(max_width, max_height) {
            return Err(bad("the thumbnail's size is out of range"));
        }
        let s = d.page_size(p)?;
        let scale = (max_width as f32 / s.w.max(1.0)).min(max_height as f32 / s.h.max(1.0));
        let (w, h) = (((s.w * scale).floor() as u32).clamp(1, max_width), ((s.h * scale).floor() as u32).clamp(1, max_height));
        let px = unsafe { buffer(pixels, stride, capacity, w, h) }?;
        let bm = d.render(&RenderRequest::page(p, scale).region(PixelRect::new(0, 0, w, h)), &token(cancel))?;
        blit(&bm, w, h, px, stride);
        unsafe { out(width, w) }?;
        unsafe { out(height, h) }
    })
}

/// Page `page`'s text: its characters with glyph boxes, lines and words (free it with
/// reader_text_free).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_text_open(document: *const ReaderDocument, page: u32, text: *mut *mut ReaderText) -> ReaderStatus {
    call(|| {
        let d = unsafe { doc(document) }?;
        let tp = d.text_page(page_of(d, page)?)?;
        let rect = |r: &reader_core::Rect| ReaderRect { x0: r.x0, y0: r.y0, x1: r.x1, y1: r.y1 };
        let mut line_of = vec![0u32; tp.chars.len()];
        let lines = tp
            .lines
            .iter()
            .enumerate()
            .map(|(i, l)| {
                for c in l.chars.clone() {
                    if let Some(x) = line_of.get_mut(c) {
                        *x = i as u32;
                    }
                }
                ReaderSpan { first: l.chars.start as u32, count: l.chars.len() as u32, bbox: rect(&l.bbox), rtl: l.rtl as u32 }
            })
            .collect();
        let chars = tp.chars.iter().zip(&line_of).map(|(c, &line)| ReaderChar { codepoint: c.c as u32, line, quad: c.quad.points.map(|p| [p.x, p.y]).concat().try_into().unwrap_or_default() }).collect();
        let words = tp.words.iter().map(|w| ReaderSpan { first: w.chars.start as u32, count: w.chars.len() as u32, bbox: rect(&w.bbox), rtl: 0 }).collect();
        let utf8 = tp.text().into_bytes();
        unsafe { out(text, Box::into_raw(Box::new(ReaderText { page: tp, chars, lines, words, utf8 }))) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_text_chars(text: *const ReaderText, count: *mut usize) -> *const ReaderChar {
    // SAFETY: a text from reader_text_open, not yet freed.
    get(std::ptr::null(), || unsafe { text.as_ref() }.map_or(std::ptr::null(), |t| unsafe { slice_out(&t.chars, count) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_text_lines(text: *const ReaderText, count: *mut usize) -> *const ReaderSpan {
    get(std::ptr::null(), || unsafe { text.as_ref() }.map_or(std::ptr::null(), |t| unsafe { slice_out(&t.lines, count) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_text_words(text: *const ReaderText, count: *mut usize) -> *const ReaderSpan {
    get(std::ptr::null(), || unsafe { text.as_ref() }.map_or(std::ptr::null(), |t| unsafe { slice_out(&t.words, count) }))
}

/// The page's whole text, lines joined by newlines (it doesn't index like the characters: for a
/// selection's text use reader_text_range).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_text_utf8(text: *const ReaderText, len: *mut usize) -> *const u8 {
    get(std::ptr::null(), || unsafe { text.as_ref() }.map_or(std::ptr::null(), |t| unsafe { slice_out(&t.utf8, len) }))
}

/// The text of characters `start..end` (a selection), as copying it gives (lines joined, a word
/// split by a hyphen at a line's end joined up): written into `buf` up to `capacity` bytes; the
/// whole text's length in bytes is returned, so a caller can ask again with room enough.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_text_range(text: *const ReaderText, start: usize, end: usize, buf: *mut u8, capacity: usize) -> usize {
    get(0, || {
        let Some(t) = (unsafe { text.as_ref() }) else { return 0 };
        let end = end.min(t.chars.len());
        let s = t.page.text_range(start.min(end)..end);
        if !buf.is_null() {
            let n = s.len().min(capacity);
            // SAFETY: `capacity` writable bytes at `buf`, the caller's.
            unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), buf, n) };
        }
        s.len()
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_text_free(text: *mut ReaderText) {
    if !text.is_null() {
        // SAFETY: a text from reader_text_open, freed once.
        let _ = catch_unwind(AssertUnwindSafe(|| drop(unsafe { Box::from_raw(text) })));
    }
}

/// Find `query` (UTF-8) on pages `first_page` to `first_page + page_count` (clamped to the
/// document), at most `max_hits` hits (0: no limit), with READER_SEARCH_* `flags`. Search a long
/// document a range at a time to show hits as they come; `cancel` (may be null) stops it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_search(
    document: *const ReaderDocument,
    query: *const c_char,
    flags: u32,
    first_page: u32,
    page_count: u32,
    max_hits: u32,
    cancel: *const ReaderCancel,
    search: *mut *mut ReaderSearch,
) -> ReaderStatus {
    call(|| {
        let d = unsafe { doc(document) }?;
        let q = unsafe { text_arg(query, "the query") }?.ok_or_else(|| bad("no query"))?;
        let opts = SearchOptions { case_sensitive: flags & READER_SEARCH_CASE_SENSITIVE != 0, whole_word: flags & READER_SEARCH_WHOLE_WORD != 0, ignore_diacritics: flags & READER_SEARCH_IGNORE_DIACRITICS != 0, regex: flags & READER_SEARCH_REGEX != 0 };
        Query::new(q, opts).map_err(|e| bad(&format!("the query: {e}")))?;
        let n = d.page_count();
        let (a, b) = ((first_page as usize).min(n), (first_page as usize).saturating_add(page_count as usize).min(n));
        let limit = if max_hits == 0 { usize::MAX } else { max_hits as usize };
        let (mut hits, mut rects) = (Vec::new(), Vec::new());
        d.search(q, opts, a..b, &token(cancel), |page, found| {
            for h in found {
                if hits.len() >= limit {
                    return false;
                }
                hits.push(ReaderHit { page: page as u32, start: h.start as u32, end: h.end as u32, first_rect: rects.len() as u32, rect_count: h.rects.len() as u32 });
                rects.extend(h.rects.iter().map(|r| ReaderRect { x0: r.x0, y0: r.y0, x1: r.x1, y1: r.y1 }));
            }
            hits.len() < limit
        })?;
        unsafe { out(search, Box::into_raw(Box::new(ReaderSearch { hits, rects }))) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_search_hits(search: *const ReaderSearch, count: *mut usize) -> *const ReaderHit {
    get(std::ptr::null(), || unsafe { search.as_ref() }.map_or(std::ptr::null(), |s| unsafe { slice_out(&s.hits, count) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_search_rects(search: *const ReaderSearch, count: *mut usize) -> *const ReaderRect {
    get(std::ptr::null(), || unsafe { search.as_ref() }.map_or(std::ptr::null(), |s| unsafe { slice_out(&s.rects, count) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_search_free(search: *mut ReaderSearch) {
    if !search.is_null() {
        // SAFETY: from reader_search, freed once.
        drop(unsafe { Box::from_raw(search) });
    }
}

/// The document's outline (bookmarks), depth first (free it with reader_outline_free).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_outline_open(document: *const ReaderDocument, outline: *mut *mut ReaderOutline) -> ReaderStatus {
    call(|| {
        let d = unsafe { doc(document) }?;
        let tree = d.outline();
        let mut flat = Vec::new();
        OutlineItem::walk(&tree, &mut flat, 0);
        let mut strings = Vec::new();
        let items = flat
            .into_iter()
            .map(|(depth, it)| {
                let (title_offset, title_len) = (strings.len() as u32, it.title.len() as u32);
                strings.extend_from_slice(it.title.as_bytes());
                ReaderOutlineItem { title_offset, title_len, page: it.page.map_or(-1, |p| p as i32), top: it.top.unwrap_or(f32::NAN), depth: depth as u32, open: it.open as u32 }
            })
            .collect();
        unsafe { out(outline, Box::into_raw(Box::new(ReaderOutline { items, strings }))) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_outline_items(outline: *const ReaderOutline, count: *mut usize) -> *const ReaderOutlineItem {
    get(std::ptr::null(), || unsafe { outline.as_ref() }.map_or(std::ptr::null(), |o| unsafe { slice_out(&o.items, count) }))
}

/// The bytes the items' titles are offsets into.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_outline_strings(outline: *const ReaderOutline, len: *mut usize) -> *const u8 {
    get(std::ptr::null(), || unsafe { outline.as_ref() }.map_or(std::ptr::null(), |o| unsafe { slice_out(&o.strings, len) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_outline_free(outline: *mut ReaderOutline) {
    if !outline.is_null() {
        // SAFETY: from reader_outline_open, freed once.
        drop(unsafe { Box::from_raw(outline) });
    }
}

/// Page `page`'s links (free them with reader_links_free).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_links_open(document: *const ReaderDocument, page: u32, links: *mut *mut ReaderLinks) -> ReaderStatus {
    call(|| {
        let d = unsafe { doc(document) }?;
        let found = d.links(page_of(d, page)?);
        let mut strings = Vec::new();
        let items = found
            .iter()
            .map(|l| {
                let [x0, y0, x1, y1] = l.rect;
                let rect = ReaderRect { x0, y0, x1, y1 };
                match &l.target {
                    reader_core::LinkTarget::Page { page, top } => ReaderLink { rect, page: *page as i32, top: top.unwrap_or(f32::NAN), uri_offset: 0, uri_len: 0 },
                    reader_core::LinkTarget::Uri(u) => {
                        let off = strings.len() as u32;
                        strings.extend_from_slice(u.as_bytes());
                        ReaderLink { rect, page: -1, top: f32::NAN, uri_offset: off, uri_len: u.len() as u32 }
                    }
                }
            })
            .collect();
        unsafe { out(links, Box::into_raw(Box::new(ReaderLinks { links: items, strings }))) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_links_items(links: *const ReaderLinks, count: *mut usize) -> *const ReaderLink {
    get(std::ptr::null(), || unsafe { links.as_ref() }.map_or(std::ptr::null(), |l| unsafe { slice_out(&l.links, count) }))
}

/// The bytes the links' URIs are offsets into.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_links_strings(links: *const ReaderLinks, len: *mut usize) -> *const u8 {
    get(std::ptr::null(), || unsafe { links.as_ref() }.map_or(std::ptr::null(), |l| unsafe { slice_out(&l.strings, len) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_links_free(links: *mut ReaderLinks) {
    if !links.is_null() {
        // SAFETY: from reader_links_open, freed once.
        drop(unsafe { Box::from_raw(links) });
    }
}
