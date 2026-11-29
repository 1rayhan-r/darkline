//! The Android shim: `JNI_OnLoad` registers natives on `reader.ffi.Native` with `RegisterNatives`,
//! so the app declares them as `external fun` there and nothing is looked up by name per call. Each
//! is the C call of the same name ([`crate`]); the shim only moves values across:
//!
//! - handles are `long`s (0 when a call failed; `lastStatus()` and `lastError()` say why), statuses
//!   `int`s (`ReaderStatus`'s values);
//! - pixels go straight into the caller's direct `ByteBuffer` (`Bitmap.copyPixelsFromBuffer` takes
//!   the same premultiplied RGBA), and a result's records come back as direct `ByteBuffer`s over
//!   the result's own memory, valid until it's freed: read them in native byte order, with the
//!   header's record layouts;
//! - passwords cross as `ByteArray`s of UTF-8, copied here only into memory wiped when the call
//!   ends; the app wipes its own array (`fill(0)`) once the call returns;
//! - strings cross as UTF-16 (`GetStringChars`, `NewString`): Java's "modified UTF-8" isn't UTF-8
//!   for characters past the Basic Multilingual Plane.
//!
//! The Kotlin side:
//!
//! ```text
//! package reader.ffi
//! object Native {
//!     init { System.loadLibrary("reader") }
//!     external fun abiVersion(): Int
//!     external fun lastStatus(): Int
//!     external fun lastError(): String
//!     // 0 with lastStatus() PASSWORD_NEEDED (10) or PASSWORD_WRONG (11): ask, and open again
//!     external fun openPath(path: String, password: ByteArray?): Long
//!     external fun openBytes(data: ByteBuffer, password: ByteArray?): Long   // direct
//!     external fun openFd(fd: Int, password: ByteArray?): Long   // ParcelFileDescriptor.fd
//!     external fun close(doc: Long)
//!     external fun pageCount(doc: Long): Int
//!     external fun pageSize(doc: Long, page: Int, size: FloatArray): Int  // [width, height]
//!     // every page's [width, height] pairs; status, | 0x10000 when they're exact
//!     // (flags: READER_PAGE_SIZES_EXACT 1 reads every page; quick otherwise)
//!     external fun pageSizes(doc: Long, flags: Int, exactPages: IntArray?, sizes: FloatArray): Int
//!     external fun pageHints(doc: Long): Int   // READER_HINT_* flags
//!     external fun cancelNew(): Long
//!     external fun cancel(cancel: Long)
//!     external fun cancelFree(cancel: Long)
//!     // status, | 0x10000 when the render was cut short (READER_RENDERED_TRUNCATED), | 0x20000
//!     // when every pixel is the first one's (READER_RENDERED_SOLID); flags: READER_RENDER_*
//!     // (READER_RENDER_RGBX 2: opaque, for a Bitmap with setHasAlpha(false))
//!     external fun render(doc: Long, page: Int, scale: Float, x: Int, y: Int, width: Int, height: Int,
//!                         pixels: ByteBuffer, stride: Int, cancel: Long, flags: Int): Int
//!     // the same, straight into an ARGB_8888 Bitmap's pixels (locked for the call; its stride),
//!     // at its top-left: no copy (Android only)
//!     external fun renderBitmap(doc: Long, page: Int, scale: Float, x: Int, y: Int, width: Int, height: Int,
//!                               bitmap: Bitmap, cancel: Long, flags: Int): Int
//!     external fun thumbnail(doc: Long, page: Int, maxWidth: Int, maxHeight: Int, pixels: ByteBuffer,
//!                            stride: Int, cancel: Long, size: IntArray): Int   // size: [width, height]
//!     external fun textOpen(doc: Long, page: Int): Long
//!     external fun textChars(text: Long): ByteBuffer   // ReaderChar records
//!     external fun textLines(text: Long): ByteBuffer   // ReaderSpan
//!     external fun textWords(text: Long): ByteBuffer   // ReaderSpan
//!     external fun textUtf8(text: Long): ByteBuffer
//!     external fun textRange(text: Long, start: Int, end: Int): String
//!     external fun textFree(text: Long)
//!     external fun search(doc: Long, query: String, flags: Int, firstPage: Int, pageCount: Int,
//!                         maxHits: Int, cancel: Long): Long
//!     external fun searchHits(search: Long): ByteBuffer   // ReaderHit
//!     external fun searchRects(search: Long): ByteBuffer  // ReaderRect
//!     external fun searchFree(search: Long)
//!     external fun outlineOpen(doc: Long): Long
//!     external fun outlineItems(outline: Long): ByteBuffer    // ReaderOutlineItem
//!     external fun outlineStrings(outline: Long): ByteBuffer
//!     external fun outlineFree(outline: Long)
//!     external fun linksOpen(doc: Long, page: Int): Long
//!     external fun linksItems(links: Long): ByteBuffer        // ReaderLink
//!     external fun linksStrings(links: Long): ByteBuffer
//!     external fun linksFree(links: Long)
//!     external fun setMemoryBudget(bytes: Long)
//!     external fun trim(level: Int)   // READER_TRIM_MODERATE 1, READER_TRIM_ALL 2
//!     external fun selectionNew(doc: Long): Long
//!     external fun selectionFree(selection: Long)
//!     // granularity: READER_SELECT_CHAR 0, WORD 1, LINE 2; x, y in page space
//!     external fun selectionStart(selection: Long, page: Int, x: Float, y: Float, granularity: Int): Int
//!     external fun selectionExtend(selection: Long, page: Int, x: Float, y: Float): Int
//!     external fun selectionMove(selection: Long, end: Int, page: Int, x: Float, y: Float): Int  // end: START 0, END 1
//!     external fun selectionAll(selection: Long): Int
//!     external fun selectionClear(selection: Long)
//!     // 1 when it covers text; range: [startPage, startIndex, endPage, endIndex]
//!     external fun selectionRange(selection: Long, range: IntArray): Int
//!     // a search handle (searchHits, searchRects, searchFree): one hit per page
//!     external fun selectionRects(selection: Long, firstPage: Int, pageCount: Int): Long
//!     external fun selectionText(selection: Long): String?   // null on failure (lastStatus)
//! }
//! ```
//!
//! Calls take a `JNIEnv` (no `@CriticalNative`): every one is coarse, so its few tens of
//! nanoseconds are nothing next to its work.

