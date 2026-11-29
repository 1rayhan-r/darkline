//! Editing through the C interface: one edit session per document over reader-ops' operations,
//! the desktop's own (`EditDoc`, `Op`, the recovery journal, undo and redo, the save policy), so
//! both apps edit as the desktop does.
//!
//! - A session (`reader_edit_begin`) opens the document's file again for editing, and journals its
//!   unsaved operations in the app's folder after each change (the desktop's journal format), so a
//!   crash loses none: the next session on the same file offers them (`reader_edit_recoverable`).
//! - Every change (an operation, undo, redo, recovery, a save) gives a `ReaderEditState` and what it
//!   redrew: `reader_edit_dirty` (page rectangles, or whole pages) and, when pages moved or changed
//!   size, `reader_edit_page_map`. The document as edited is a new document handle
//!   (`reader_edit_document`): keep showing the old one's tiles, render the dirty ones from the
//!   new, and swap each as it lands, so nothing flickers.
//! - Annotations: highlight, underline and strike-through from a selection; ink (pressure for a
//!   pencil or stylus), notes, rectangles, arrows and text boxes; listed, hit-tested, moved,
//!   resized, restyled and deleted. Page space throughout, as everywhere in this interface.
//! - Saves: in place (an incremental update where the file allows it, else rewritten; checked
//!   before anything is replaced; encrypted files stay encrypted) to the path the document was
//!   opened from or a descriptor open for writing on it, or to a new file.
//!
//! Further edits (form filling, signing, page operations, scanned pages) are further
//! `reader_edit_*` calls of the same shape: a change, its state and what it redrew.

use crate::*;
use std::sync::Mutex;

/// Annotation kinds (`ReaderAnnot::kind`, and what reader_edit_mark_selection and
/// reader_edit_add_shape make). OTHER: one this interface doesn't edit (a link, a form widget, a
/// stamp): it can be deleted, not changed.
pub const READER_MARKUP_OTHER: u32 = 0;
pub const READER_MARKUP_HIGHLIGHT: u32 = 1;
pub const READER_MARKUP_UNDERLINE: u32 = 2;
pub const READER_MARKUP_STRIKE: u32 = 3;
pub const READER_MARKUP_NOTE: u32 = 4;
pub const READER_MARKUP_INK: u32 = 5;
pub const READER_MARKUP_SQUARE: u32 = 6;
pub const READER_MARKUP_ARROW: u32 = 7;
pub const READER_MARKUP_TEXT_BOX: u32 = 8;

/// What can be done to an annotation (`ReaderAnnot::abilities`): move it, resize it (its
/// rectangle stretched to another), restyle it (colour, opacity, width, a note's or text box's
/// text). Text marks belong to their text: restyled only. Any annotation can be deleted.
pub const READER_ANNOT_MOVABLE: u32 = 1;
pub const READER_ANNOT_RESIZABLE: u32 = 2;
pub const READER_ANNOT_RESTYLABLE: u32 = 4;

/// An edit session. Opaque; its calls are serialised (one at a time, from any thread), each may
/// block (it writes the journal): off the main thread.
pub struct ReaderEdit {
    #[allow(dead_code)]
    session: Mutex<Session>,
}

pub(crate) struct Session {}

/// A session's state after a change.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReaderEditState {
    /// Changes with every change.
    pub revision: u64,
    pub page_count: u32,
    /// 1 when the last change added, removed, moved or resized pages: lay out again, carrying
    /// pages over by reader_edit_page_map.
    pub pages_moved: u32,
    pub can_undo: u32,
    pub can_redo: u32,
    /// 1 while there are edits not saved.
    pub unsaved: u32,
    /// 1 when the unsaved edits are journaled (not for an encrypted document, whose edits would
    /// lie in the clear; nor without a journal folder).
    pub journaled: u32,
}

/// What a change redrew: a rectangle of page `page` (page space), or the whole page (`whole` 1).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReaderDirty {
    pub page: u32,
    pub whole: u32,
    pub rect: ReaderRect,
}

/// How a markup looks: RGB 0..1, opacity 0..1 (highlights are usually translucent), and width:
/// the line's in points for ink, rectangles and arrows, the text's size for a text box (text
/// marks take theirs from the text).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReaderMarkupStyle {
    pub color: [f32; 3],
    pub opacity: f32,
    pub width: f32,
}

/// A point of an ink stroke: page space, and the pen's pressure 0..1 (1 for full width, as for a
/// finger or a mouse); the stroke's width there is the style's times it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReaderInkPoint {
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
}

/// An annotation on a page: its id (for the calls that change it; stable through undo and redo),
/// READER_MARKUP_* kind, READER_ANNOT_* abilities, rectangle (page space), style, and text (a
/// note's or text box's: `text_len` bytes at `text_offset` of the strings).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReaderAnnot {
    pub id: u64,
    pub kind: u32,
    pub abilities: u32,
    pub rect: ReaderRect,
    pub style: ReaderMarkupStyle,
    pub text_offset: u32,
    pub text_len: u32,
}

