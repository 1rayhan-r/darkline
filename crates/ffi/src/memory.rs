//! The memory budget and trim (reader_set_memory_budget, reader_trim), over the core's own
//! mechanisms: the display-list budget the desktop sets, each document's text index budget, and
//! `trim_caches` (the desktop's idle trim, for every thread) with `Document::trim_text`.

use crate::{READER_TRIM_ALL, READER_TRIM_MODERATE};
use reader_core::Document;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The open documents (reader_open_* to reader_close), for their text budgets and trims.
static OPEN: Mutex<Vec<Document>> = Mutex::new(Vec::new());

/// The budget set (0: none, the core's defaults).
static BUDGET: AtomicUsize = AtomicUsize::new(0);

fn open() -> std::sync::MutexGuard<'static, Vec<Document>> {
    OPEN.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn opened(d: &Document) {
    let b = BUDGET.load(Ordering::Relaxed);
    if b > 0 {
        d.set_text_index_budget(b / 4);
    }
    open().push(d.clone());
}

pub(crate) fn closed(d: &Document) {
    open().retain(|o| o.id() != d.id());
}

pub(crate) fn set_budget(bytes: usize) {
    BUDGET.store(bytes, Ordering::Relaxed);
    reader_core::set_display_list_budget(bytes / 2);
    reader_core::set_glyph_budget(bytes / 16);
    reader_core::set_default_text_index_budget(bytes / 4);
    for d in open().iter() {
        d.set_text_index_budget(bytes / 4);
    }
}

pub(crate) fn trim(level: u32) {
    match level {
        READER_TRIM_MODERATE => reader_core::trim_caches(false),
        READER_TRIM_ALL => {
            // The text first, so the release to the system at the end takes it too.
            for d in open().iter() {
                d.trim_text();
            }
            reader_core::trim_caches(true);
        }
        _ => {}
    }
}
