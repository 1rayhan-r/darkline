//! Stamps through the C interface: the library of one's own (kept in a folder the app gives, one
//! per device, the same on every platform), each stamp drawn for its picture, and placing one as
//! a `/Stamp` annotation (one undo step, journaled) or turning one already placed.
//!
//! A stamp is named by a key: a standard stamp's id (`approved`, `rejected`, `draft`, `final`,
//! `confidential`, `received`, `reviewed`, `for-comment`) or a library stamp's id. Its fields are
//! filled in from a `ReaderStampFill` in the app's language: the standard stamp's word, the
//! person's name and the date as that language writes it; the page and page count come from
//! where it's placed.

use super::*;
use reader_ops::edit::stamps::{self, Border, Design, Fill, Library, Standard};
use std::ffi::c_char;
use std::sync::Mutex;

/// The stamps one has made, and the name standard stamps carry: reader_stamps_open. Opaque.
pub struct ReaderStamps {
    lib: Mutex<Library>,
}

/// A library stamp's kind (reader_stamps_kind).
pub const READER_STAMP_WORDS: u32 = 1;
pub const READER_STAMP_IMAGE: u32 = 2;

/// A text stamp's frame (reader_stamps_add_words).
pub const READER_STAMP_BORDER_NONE: u32 = 0;
pub const READER_STAMP_BORDER_BOX: u32 = 1;
pub const READER_STAMP_BORDER_DOUBLE: u32 = 2;

/// What a stamp's fields hold, in the app's language (each UTF-8, may be null: empty): a
/// standard stamp's word ("Approved", "Genehmigt"), the person's name, the date as the language
/// writes it.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ReaderStampFill {
    pub word: *const c_char,
    pub name: *const c_char,
    pub date: *const c_char,
}

unsafe fn lib<'a>(l: *const ReaderStamps) -> Result<std::sync::MutexGuard<'a, Library>, Fail> {
    // SAFETY: a library from reader_stamps_open, not yet freed.
    let l = unsafe { l.as_ref() }.ok_or_else(|| bad("no stamps"))?;
    Ok(l.lib.lock().unwrap_or_else(|p| p.into_inner()))
}

unsafe fn fill_of(f: *const ReaderStampFill, page: usize, pages: usize) -> Result<Fill, Fail> {
    // SAFETY: the caller's record, read once; its strings during the call.
    let f = unsafe { f.as_ref() };
    let s = |p: Option<*const c_char>, what: &str| -> Result<String, Fail> { Ok(unsafe { text_arg(p.unwrap_or(std::ptr::null()), what) }?.unwrap_or("").chars().take(200).collect()) };
    Ok(Fill { word: s(f.map(|f| f.word), "the word")?, name: s(f.map(|f| f.name), "the name")?, date: s(f.map(|f| f.date), "the date")?, page, pages })
}

/// Stamp `key`'s design and label.
fn design_of(l: &Library, key: &str) -> Result<(Design, String), Fail> {
    if let Some(s) = Standard::from_id(key) {
        return Ok((Design::Standard(s), String::new()));
    }
    l.get(key).map(|s| (s.design.clone(), s.label.clone())).ok_or_else(|| bad(&format!("no stamp \"{key}\"")))
}

/// Copy `s` into `buf` (up to `capacity` bytes); its whole length.
unsafe fn give(s: &str, buf: *mut u8, capacity: usize) -> usize {
    if !buf.is_null() {
        // SAFETY: `capacity` writable bytes at `buf`, the caller's.
        unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), buf, s.len().min(capacity)) };
    }
    s.len()
}

