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
//! - strings cross as UTF-16 (`GetStringChars`, `NewString`): Java's "modified UTF-8" isn't UTF-8
//!   for characters past the Basic Multilingual Plane.
//!
//! The Kotlin side:
//!
//! ```text
//! package reader.ffi
//! object Native {
//!     init { System.loadLibrary("derringer") }
//!     external fun abiVersion(): Int
//!     external fun lastStatus(): Int
//!     external fun lastError(): String
//!     external fun openPath(path: String, password: String?): Long
//!     external fun openBytes(data: ByteBuffer, password: String?): Long   // direct
//!     external fun openFd(fd: Int, password: String?): Long   // ParcelFileDescriptor.fd
//!     external fun close(doc: Long)
//!     external fun pageCount(doc: Long): Int
//!     external fun pageSize(doc: Long, page: Int, size: FloatArray): Int  // [width, height]
//!     external fun cancelNew(): Long
//!     external fun cancel(cancel: Long)
//!     external fun cancelFree(cancel: Long)
//!     // status, | 0x10000 when the render was cut short (READER_RENDERED_TRUNCATED)
//!     external fun render(doc: Long, page: Int, scale: Float, x: Int, y: Int, width: Int, height: Int,
//!                         pixels: ByteBuffer, stride: Int, cancel: Long, flags: Int): Int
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
//! }
//! ```
//!
//! Calls take a `JNIEnv` (no `@CriticalNative`): every one is coarse, so its few tens of
//! nanoseconds are nothing next to its work.

use crate::*;
use jni_sys::{JNI_ERR, JNI_OK, JNI_VERSION_1_6, JNIEnv, JNINativeMethod, JavaVM, jclass, jfloat, jfloatArray, jint, jintArray, jlong, jobject, jstring};
use std::cell::Cell;
use std::ffi::c_void;
use std::ptr;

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

extern "system" fn open_path(env: *mut JNIEnv, _: jclass, path: jstring, password: jstring) -> jlong {
    guard(0, || unsafe {
        let Some(p) = string(env, path) else { return handle(ReaderStatus::InvalidArgument, ptr::null_mut::<u8>()) };
        let pw = string(env, password).map(|s| c_string(&s));
        let mut d = ptr::null_mut();
        let s = reader_open_path(c_string(&p).as_ptr(), pw.as_ref().map_or(ptr::null(), |c| c.as_ptr()), &mut d);
        handle(s, d)
    })
}

extern "system" fn open_bytes(env: *mut JNIEnv, _: jclass, data: jobject, password: jstring) -> jlong {
    guard(0, || unsafe {
        let Some((p, n)) = direct(env, data) else { return handle(ReaderStatus::InvalidArgument, ptr::null_mut::<u8>()) };
        let pw = string(env, password).map(|s| c_string(&s));
        let mut d = ptr::null_mut();
        let s = reader_open_bytes(p, n, pw.as_ref().map_or(ptr::null(), |c| c.as_ptr()), &mut d);
        handle(s, d)
    })
}

extern "system" fn open_fd(env: *mut JNIEnv, _: jclass, fd: jint, password: jstring) -> jlong {
    guard(0, || unsafe {
        let pw = string(env, password).map(|s| c_string(&s));
        let mut d = ptr::null_mut();
        let s = reader_open_fd(fd, pw.as_ref().map_or(ptr::null(), |c| c.as_ptr()), &mut d);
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
        status(st) | if done & READER_RENDERED_TRUNCATED != 0 { 0x10000 } else { 0 }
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
            method(c"openPath", c"(Ljava/lang/String;Ljava/lang/String;)J", open_path as *mut c_void),
            method(c"openBytes", c"(Ljava/nio/ByteBuffer;Ljava/lang/String;)J", open_bytes as *mut c_void),
            method(c"openFd", c"(ILjava/lang/String;)J", open_fd as *mut c_void),
            method(c"close", c"(J)V", close as *mut c_void),
            method(c"pageCount", c"(J)I", page_count as *mut c_void),
            method(c"pageSize", c"(JI[F)I", page_size as *mut c_void),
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
        ];
        if (**env).RegisterNatives.unwrap()(env, class, methods.as_ptr(), methods.len() as jint) != JNI_OK {
            return JNI_ERR;
        }
        JNI_VERSION_1_6
    })
}