/// A page's annotations. Opaque.
pub struct ReaderAnnots {
    items: Vec<ReaderAnnot>,
    strings: Vec<u8>,
}

/// How a save went: `incremental` 1 when an update was appended (the file's bytes before it
/// untouched), 0 when the file was written whole; its size in bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReaderSaveReport {
    pub incremental: u32,
    pub bytes: u64,
}

fn todo() -> Result<(), Fail> {
    Err(Fail(ReaderStatus::Unsupported, "not yet".into()))
}

/// Begin editing `document` (opened from a path or a file descriptor; READER_STATUS_UNSUPPORTED
/// for one opened from bytes): its file is read again for the edits, with the password as
/// reader_open_path takes it (not kept). `journal_dir` (UTF-8, may be null: no journal) is a
/// folder of the app's own for recovery journals; `key` (may be null: the path it was opened
/// from) names the document across launches there, as its URI does on Android. Free the session
/// with reader_edit_end; the document handle may be closed before it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_begin(document: *const ReaderDocument, password: *const u8, password_len: usize, journal_dir: *const c_char, key: *const c_char, edit: *mut *mut ReaderEdit) -> ReaderStatus {
    let _ = (document, password, password_len, journal_dir, key, edit);
    call(todo)
}

/// End a session (null does nothing). Unsaved edits stay journaled for the next session on the
/// file to offer; reader_edit_discard first to drop them.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_end(edit: *mut ReaderEdit) {
    if !edit.is_null() {
        // SAFETY: from reader_edit_begin, ended once.
        let _ = catch_unwind(AssertUnwindSafe(|| drop(unsafe { Box::from_raw(edit) })));
    }
}

/// How many edits a journal holds for the document as it is now, from a session that ended
/// without saving them (a crash, a kill): offer to restore them (reader_edit_recover) or drop
/// them (reader_edit_discard). 0 when none, or when the file changed since.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_recoverable(edit: *const ReaderEdit) -> u32 {
    let _ = edit;
    0
}

/// Apply the journaled edits (reader_edit_recoverable), as unsaved edits that can be undone.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_recover(edit: *mut ReaderEdit, state: *mut ReaderEditState) -> ReaderStatus {
    let _ = (edit, state);
    call(todo)
}

/// Drop every unsaved edit, and the journal (recovered or not).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_discard(edit: *mut ReaderEdit, state: *mut ReaderEditState) -> ReaderStatus {
    let _ = (edit, state);
    call(todo)
}

/// The session's state now.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_state(edit: *const ReaderEdit, state: *mut ReaderEditState) -> ReaderStatus {
    let _ = (edit, state);
    call(todo)
}

/// The document as edited now: a new handle (close it), to render and read as any other. Text,
/// search and selections work on it; editing it starts no second session.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_document(edit: *const ReaderEdit, document: *mut *mut ReaderDocument) -> ReaderStatus {
    let _ = (edit, document);
    call(todo)
}

/// What the last change redrew, valid until the session's next call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_dirty(edit: *const ReaderEdit, count: *mut usize) -> *const ReaderDirty {
    let _ = (edit, count);
    std::ptr::null()
}

/// For each page now, the page it was before the last change (-1: new), valid until the
/// session's next call: what to carry over when pages moved (ReaderEditState::pages_moved).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_page_map(edit: *const ReaderEdit, count: *mut usize) -> *const i32 {
    let _ = (edit, count);
    std::ptr::null()
}

/// Undo the last step (a selection marked over several pages is one).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_undo(edit: *mut ReaderEdit, state: *mut ReaderEditState) -> ReaderStatus {
    let _ = (edit, state);
    call(todo)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_redo(edit: *mut ReaderEdit, state: *mut ReaderEditState) -> ReaderStatus {
    let _ = (edit, state);
    call(todo)
}

/// Mark `selection`'s text (READER_MARKUP_HIGHLIGHT, UNDERLINE or STRIKE): one annotation per
/// page it covers, a rectangle per line, one step to undo. The selection may be of the session's
/// document or of the one it began from (same pages).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_mark_selection(edit: *mut ReaderEdit, selection: *const ReaderSelection, kind: u32, style: *const ReaderMarkupStyle, state: *mut ReaderEditState) -> ReaderStatus {
    let _ = (edit, selection, kind, style, state);
    call(todo)
}

/// Add ink to page `page`: `strokes` strokes, stroke i the next `stroke_lengths[i]` of `points`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_add_ink(edit: *mut ReaderEdit, page: u32, points: *const ReaderInkPoint, stroke_lengths: *const u32, strokes: usize, style: *const ReaderMarkupStyle, state: *mut ReaderEditState) -> ReaderStatus {
    let _ = (edit, page, points, stroke_lengths, strokes, style, state);
    call(todo)
}

/// Add a note to page `page`, its icon's top-left at `x, y`, saying `text` (UTF-8, may be null).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_add_note(edit: *mut ReaderEdit, page: u32, x: f32, y: f32, text: *const c_char, style: *const ReaderMarkupStyle, state: *mut ReaderEditState) -> ReaderStatus {
    let _ = (edit, page, x, y, text, style, state);
    call(todo)
}

