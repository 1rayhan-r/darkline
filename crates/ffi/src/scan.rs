//! Camera scanning, the mobile apps' scanner: a scan session over a draft folder (each photo as
//! the camera gave it, its corners, colour mode and turns, every file synced before the call
//! returns, so nothing taken is lost), pages processed by reader-scan (cut along their corners
//! and flattened, straightened, turned upright, classed Auto / Text / Colour and encoded as
//! lossless JBIG2 or G4, or JPEG), their recognised words, and the pages put into a document as
//! one undo step or written as a new one. Plus Android's live page detector (pure Rust, on the
//! camera's analysis frames) and PP-OCR's model files, pinned by SHA-256, for the app to fetch.
//!
//! Corners are TL, TR, BR, BL, x then y, normalised (0..1) to the photo turned upright (by its
//! `exif` degrees). A session is safe to use from several threads; processing doesn't hold it, so
//! the review's calls answer while a page is made.

use crate::{ReaderCancel, ReaderEdit, ReaderEditState, ReaderStatus, ReaderString, call, Fail};
use std::ffi::c_char;

/// A page's colour mode: each page as it needs (colour where it has coloured ink, grey, or black
/// and white).
pub const READER_SCAN_AUTO: u32 = 0;
/// Black and white text: lossless JBIG2 or G4, the smallest.
pub const READER_SCAN_TEXT: u32 = 1;
/// Colour (JPEG), as photographed.
pub const READER_SCAN_COLOUR: u32 = 2;

/// A scan in progress, over its draft folder.
pub struct ReaderScan {
    _private: (),
}

/// Android's live page detector: one per camera, its smoothing across frames.
pub struct ReaderDetector {
    _private: (),
}

/// A page of a scan.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ReaderScanPageInfo {
    /// Where the page is in the photo (TL, TR, BR, BL), when `has_corners`; else the whole photo.
    pub corners: [f32; 8],
    /// Where the detector found it (what Reset goes back to), when `has_found`.
    pub found: [f32; 8],
    pub has_corners: u32,
    pub has_found: u32,
    /// READER_SCAN_*.
    pub mode: u32,
    /// Quarter turns the person added (clockwise).
    pub turn: u32,
    /// Degrees the photo is turned from upright (the camera's): 0, 90, 180, 270.
    pub exif: u32,
    /// Recognised words it has (its text layer).
    pub words: u32,
    /// Its bytes in the file in each mode (indexed by READER_SCAN_*), once reader_scan_process
    /// has made it; 0 before.
    pub sizes: [u64; 3],
    /// Its size as a page, in points, upright, in its mode (0 before it's processed).
    pub width: f32,
    pub height: f32,
}

/// A recognised word: its UTF-8 text (`text_len` bytes, not NUL-terminated) and its box's
/// corners (TL, TR, BR, BL from the first letter's top-left, x then y), normalised (0..1) to the
/// page as shown: upright, as reader_scan_preview draws it (Apple Vision's boxes, flipped to y down).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ReaderScanWord {
    pub text: *const c_char,
    pub text_len: usize,
    pub quad: [f32; 8],
}

/// What the detector saw in a frame.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ReaderSeen {
    /// The page (TL, TR, BR, BL), normalised to the frame turned upright, when `found` (smoothed
    /// across frames, held a moment when it's lost).
    pub quad: [f32; 8],
    pub found: u32,
    /// Still and sharp for long enough to take (auto-capture).
    pub steady: u32,
    /// Found but small in the frame: move closer.
    pub small: u32,
    /// Too dark to see a page: the torch.
    pub dark: u32,
    /// How long the look took, microseconds.
    pub micros: u32,
}

/// One of PP-OCR's model files the app fetches: NUL-terminated, static strings.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ReaderOcrModel {
    /// Where it goes in the models folder (`PP-OCRv6_small_det/inference.onnx`).
    pub path: *const c_char,
    /// Where to fetch it (HTTPS).
    pub url: *const c_char,
    /// Its SHA-256, lowercase hex: anything else isn't it.
    pub sha256: *const c_char,
}

fn todo() -> Result<(), Fail> {
    Err(Fail(ReaderStatus::Unsupported, "not in this build yet".into()))
}