use crate::*;
use jni_sys::{JNI_ERR, JNI_OK, JNI_VERSION_1_6, JNIEnv, JNINativeMethod, JavaVM, jbyteArray, jclass, jfloat, jfloatArray, jint, jintArray, jlong, jobject, jstring};
use std::cell::Cell;
use std::ffi::c_void;
use std::ptr;
use zeroize::Zeroizing;

const CLASS: &CStr = c"reader/ffi/Native";

thread_local! {
    static LAST_STATUS: Cell<ReaderStatus> = const { Cell::new(ReaderStatus::Ok) };
}

/// Keep a call's status for `lastStatus()`; a handle when it succeeded, else 0.
fn handle<T>(s: ReaderStatus, h: *mut T) -> jlong {
    LAST_STATUS.with(|l| l.set(s));
    if s == ReaderStatus::Ok { h as jlong } else { 0 }
}

fn status(s: ReaderStatus) -> jint {
    LAST_STATUS.with(|l| l.set(s));
    s as jint
}

/// A Java string (null: none), from its UTF-16.
unsafe fn string(env: *mut JNIEnv, s: jstring) -> Option<String> {
    if s.is_null() {
        return None;
    }
    // SAFETY: `env` is this thread's, `s` a live local reference the JVM passed.
    unsafe {
        let n = (**env).GetStringLength.unwrap()(env, s) as usize;
        let chars = (**env).GetStringChars.unwrap()(env, s, ptr::null_mut());
        if chars.is_null() {
            return None;
        }
        let out = String::from_utf16_lossy(std::slice::from_raw_parts(chars, n));
        (**env).ReleaseStringChars.unwrap()(env, s, chars);
        Some(out)
    }
}

/// A NUL-terminated copy for the C calls (a string holding NUL is cut there).
fn c_string(s: &str) -> CString {
    CString::new(s.split('\0').next().unwrap_or("")).unwrap_or_default()
}