/// Add a shape to page `page`: READER_MARKUP_SQUARE, the rectangle `x0, y0`-`x1, y1`; or
/// READER_MARKUP_ARROW, from its tail `x0, y0` to its head `x1, y1`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_add_shape(edit: *mut ReaderEdit, page: u32, kind: u32, x0: f32, y0: f32, x1: f32, y1: f32, style: *const ReaderMarkupStyle, state: *mut ReaderEditState) -> ReaderStatus {
    let _ = (edit, page, kind, x0, y0, x1, y1, style, state);
    call(todo)
}

/// Add a text box to page `page`: `text` (UTF-8) set in `rect`, wrapped at its width, at the
/// style's width as its size. For now its text is set in the standard Helvetica, so it takes the
/// Latin letters Windows-1252 has (READER_STATUS_UNSUPPORTED for others).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_add_text_box(edit: *mut ReaderEdit, page: u32, rect: ReaderRect, text: *const c_char, style: *const ReaderMarkupStyle, state: *mut ReaderEditState) -> ReaderStatus {
    let _ = (edit, page, rect, text, style, state);
    call(todo)
}

/// Page `page`'s annotations as edited now, bottom to top (free them with reader_annots_free).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_annots(edit: *const ReaderEdit, page: u32, annots: *mut *mut ReaderAnnots) -> ReaderStatus {
    let _ = (edit, page, annots);
    call(todo)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_annots_items(annots: *const ReaderAnnots, count: *mut usize) -> *const ReaderAnnot {
    get(std::ptr::null(), || unsafe { annots.as_ref() }.map_or(std::ptr::null(), |a| unsafe { slice_out(&a.items, count) }))
}

/// The bytes the annotations' texts are offsets into.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_annots_strings(annots: *const ReaderAnnots, len: *mut usize) -> *const u8 {
    get(std::ptr::null(), || unsafe { annots.as_ref() }.map_or(std::ptr::null(), |a| unsafe { slice_out(&a.strings, len) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_annots_free(annots: *mut ReaderAnnots) {
    if !annots.is_null() {
        // SAFETY: from reader_edit_annots, freed once.
        drop(unsafe { Box::from_raw(annots) });
    }
}

/// The topmost annotation under `x, y` of page `page` (a text mark by its lines, the rest by
/// their rectangles, a little slack around), its id in `id`: 0 when there's none.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_hit(edit: *const ReaderEdit, page: u32, x: f32, y: f32, id: *mut u64) -> ReaderStatus {
    let _ = (edit, page, x, y, id);
    call(todo)
}

/// Move annotation `id` of page `page` so its rectangle is `rect`: moved when it's the same size
/// (READER_ANNOT_MOVABLE), stretched to it when not (READER_ANNOT_RESIZABLE).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_move_annot(edit: *mut ReaderEdit, page: u32, id: u64, rect: ReaderRect, state: *mut ReaderEditState) -> ReaderStatus {
    let _ = (edit, page, id, rect, state);
    call(todo)
}

/// Restyle annotation `id` of page `page` (READER_ANNOT_RESTYLABLE): its colour, opacity and
/// width, and, for a note or a text box, its `text` (UTF-8; null keeps it).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_restyle_annot(edit: *mut ReaderEdit, page: u32, id: u64, style: *const ReaderMarkupStyle, text: *const c_char, state: *mut ReaderEditState) -> ReaderStatus {
    let _ = (edit, page, id, style, text, state);
    call(todo)
}

/// Delete `count` annotations (`ids`) of page `page`, one step to undo.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_delete_annots(edit: *mut ReaderEdit, page: u32, ids: *const u64, count: usize, state: *mut ReaderEditState) -> ReaderStatus {
    let _ = (edit, page, ids, count, state);
    call(todo)
}

/// Save the edits into the document's own file: with `fd` -1, the path it was opened from
/// (written beside it, checked, renamed over it); else `fd`, a descriptor open for reading and
/// writing on that file (Android's ParcelFileDescriptor in "rw" mode, iOS's security-scoped file
/// opened read-write), written in place: an incremental update appended after the bytes as they
/// were, else the whole file rewritten from a checked copy. The policy is the desktop's: appended
/// where the file allows it, written whole when it was damaged, signed changes are appended, an
/// encrypted file stays encrypted with the password it opened with. Then the session goes on
/// from the saved file: no undo past it, the journal gone.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_save(edit: *mut ReaderEdit, fd: c_int, report: *mut ReaderSaveReport, state: *mut ReaderEditState) -> ReaderStatus {
    let _ = (edit, fd, report, state);
    call(todo)
}

/// Save the document as edited to a new file: `path` (UTF-8), or with `path` null `fd` (a
/// descriptor open for writing, emptied first), written whole and compact. Then the session goes
/// on from that file, named `key` for its journal (may be null: `path`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn reader_edit_save_as(edit: *mut ReaderEdit, path: *const c_char, fd: c_int, key: *const c_char, report: *mut ReaderSaveReport, state: *mut ReaderEditState) -> ReaderStatus {
    let _ = (edit, path, fd, key, report, state);
    call(todo)
}