/// Open the scan whose draft is the folder `dir` (UTF-8), made if it isn't there, its pages read
/// back from it if it is (a scan resumed after a crash or a close). Close it with
/// reader_scan_close (the draft stays) or reader_scan_discard (it goes).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_scan_open(dir: *const c_char, scan: *mut *mut ReaderScan) -> ReaderStatus {
    let _ = (dir, scan);
    call(todo)
}

/// Close the scan; its draft stays on the disk.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_scan_close(scan: *mut ReaderScan) {
    let _ = scan;
}

/// Close the scan and delete its draft folder (the pages are in a document now, or thrown away).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_scan_discard(scan: *mut ReaderScan) -> ReaderStatus {
    let _ = scan;
    call(todo)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_scan_page_count(scan: *const ReaderScan) -> u32 {
    let _ = scan;
    0
}

/// Page `page` of the scan.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_scan_page(scan: *const ReaderScan, page: u32, info: *mut ReaderScanPageInfo) -> ReaderStatus {
    let _ = (scan, page, info);
    call(todo)
}

/// Add a photo: `len` bytes of the camera's JPEG at `jpeg`, kept as they are, with the page's
/// `corners` in it (8 floats; null: the whole photo), which are also what the detector found, and
/// `exif` the degrees it's turned from upright. Appended (`replace` -1), or in place of page
/// `replace` (a retake: its mode and turns kept). Synced to the draft, with the manifest, before
/// this returns; the page's index in `page` (may be null). Auto, no turns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_scan_add(scan: *mut ReaderScan, jpeg: *const u8, len: usize, corners: *const f32, exif: u32, replace: i32, page: *mut u32) -> ReaderStatus {
    let _ = (scan, jpeg, len, corners, exif, replace, page);
    call(todo)
}

/// Change page `page`: its `corners` (8 floats; null: the whole photo), colour `mode`
/// (READER_SCAN_*) and `turn` (quarter turns, clockwise). Saved in the draft.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_scan_set(scan: *mut ReaderScan, page: u32, corners: *const f32, mode: u32, turn: u32) -> ReaderStatus {
    let _ = (scan, page, corners, mode, turn);
    call(todo)
}

/// Move page `from` to index `to` (the others shift). Saved in the draft.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_scan_move(scan: *mut ReaderScan, from: u32, to: u32) -> ReaderStatus {
    let _ = (scan, from, to);
    call(todo)
}

/// Delete page `page` (its photo goes from the draft).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_scan_delete(scan: *mut ReaderScan, page: u32) -> ReaderStatus {
    let _ = (scan, page);
    call(todo)
}

/// Where the pages go, the app's own: a JSON object (UTF-8, at most 4 KB; null: none), kept in
/// the draft's manifest as its `target`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_scan_set_target(scan: *mut ReaderScan, json: *const c_char) -> ReaderStatus {
    let _ = (scan, json);
    call(todo)
}

/// The target set, or null when there's none (free it with reader_string_free).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_scan_target(scan: *const ReaderScan, target: *mut *mut ReaderString) -> ReaderStatus {
    let _ = (scan, target);
    call(todo)
}

/// Make page `page` as it will go into the document: cut along its corners and flattened,
/// turned, straightened, upright found, encoded in each mode (Auto's result is Text's or
/// Colour's for most pages, so it's rarely three encodes), its sizes and page size in `info` (may
/// be null). Kept in memory until the page changes. A 12 MP photo is a few hundred milliseconds
/// on a phone; `cancel` may be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_scan_process(scan: *const ReaderScan, page: u32, cancel: *const ReaderCancel, info: *mut ReaderScanPageInfo) -> ReaderStatus {
    let _ = (scan, page, cancel, info);
    call(todo)
}

/// Draw page `page` as it will be (processed first if it isn't), upright, scaled to fit
/// `max_width` × `max_height`, into `pixels` as reader_render's (`flags` READER_RENDER_RGBX or
/// BGRX, or 0), its size in `width` and `height`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_scan_preview(
    scan: *const ReaderScan,
    page: u32,
    max_width: u32,
    max_height: u32,
    pixels: *mut u8,
    stride: usize,
    capacity: usize,
    flags: u32,
    width: *mut u32,
    height: *mut u32,
) -> ReaderStatus {
    let _ = (scan, page, max_width, max_height, pixels, stride, capacity, flags, width, height);
    call(todo)
}