/// A password's bytes (null: none), in memory wiped when they're dropped.
unsafe fn password(env: *mut JNIEnv, a: jbyteArray) -> Option<Zeroizing<Vec<u8>>> {
    if a.is_null() {
        return None;
    }
    // SAFETY: `env` is this thread's, `a` a live local reference; the region is copied straight
    // into the wiped buffer.
    unsafe {
        let n = (**env).GetArrayLength.unwrap()(env, a).max(0) as usize;
        let mut v = Zeroizing::new(vec![0u8; n]);
        (**env).GetByteArrayRegion.unwrap()(env, a, 0, n as jint, v.as_mut_ptr().cast());
        Some(v)
    }
}

/// A password for the C calls: its pointer and length (null: none).
fn pw(p: &Option<Zeroizing<Vec<u8>>>) -> (*const u8, usize) {
    p.as_ref().map_or((ptr::null(), 0), |v| (v.as_ptr(), v.len()))
}

unsafe fn new_string(env: *mut JNIEnv, s: &str) -> jstring {
    let units: Vec<u16> = s.encode_utf16().collect();
    // SAFETY: `env` is this thread's; the units are copied.
    unsafe { (**env).NewString.unwrap()(env, units.as_ptr(), units.len() as i32) }
}

/// A direct buffer's address and capacity (null when it isn't one).
unsafe fn direct(env: *mut JNIEnv, b: jobject) -> Option<(*mut u8, usize)> {
    if b.is_null() {
        return None;
    }
    // SAFETY: `env` is this thread's, `b` a live reference.
    unsafe {
        let p = (**env).GetDirectBufferAddress.unwrap()(env, b).cast::<u8>();
        let n = (**env).GetDirectBufferCapacity.unwrap()(env, b);
        (!p.is_null() && n >= 0).then_some((p, n as usize))
    }
}

/// A direct buffer over a result's memory (`n` items at `p`), which stays valid until it's freed.
unsafe fn view<T>(env: *mut JNIEnv, p: *const T, n: usize) -> jobject {
    // A buffer needs an address even when empty.
    let p = if p.is_null() { ptr::NonNull::<T>::dangling().as_ptr() } else { p.cast_mut() };
    // SAFETY: `env` is this thread's; the memory outlives the buffer while the caller keeps to the
    // result's lifetime.
    unsafe { (**env).NewDirectByteBuffer.unwrap()(env, p.cast::<c_void>(), (n * size_of::<T>()) as jlong) }
}

/// Run a native: a panic in the shim itself (the C calls catch their own) gives `default`.
fn guard<T>(default: T, f: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(default)
}

extern "system" fn abi_version(_: *mut JNIEnv, _: jclass) -> jint {
    READER_ABI_VERSION as jint
}

extern "system" fn last_status(_: *mut JNIEnv, _: jclass) -> jint {
    LAST_STATUS.with(|l| l.get()) as jint
}

extern "system" fn last_error(env: *mut JNIEnv, _: jclass) -> jstring {
    guard(ptr::null_mut(), || unsafe { new_string(env, &CStr::from_ptr(reader_last_error()).to_string_lossy()) })
}

extern "system" fn open_path(env: *mut JNIEnv, _: jclass, path: jstring, pass: jbyteArray) -> jlong {
    guard(0, || unsafe {
        let Some(p) = string(env, path) else { return handle(ReaderStatus::InvalidArgument, ptr::null_mut::<u8>()) };
        let pass = password(env, pass);
        let (pp, pn) = pw(&pass);
        let mut d = ptr::null_mut();
        let s = reader_open_path(c_string(&p).as_ptr(), pp, pn, &mut d);
        handle(s, d)
    })
}

extern "system" fn open_bytes(env: *mut JNIEnv, _: jclass, data: jobject, pass: jbyteArray) -> jlong {
    guard(0, || unsafe {
        let Some((p, n)) = direct(env, data) else { return handle(ReaderStatus::InvalidArgument, ptr::null_mut::<u8>()) };
        let pass = password(env, pass);
        let (pp, pn) = pw(&pass);
        let mut d = ptr::null_mut();
        let s = reader_open_bytes(p, n, pp, pn, &mut d);
        handle(s, d)
    })
}

extern "system" fn open_fd(env: *mut JNIEnv, _: jclass, fd: jint, pass: jbyteArray) -> jlong {
    guard(0, || unsafe {
        let pass = password(env, pass);
        let (pp, pn) = pw(&pass);
        let mut d = ptr::null_mut();
        let s = reader_open_fd(fd, pp, pn, &mut d);
        handle(s, d)
    })
}