/// Open the library in `dir` (UTF-8: a folder of the app's own; made when a stamp is first
/// kept). Free it with reader_stamps_free.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_stamps_open(dir: *const c_char, stamps: *mut *mut ReaderStamps) -> ReaderStatus {
    call(|| unsafe {
        let dir = text_arg(dir, "the folder")?.filter(|d| !d.is_empty()).ok_or_else(|| bad("no folder"))?;
        let l = Library::open(std::path::Path::new(dir));
        out(stamps, Box::into_raw(Box::new(ReaderStamps { lib: Mutex::new(l) })))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_stamps_free(stamps: *mut ReaderStamps) {
    if !stamps.is_null() {
        // SAFETY: from reader_stamps_open, freed once.
        drop(unsafe { Box::from_raw(stamps) });
    }
}

/// How many stamps the library has.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_stamps_count(stamps: *const ReaderStamps) -> usize {
    get(0, || unsafe { lib(stamps).map(|l| l.stamps.len()).unwrap_or(0) })
}

/// Stamp `index`'s id (what reader_stamps_render and reader_edit_place_stamp take), UTF-8 into
/// `buf` up to `capacity` bytes; its whole length (0: no such stamp).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_stamps_id(stamps: *const ReaderStamps, index: usize, buf: *mut u8, capacity: usize) -> usize {
    get(0, || unsafe { lib(stamps).ok().and_then(|l| l.stamps.get(index).map(|s| give(&s.id, buf, capacity))).unwrap_or(0) })
}

/// Stamp `index`'s label (what the person called it), as reader_stamps_id.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_stamps_label(stamps: *const ReaderStamps, index: usize, buf: *mut u8, capacity: usize) -> usize {
    get(0, || unsafe { lib(stamps).ok().and_then(|l| l.stamps.get(index).map(|s| give(&s.label, buf, capacity))).unwrap_or(0) })
}

/// Stamp `index`'s kind: READER_STAMP_WORDS or IMAGE (0: no such stamp).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_stamps_kind(stamps: *const ReaderStamps, index: usize) -> u32 {
    get(0, || unsafe {
        lib(stamps).ok().and_then(|l| l.stamps.get(index).map(|s| match s.design {
            Design::Words { .. } => READER_STAMP_WORDS,
            Design::Image { .. } => READER_STAMP_IMAGE,
            Design::Standard(_) => 0,
        })).unwrap_or(0)
    })
}

/// The name standard stamps carry (Settings), as reader_stamps_id.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_stamps_name(stamps: *const ReaderStamps, buf: *mut u8, capacity: usize) -> usize {
    get(0, || unsafe { lib(stamps).map(|l| give(&l.name, buf, capacity)).unwrap_or(0) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_stamps_set_name(stamps: *const ReaderStamps, name: *const c_char) -> ReaderStatus {
    call(|| unsafe {
        let name = text_arg(name, "the name")?.unwrap_or("");
        lib(stamps)?.set_name(name).map_err(Fail::from)
    })
}

/// Keep a stamp of words: `text` (UTF-8; `{date}`, `{name}`, `{page}` and `{pages}` filled in
/// when placed, lines after the first smaller), `color` RGB 0..1, `border` READER_STAMP_BORDER_*,
/// called `label` (may be null: its first words). It goes last.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_stamps_add_words(stamps: *const ReaderStamps, label: *const c_char, text: *const c_char, color: *const f32, border: u32) -> ReaderStatus {
    call(|| unsafe {
        let words = text_arg(text, "the words")?.unwrap_or("");
        if words.len() > 2000 {
            return Err(bad("too many words for a stamp"));
        }
        let c = if color.is_null() { stamps::GREEN } else { [*color, *color.add(1), *color.add(2)] };
        finite(&c)?;
        let border = match border {
            READER_STAMP_BORDER_NONE => Border::None,
            READER_STAMP_BORDER_BOX => Border::Box,
            READER_STAMP_BORDER_DOUBLE => Border::Double,
            _ => return Err(bad("not a border")),
        };
        let label = text_arg(label, "the label")?.unwrap_or("");
        lib(stamps)?.add(label, Design::Words { text: words.to_string(), color: c.map(|v| v.clamp(0.0, 1.0)), border }).map(|_| ()).map_err(Fail::from)
    })
}

/// Keep an image stamp from `len` bytes at `data`: a PNG, a JPEG or a PDF (its first page);
/// `paper_out` takes the paper out (a photo or scan of a seal), else its own transparency is kept;
/// drawn at `opacity` (0.05..1); called `label`. It goes last.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_stamps_add_image(stamps: *const ReaderStamps, label: *const c_char, data: *const u8, len: usize, paper_out: bool, opacity: f32) -> ReaderStatus {
    call(|| unsafe {
        if data.is_null() || len == 0 || len > 40 << 20 {
            return Err(bad("no image"));
        }
        finite(&[opacity])?;
        // SAFETY: `len` bytes at `data`, the caller's, read during the call.
        let bytes = std::slice::from_raw_parts(data, len);
        let design = stamps::image_design("stamp", bytes, paper_out, opacity)?;
        let label = text_arg(label, "the label")?.unwrap_or("");
        lib(stamps)?.add(label, design).map(|_| ()).map_err(Fail::from)
    })
}