/// Page `page`'s recognised words (iOS: Apple Vision's on the preview), replacing any it had;
/// kept in the draft, and laid over the page as invisible text when it goes into a document.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_scan_set_words(scan: *mut ReaderScan, page: u32, words: *const ReaderScanWord, count: usize) -> ReaderStatus {
    let _ = (scan, page, words, count);
    call(todo)
}

/// Recognise page `page`'s words with PP-OCR (the models reader_ocr_set_models found), as
/// reader_scan_set_words keeps them. `languages`: BCP 47 tags, comma-separated (null: the
/// models' default). READER_STATUS_UNSUPPORTED on iOS (Vision is the app's) or before the models
/// are set. Seconds a page on a phone: off the main thread, `cancel` may be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_scan_recognize(scan: *mut ReaderScan, page: u32, languages: *const c_char, cancel: *const ReaderCancel) -> ReaderStatus {
    let _ = (scan, page, languages, cancel);
    call(todo)
}

/// The scan as a new document: `path` (UTF-8), or with `path` null `fd` (open for writing,
/// emptied first); every page processed, in order, with its text layer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_scan_write_pdf(scan: *const ReaderScan, path: *const c_char, fd: i32, cancel: *const ReaderCancel) -> ReaderStatus {
    let _ = (scan, path, fd, cancel);
    call(todo)
}

/// Put the scan's pages into the edit session's document at index `at` (0: before the first page;
/// after page N is N + 1), each processed in its mode with its text layer, as one undo step (one
/// reader_edit_undo takes them all out).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_insert_scan(edit: *mut ReaderEdit, scan: *const ReaderScan, at: u32, state: *mut ReaderEditState) -> ReaderStatus {
    let _ = (edit, scan, at, state);
    call(todo)
}

/// Lay `count` recognised words over page `page` as invisible text (searchable, selectable),
/// their boxes normalised to the page as shown; one undo step.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_add_text_layer(edit: *mut ReaderEdit, page: u32, words: *const ReaderScanWord, count: usize, state: *mut ReaderEditState) -> ReaderStatus {
    let _ = (edit, page, words, count, state);
    call(todo)
}

/// A page detector for one camera (free it with reader_detector_free).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_detector_new(detector: *mut *mut ReaderDetector) -> ReaderStatus {
    let _ = detector;
    call(todo)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_detector_free(detector: *mut ReaderDetector) {
    let _ = detector;
}

/// Forget what it saw (the camera moved to another page, or came back).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_detector_reset(detector: *mut ReaderDetector) {
    let _ = detector;
}

/// Look for a page in a frame's luma plane: `width` × `height` bytes, rows `row_stride` apart
/// (`len` bytes in all, CameraX's plane 0), `rotation` the degrees the frame is turned from
/// upright. About 640 × 480 is what it's made for (bigger frames are sampled down).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_detector_look(detector: *mut ReaderDetector, luma: *const u8, len: usize, width: u32, height: u32, row_stride: u32, rotation: u32, seen: *mut ReaderSeen) -> ReaderStatus {
    let _ = (detector, luma, len, width, height, row_stride, rotation, seen);
    call(todo)
}

/// How many model files PP-OCR needs (reader_ocr_model).
#[unsafe(no_mangle)]
pub extern "C" fn reader_ocr_model_count() -> usize {
    0
}

/// Model file `index`: where it goes, where to fetch it, and its SHA-256.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_ocr_model(index: usize, model: *mut ReaderOcrModel) -> ReaderStatus {
    let _ = (index, model);
    call(todo)
}

/// Whether the file at `path` is model file `index` (its SHA-256): check a download before it's
/// moved into place. READER_STATUS_INVALID_ARGUMENT when it isn't.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_ocr_check_model(index: usize, path: *const c_char) -> ReaderStatus {
    let _ = (index, path);
    call(todo)
}

/// Use the models in folder `dir` (each file at its reader_ocr_model path, every one checked):
/// READER_STATUS_INVALID_ARGUMENT naming the first missing or wrong one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_ocr_set_models(dir: *const c_char) -> ReaderStatus {
    let _ = dir;
    call(todo)
}