extern "system" fn close(_: *mut JNIEnv, _: jclass, doc: jlong) {
    unsafe { reader_close(doc as *mut ReaderDocument) }
}

extern "system" fn page_count(_: *mut JNIEnv, _: jclass, doc: jlong) -> jint {
    unsafe { reader_page_count(doc as *const ReaderDocument) as jint }
}

extern "system" fn page_size(env: *mut JNIEnv, _: jclass, doc: jlong, page: jint, size: jfloatArray) -> jint {
    guard(ReaderStatus::Internal as jint, || unsafe {
        let mut s = ReaderSize::default();
        let st = reader_page_size(doc as *const ReaderDocument, page as u32, &mut s);
        if st == ReaderStatus::Ok && !size.is_null() {
            let v: [jfloat; 2] = [s.width, s.height];
            (**env).SetFloatArrayRegion.unwrap()(env, size, 0, 2, v.as_ptr());
        }
        status(st)
    })
}

extern "system" fn page_sizes(env: *mut JNIEnv, _: jclass, doc: jlong, flags: jint, exact_pages: jintArray, sizes: jfloatArray) -> jint {
    guard(ReaderStatus::Internal as jint, || unsafe {
        let n = reader_page_count(doc as *const ReaderDocument) as usize;
        if sizes.is_null() || ((**env).GetArrayLength.unwrap()(env, sizes).max(0) as usize) < n * 2 {
            return status(ReaderStatus::InvalidArgument);
        }
        let first: Vec<u32> = if exact_pages.is_null() {
            Vec::new()
        } else {
            let k = (**env).GetArrayLength.unwrap()(env, exact_pages).max(0) as usize;
            let mut v = vec![0 as jint; k];
            (**env).GetIntArrayRegion.unwrap()(env, exact_pages, 0, k as jint, v.as_mut_ptr());
            v.into_iter().map(|p| p.max(0) as u32).collect()
        };
        let mut out = vec![ReaderSize::default(); n];
        let mut exact = 0u32;
        let st = reader_page_sizes(doc as *const ReaderDocument, flags as u32, first.as_ptr(), first.len(), out.as_mut_ptr(), n, &mut exact);
        if st == ReaderStatus::Ok {
            let flat: Vec<jfloat> = out.iter().flat_map(|s| [s.width, s.height]).collect();
            (**env).SetFloatArrayRegion.unwrap()(env, sizes, 0, flat.len() as jint, flat.as_ptr());
        }
        status(st) | if exact != 0 { 0x10000 } else { 0 }
    })
}

extern "system" fn page_hints(_: *mut JNIEnv, _: jclass, doc: jlong) -> jint {
    unsafe { reader_page_hints(doc as *const ReaderDocument) as jint }
}

extern "system" fn cancel_new(_: *mut JNIEnv, _: jclass) -> jlong {
    reader_cancel_new() as jlong
}

extern "system" fn cancel(_: *mut JNIEnv, _: jclass, c: jlong) {
    unsafe { reader_cancel_cancel(c as *const ReaderCancel) }
}

extern "system" fn cancel_free(_: *mut JNIEnv, _: jclass, c: jlong) {
    unsafe { reader_cancel_free(c as *mut ReaderCancel) }
}

#[allow(clippy::too_many_arguments)]
extern "system" fn render(env: *mut JNIEnv, _: jclass, doc: jlong, page: jint, scale: jfloat, x: jint, y: jint, w: jint, h: jint, pixels: jobject, stride: jint, c: jlong, flags: jint) -> jint {
    guard(ReaderStatus::Internal as jint, || unsafe {
        let Some((p, n)) = direct(env, pixels) else { return status(ReaderStatus::InvalidArgument) };
        if x < 0 || y < 0 || w < 0 || h < 0 || stride < 0 {
            return status(ReaderStatus::InvalidArgument);
        }
        let mut done = 0u32;
        let st = reader_render(doc as *const ReaderDocument, page as u32, scale, x as u32, y as u32, w as u32, h as u32, p, stride as usize, n, c as *const ReaderCancel, flags as u32, &mut done);
        status(st) | rendered_bits(done)
    })
}

