//! What the app gives back while its window rests (Rune's `on_rest`: nothing drawn for 10 s, or
//! hidden, minimised or covered).

use crate::app::App;
use rune::Tx;

/// This thread's render caches, then the allocator's free memory back to the system
/// (`ocr::trim_heap`, which ran only when a tab closed or a page was recognised). Nothing shown
/// changes.
pub fn on_rest(_: &mut App, _: &mut Tx) -> bool {
    reader_core::trim_thread_caches();
    crate::ocr::trim_heap();
    false
}