/// Forget library stamp `id` (UTF-8).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_stamps_remove(stamps: *const ReaderStamps, id: *const c_char) -> ReaderStatus {
    call(|| unsafe {
        let id = text_arg(id, "the id")?.ok_or_else(|| bad("no id"))?;
        lib(stamps)?.remove(id).map_err(Fail::from)
    })
}

/// Write the library's stamps into one file at `path` (UTF-8), to import on another device.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_stamps_export(stamps: *const ReaderStamps, path: *const c_char) -> ReaderStatus {
    call(|| unsafe {
        let p = text_arg(path, "the path")?.ok_or_else(|| bad("no path"))?;
        lib(stamps)?.export(std::path::Path::new(p)).map_err(Fail::from)
    })
}

/// Add the stamps in an exported file at `path` (those already here skipped); `added` (may be
/// null) gets how many.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_stamps_import(stamps: *const ReaderStamps, path: *const c_char, added: *mut u32) -> ReaderStatus {
    call(|| unsafe {
        let p = text_arg(path, "the path")?.ok_or_else(|| bad("no path"))?;
        let n = lib(stamps)?.import(std::path::Path::new(p)).map_err(Fail::from)?;
        if let Some(a) = added.as_mut() {
            *a = n.min(u32::MAX as usize) as u32;
        }
        Ok(())
    })
}

/// Stamp `key` with its fields filled in, drawn `height` pixels tall into `pixels` (RGBA,
/// premultiplied, transparent around it; rows `stride` bytes apart, `capacity` bytes in all, at
/// most `max_width` pixels wide: scaled down to fit). `width` and `out_height` get its size.
/// `pixels` null: just the size.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn reader_stamps_render(stamps: *const ReaderStamps, key: *const c_char, fill: *const ReaderStampFill, height: u32, max_width: u32, pixels: *mut u8, stride: usize, capacity: usize, width: *mut u32, out_height: *mut u32) -> ReaderStatus {
    call(|| unsafe {
        let key = text_arg(key, "the stamp")?.ok_or_else(|| bad("no stamp"))?;
        if height == 0 || height > 2048 || max_width == 0 || max_width > 4096 {
            return Err(bad("a stamp's picture is 1 to 2048 pixels tall and 1 to 4096 wide"));
        }
        let (design, _) = design_of(&*lib(stamps)?, key)?;
        let look = stamps::resolve(&design, &fill_of(fill, 1, 1)?);
        let size = stamps::draw(&look)?.size;
        let h = (height as f32).min(max_width as f32 * size[1] / size[0]).max(1.0) as u32;
        let (w, h, data) = stamps::render(&look, h)?;
        if let Some(o) = width.as_mut() {
            *o = w;
        }
        if let Some(o) = out_height.as_mut() {
            *o = h;
        }
        if pixels.is_null() {
            return Ok(());
        }
        let dst = buffer(pixels, stride, capacity, w, h)?;
        let row = w as usize * 4;
        for y in 0..h as usize {
            dst[y * stride..y * stride + row].copy_from_slice(&data[y * row..(y + 1) * row]);
        }
        Ok(())
    })
}

/// Place stamp `key` on page `page`, centred on `x, y` (page space), `width` points wide
/// before it's turned `angle` degrees clockwise, its fields filled in from `fill` (its page and
/// the page count from where it goes); its author the fill's name. One undo step; the annotation
/// is reader_edit_last_added's.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn reader_edit_place_stamp(edit: *mut ReaderEdit, stamps: *const ReaderStamps, key: *const c_char, fill: *const ReaderStampFill, page: u32, x: f32, y: f32, width: f32, angle: f32, state: *mut ReaderEditState) -> ReaderStatus {
    call(|| unsafe {
        let key = text_arg(key, "the stamp")?.ok_or_else(|| bad("no stamp"))?;
        finite(&[x, y, width, angle])?;
        if !(4.0..=5000.0).contains(&width) {
            return Err(bad("a stamp is 4 to 5000 points wide"));
        }
        let (design, label) = design_of(&*lib(stamps)?, key)?;
        session(edit, state, |s| {
            let p = s.page(page)?;
            let fill = fill_of(fill, p + 1, s.doc.page_count())?;
            let author = fill.name.clone();
            let look = stamps::resolve(&design, &fill).labelled(&label);
            let (id, date) = annots::stamp();
            s.apply(vec![Op::AddStamp { page: p, center: [x as f64, y as f64], width: width as f64, angle: angle as f64, look, author, id, date }])
        })
    })
}