/// A render's READER_RENDERED_* flags as the bits above its status.
fn rendered_bits(done: u32) -> jint {
    (if done & READER_RENDERED_TRUNCATED != 0 { 0x10000 } else { 0 }) | if done & READER_RENDERED_SOLID != 0 { 0x20000 } else { 0 }
}

#[cfg(target_os = "android")]
mod bitmap {
    use jni_sys::{JNIEnv, jobject};
    use std::ffi::{c_int, c_void};

    #[repr(C)]
    #[derive(Default)]
    pub struct Info {
        pub width: u32,
        pub height: u32,
        pub stride: u32,
        pub format: i32,
        pub flags: u32,
    }

    /// ANDROID_BITMAP_FORMAT_RGBA_8888: `Bitmap.Config.ARGB_8888`, R, G, B, A in memory.
    pub const RGBA_8888: i32 = 1;

    #[link(name = "jnigraphics")]
    unsafe extern "C" {
        pub fn AndroidBitmap_getInfo(env: *mut JNIEnv, bitmap: jobject, info: *mut Info) -> c_int;
        pub fn AndroidBitmap_lockPixels(env: *mut JNIEnv, bitmap: jobject, pixels: *mut *mut c_void) -> c_int;
        pub fn AndroidBitmap_unlockPixels(env: *mut JNIEnv, bitmap: jobject) -> c_int;
    }
}

#[cfg(target_os = "android")]
#[allow(clippy::too_many_arguments)]
extern "system" fn render_bitmap(env: *mut JNIEnv, _: jclass, doc: jlong, page: jint, scale: jfloat, x: jint, y: jint, w: jint, h: jint, bmp: jobject, c: jlong, flags: jint) -> jint {
    guard(ReaderStatus::Internal as jint, || unsafe {
        if bmp.is_null() || x < 0 || y < 0 || w < 0 || h < 0 {
            return status(ReaderStatus::InvalidArgument);
        }
        let mut info = bitmap::Info::default();
        if bitmap::AndroidBitmap_getInfo(env, bmp, &mut info) != 0 || info.format != bitmap::RGBA_8888 || (w as u32) > info.width || (h as u32) > info.height {
            return status(ReaderStatus::InvalidArgument);
        }
        let mut p: *mut c_void = ptr::null_mut();
        if bitmap::AndroidBitmap_lockPixels(env, bmp, &mut p) != 0 || p.is_null() {
            return status(ReaderStatus::InvalidArgument);
        }
        let mut done = 0u32;
        let cap = info.stride as usize * info.height as usize;
        let st = reader_render(doc as *const ReaderDocument, page as u32, scale, x as u32, y as u32, w as u32, h as u32, p.cast(), info.stride as usize, cap, c as *const ReaderCancel, flags as u32, &mut done);
        bitmap::AndroidBitmap_unlockPixels(env, bmp);
        status(st) | rendered_bits(done)
    })
}

#[allow(clippy::too_many_arguments)]
extern "system" fn thumbnail(env: *mut JNIEnv, _: jclass, doc: jlong, page: jint, max_w: jint, max_h: jint, pixels: jobject, stride: jint, c: jlong, size: jintArray) -> jint {
    guard(ReaderStatus::Internal as jint, || unsafe {
        let Some((p, n)) = direct(env, pixels) else { return status(ReaderStatus::InvalidArgument) };
        if max_w < 0 || max_h < 0 || stride < 0 {
            return status(ReaderStatus::InvalidArgument);
        }
        let (mut w, mut h) = (0u32, 0u32);
        let st = reader_thumbnail(doc as *const ReaderDocument, page as u32, max_w as u32, max_h as u32, p, stride as usize, n, c as *const ReaderCancel, &mut w, &mut h);
        if st == ReaderStatus::Ok && !size.is_null() {
            let v: [jint; 2] = [w as jint, h as jint];
            (**env).SetIntArrayRegion.unwrap()(env, size, 0, 2, v.as_ptr());
        }
        status(st)
    })
}

extern "system" fn text_open(_: *mut JNIEnv, _: jclass, doc: jlong, page: jint) -> jlong {
    guard(0, || unsafe {
        let mut t = ptr::null_mut();
        let s = reader_text_open(doc as *const ReaderDocument, page as u32, &mut t);
        handle(s, t)
    })
}

/// A native giving a view of one of a result's arrays.
macro_rules! views {
    ($($name:ident($ty:ty) => $c:ident;)*) => {$(
        extern "system" fn $name(env: *mut JNIEnv, _: jclass, r: jlong) -> jobject {
            guard(ptr::null_mut(), || unsafe {
                let mut n = 0usize;
                let p = $c(r as *const $ty, &mut n);
                view(env, p, n)
            })
        }
    )*};
}

views! {
    text_chars(ReaderText) => reader_text_chars;
    text_lines(ReaderText) => reader_text_lines;
    text_words(ReaderText) => reader_text_words;
    text_utf8(ReaderText) => reader_text_utf8;
    search_hits(ReaderSearch) => reader_search_hits;
    search_rects(ReaderSearch) => reader_search_rects;
    outline_items(ReaderOutline) => reader_outline_items;
    outline_strings(ReaderOutline) => reader_outline_strings;
    links_items(ReaderLinks) => reader_links_items;
    links_strings(ReaderLinks) => reader_links_strings;
}

extern "system" fn text_range(env: *mut JNIEnv, _: jclass, t: jlong, start: jint, end: jint) -> jstring {
    guard(ptr::null_mut(), || unsafe {
        let t = t as *const ReaderText;
        let (a, b) = (start.max(0) as usize, end.max(0) as usize);
        let n = reader_text_range(t, a, b, ptr::null_mut(), 0);
        let mut buf = vec![0u8; n];
        reader_text_range(t, a, b, buf.as_mut_ptr(), n);
        new_string(env, &String::from_utf8_lossy(&buf))
    })
}

extern "system" fn text_free(_: *mut JNIEnv, _: jclass, t: jlong) {
    unsafe { reader_text_free(t as *mut ReaderText) }
}

#[allow(clippy::too_many_arguments)]
extern "system" fn search(env: *mut JNIEnv, _: jclass, doc: jlong, query: jstring, flags: jint, first: jint, count: jint, max_hits: jint, c: jlong) -> jlong {
    guard(0, || unsafe {
        let Some(q) = string(env, query) else { return handle(ReaderStatus::InvalidArgument, ptr::null_mut::<u8>()) };
        let mut r = ptr::null_mut();
        let s = reader_search(doc as *const ReaderDocument, c_string(&q).as_ptr(), flags as u32, first.max(0) as u32, count.max(0) as u32, max_hits.max(0) as u32, c as *const ReaderCancel, &mut r);
        handle(s, r)
    })
}

extern "system" fn search_free(_: *mut JNIEnv, _: jclass, r: jlong) {
    unsafe { reader_search_free(r as *mut ReaderSearch) }
}

extern "system" fn outline_open(_: *mut JNIEnv, _: jclass, doc: jlong) -> jlong {
    guard(0, || unsafe {
        let mut o = ptr::null_mut();
        let s = reader_outline_open(doc as *const ReaderDocument, &mut o);
        handle(s, o)
    })
}

extern "system" fn outline_free(_: *mut JNIEnv, _: jclass, o: jlong) {
    unsafe { reader_outline_free(o as *mut ReaderOutline) }
}

extern "system" fn links_open(_: *mut JNIEnv, _: jclass, doc: jlong, page: jint) -> jlong {
    guard(0, || unsafe {
        let mut l = ptr::null_mut();
        let s = reader_links_open(doc as *const ReaderDocument, page as u32, &mut l);
        handle(s, l)
    })
}

extern "system" fn links_free(_: *mut JNIEnv, _: jclass, l: jlong) {
    unsafe { reader_links_free(l as *mut ReaderLinks) }
}

extern "system" fn set_memory_budget(_: *mut JNIEnv, _: jclass, bytes: jlong) {
    reader_set_memory_budget(bytes.max(0) as usize)
}

extern "system" fn trim(_: *mut JNIEnv, _: jclass, level: jint) {
    reader_trim(level.max(0) as u32)
}

extern "system" fn selection_new(_: *mut JNIEnv, _: jclass, doc: jlong) -> jlong {
    guard(0, || unsafe {
        let mut sel = ptr::null_mut();
        let s = reader_selection_new(doc as *const ReaderDocument, &mut sel);
        handle(s, sel)
    })
}

extern "system" fn selection_free(_: *mut JNIEnv, _: jclass, sel: jlong) {
    unsafe { reader_selection_free(sel as *mut ReaderSelection) }
}