/// Turn stamp `id` of page `page` (READER_ANNOT_TURNABLE) to `angle` degrees clockwise, about
/// its centre, its size kept. One undo step.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_turn_stamp(edit: *mut ReaderEdit, page: u32, id: u64, angle: f32, state: *mut ReaderEditState) -> ReaderStatus {
    call(|| unsafe {
        finite(&[angle])?;
        session(edit, state, |s| {
            let page = s.page(page)?;
            let a = s.annot(page, id)?;
            s.apply(vec![Op::TurnStamp { page, annot: a.annot, angle: (angle as f64).rem_euclid(360.0), date: annots::stamp().1 }])
        })
    })
}

/// A stamp placed here (reader_edit_stamp_info).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ReaderStampInfo {
    /// Degrees clockwise.
    pub angle: f32,
    /// Its size before it's scaled and turned, in its own points: its shape, to keep when resized.
    pub width: f32,
    pub height: f32,
    /// 0.05 to 1.
    pub opacity: f32,
    /// Whether reader_stamps_add_placed keeps it (words of one's own or an image, not a standard
    /// stamp).
    pub keepable: bool,
}

/// What stamp `id` of page `page` is now, into `info`: false when it isn't a stamp placed here.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_stamp_info(edit: *const ReaderEdit, page: u32, id: u64, info: *mut ReaderStampInfo) -> bool {
    let found = unsafe {
        session(edit, std::ptr::null_mut(), |s| {
            let page = s.page(page)?;
            let a = s.annot(page, id)?;
            stamps::placed(&s.doc, a.annot).ok_or_else(|| bad("not a stamp"))
        })
    };
    let Ok(p) = found else { return false };
    // SAFETY: when not null, the caller's to write.
    if let Some(o) = unsafe { info.as_mut() } {
        *o = ReaderStampInfo { angle: p.angle as f32, width: p.size[0] as f32, height: p.size[1] as f32, opacity: p.opacity as f32, keepable: p.keepable };
    }
    true
}

/// Draw stamp `id` of page `page` at `opacity` (0.05 to 1). One undo step.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_stamp_opacity(edit: *mut ReaderEdit, page: u32, id: u64, opacity: f32, state: *mut ReaderEditState) -> ReaderStatus {
    call(|| unsafe {
        finite(&[opacity])?;
        if !(0.05..=1.0).contains(&opacity) {
            return Err(bad("a stamp's opacity is 0.05 to 1"));
        }
        session(edit, state, |s| {
            let page = s.page(page)?;
            let a = s.annot(page, id)?;
            s.apply(vec![Op::StampOpacity { page, annot: a.annot, opacity: opacity as f64, date: annots::stamp().1 }])
        })
    })
}

/// Keep stamp `id` of page `page` in the library (Save to my stamps; reader_edit_stamp_info's
/// `keepable`), called `label` (may be null: its first words). It goes last.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_stamps_add_placed(stamps: *const ReaderStamps, edit: *const ReaderEdit, page: u32, id: u64, label: *const c_char) -> ReaderStatus {
    call(|| unsafe {
        let (design, words) = session(edit, std::ptr::null_mut(), |s| {
            let page = s.page(page)?;
            let a = s.annot(page, id)?;
            let design = stamps::design_of_placed(&s.doc, a.annot).ok_or_else(|| bad("only words of one's own or an image stamp placed here are kept"))?;
            Ok((design, stamps::words_of(&s.doc, a.annot)))
        })?;
        // No label: the name it was placed with (an image's, in the app's language), or its first words.
        let label = match text_arg(label, "the label")?.filter(|l| !l.trim().is_empty()) {
            Some(l) => l.to_string(),
            None => words.split(", ").next().unwrap_or("").chars().take(40).collect(),
        };
        lib(stamps)?.add(&label, design).map(|_| ()).map_err(Fail::from)
    })
}