extern "system" fn selection_start(_: *mut JNIEnv, _: jclass, sel: jlong, page: jint, x: jfloat, y: jfloat, granularity: jint) -> jint {
    guard(ReaderStatus::Internal as jint, || unsafe { status(reader_selection_start(sel as *mut ReaderSelection, page as u32, x, y, granularity as u32)) })
}

extern "system" fn selection_extend(_: *mut JNIEnv, _: jclass, sel: jlong, page: jint, x: jfloat, y: jfloat) -> jint {
    guard(ReaderStatus::Internal as jint, || unsafe { status(reader_selection_extend(sel as *mut ReaderSelection, page as u32, x, y)) })
}

extern "system" fn selection_move(_: *mut JNIEnv, _: jclass, sel: jlong, end: jint, page: jint, x: jfloat, y: jfloat) -> jint {
    guard(ReaderStatus::Internal as jint, || unsafe { status(reader_selection_move(sel as *mut ReaderSelection, end as u32, page as u32, x, y)) })
}

extern "system" fn selection_all(_: *mut JNIEnv, _: jclass, sel: jlong) -> jint {
    guard(ReaderStatus::Internal as jint, || unsafe { status(reader_selection_all(sel as *mut ReaderSelection)) })
}

extern "system" fn selection_clear(_: *mut JNIEnv, _: jclass, sel: jlong) {
    unsafe { reader_selection_clear(sel as *mut ReaderSelection) }
}

extern "system" fn selection_range(env: *mut JNIEnv, _: jclass, sel: jlong, range: jintArray) -> jint {
    guard(0, || unsafe {
        let mut r = ReaderSelectionRange::default();
        let some = reader_selection_range(sel as *const ReaderSelection, &mut r);
        if !range.is_null() {
            let v: [jint; 4] = [r.start_page, r.start_index, r.end_page, r.end_index].map(|x| x.min(i32::MAX as u32) as jint);
            (**env).SetIntArrayRegion.unwrap()(env, range, 0, 4, v.as_ptr());
        }
        some as jint
    })
}

extern "system" fn selection_rects(_: *mut JNIEnv, _: jclass, sel: jlong, first: jint, count: jint) -> jlong {
    guard(0, || unsafe {
        let mut r = ptr::null_mut();
        let s = reader_selection_rects(sel as *const ReaderSelection, first.max(0) as u32, count.max(0) as u32, &mut r);
        handle(s, r)
    })
}

extern "system" fn selection_text(env: *mut JNIEnv, _: jclass, sel: jlong) -> jstring {
    guard(ptr::null_mut(), || unsafe {
        let mut t = ptr::null_mut();
        let s = reader_selection_text(sel as *const ReaderSelection, &mut t);
        if handle(s, t) == 0 {
            return ptr::null_mut();
        }
        let mut n = 0;
        let p = reader_string_utf8(t, &mut n);
        let out = new_string(env, &String::from_utf8_lossy(std::slice::from_raw_parts(p, n)));
        reader_string_free(t);
        out
    })
}

fn method(name: &'static CStr, sig: &'static CStr, f: *mut c_void) -> JNINativeMethod {
    JNINativeMethod { name: name.as_ptr().cast_mut(), signature: sig.as_ptr().cast_mut(), fnPtr: f }
}

#[unsafe(no_mangle)]
pub extern "system" fn JNI_OnLoad(vm: *mut JavaVM, _reserved: *mut c_void) -> jint {
    guard(JNI_ERR, || unsafe {
        let mut env: *mut JNIEnv = ptr::null_mut();
        if (**vm).GetEnv.unwrap()(vm, ptr::addr_of_mut!(env).cast(), JNI_VERSION_1_6) != JNI_OK {
            return JNI_ERR;
        }
        let class = (**env).FindClass.unwrap()(env, CLASS.as_ptr());
        if class.is_null() {
            return JNI_ERR;
        }
        let methods = [
            method(c"abiVersion", c"()I", abi_version as *mut c_void),
            method(c"lastStatus", c"()I", last_status as *mut c_void),
            method(c"lastError", c"()Ljava/lang/String;", last_error as *mut c_void),
            method(c"openPath", c"(Ljava/lang/String;[B)J", open_path as *mut c_void),
            method(c"openBytes", c"(Ljava/nio/ByteBuffer;[B)J", open_bytes as *mut c_void),
            method(c"openFd", c"(I[B)J", open_fd as *mut c_void),
            method(c"close", c"(J)V", close as *mut c_void),
            method(c"pageCount", c"(J)I", page_count as *mut c_void),
            method(c"pageSize", c"(JI[F)I", page_size as *mut c_void),
            method(c"pageSizes", c"(JI[I[F)I", page_sizes as *mut c_void),
            method(c"pageHints", c"(J)I", page_hints as *mut c_void),
            method(c"cancelNew", c"()J", cancel_new as *mut c_void),
            method(c"cancel", c"(J)V", cancel as *mut c_void),
            method(c"cancelFree", c"(J)V", cancel_free as *mut c_void),
            method(c"render", c"(JIFIIIILjava/nio/ByteBuffer;IJI)I", render as *mut c_void),
            method(c"thumbnail", c"(JIIILjava/nio/ByteBuffer;IJ[I)I", thumbnail as *mut c_void),
            method(c"textOpen", c"(JI)J", text_open as *mut c_void),
            method(c"textChars", c"(J)Ljava/nio/ByteBuffer;", text_chars as *mut c_void),
            method(c"textLines", c"(J)Ljava/nio/ByteBuffer;", text_lines as *mut c_void),
            method(c"textWords", c"(J)Ljava/nio/ByteBuffer;", text_words as *mut c_void),
            method(c"textUtf8", c"(J)Ljava/nio/ByteBuffer;", text_utf8 as *mut c_void),
            method(c"textRange", c"(JII)Ljava/lang/String;", text_range as *mut c_void),
            method(c"textFree", c"(J)V", text_free as *mut c_void),
            method(c"search", c"(JLjava/lang/String;IIIIJ)J", search as *mut c_void),
            method(c"searchHits", c"(J)Ljava/nio/ByteBuffer;", search_hits as *mut c_void),
            method(c"searchRects", c"(J)Ljava/nio/ByteBuffer;", search_rects as *mut c_void),
            method(c"searchFree", c"(J)V", search_free as *mut c_void),
            method(c"outlineOpen", c"(J)J", outline_open as *mut c_void),
            method(c"outlineItems", c"(J)Ljava/nio/ByteBuffer;", outline_items as *mut c_void),
            method(c"outlineStrings", c"(J)Ljava/nio/ByteBuffer;", outline_strings as *mut c_void),
            method(c"outlineFree", c"(J)V", outline_free as *mut c_void),
            method(c"linksOpen", c"(JI)J", links_open as *mut c_void),
            method(c"linksItems", c"(J)Ljava/nio/ByteBuffer;", links_items as *mut c_void),
            method(c"linksStrings", c"(J)Ljava/nio/ByteBuffer;", links_strings as *mut c_void),
            method(c"linksFree", c"(J)V", links_free as *mut c_void),
            method(c"setMemoryBudget", c"(J)V", set_memory_budget as *mut c_void),
            method(c"trim", c"(I)V", trim as *mut c_void),
            method(c"selectionNew", c"(J)J", selection_new as *mut c_void),
            method(c"selectionFree", c"(J)V", selection_free as *mut c_void),
            method(c"selectionStart", c"(JIFFI)I", selection_start as *mut c_void),
            method(c"selectionExtend", c"(JIFF)I", selection_extend as *mut c_void),
            method(c"selectionMove", c"(JIIFF)I", selection_move as *mut c_void),
            method(c"selectionAll", c"(J)I", selection_all as *mut c_void),
            method(c"selectionClear", c"(J)V", selection_clear as *mut c_void),
            method(c"selectionRange", c"(J[I)I", selection_range as *mut c_void),
            method(c"selectionRects", c"(JII)J", selection_rects as *mut c_void),
            method(c"selectionText", c"(J)Ljava/lang/String;", selection_text as *mut c_void),
        ];
        #[cfg(target_os = "android")]
        let methods = {
            let mut m = methods.to_vec();
            m.push(method(c"renderBitmap", c"(JIFIIIILandroid/graphics/Bitmap;JI)I", render_bitmap as *mut c_void));
            m
        };
        if (**env).RegisterNatives.unwrap()(env, class, methods.as_ptr(), methods.len() as jint) != JNI_OK {
            return JNI_ERR;
        }
        JNI_VERSION_1_6
    })
}
