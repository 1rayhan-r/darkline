//! What the app gives back while its window rests (Rune's `on_rest`: nothing drawn for 10 s, or
//! hidden, minimised or covered), and on Windows while it's minimised.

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

/// Windows, minimised: the working set goes back to the system (Task Manager's Memory: the paper
/// 128 MB to 1); restoring faults back in only what the view draws. The memory stays committed.
/// Only minimised: a window that's just covered can come back at the next click, and pages
/// trimmed from it would fault back in then (Chromium stopped trimming visible windows for that).
/// Covered, it still draws what changed (Rune's deferred frame), which with every CPU busy can wait
/// 0.1-1.7 s: Windows gives a background process no foreground boost. Unseen while covered: as intended.
#[cfg(windows)]
pub fn on_visibility(_: &mut App, visible: bool, _: &mut Tx) {
    if visible || !minimised() {
        return;
    }
    // SAFETY: empties this process's working set (both sizes -1); takes no pointers.
    #[allow(unsafe_code)]
    unsafe {
        use windows_sys::Win32::System::Memory::SetProcessWorkingSetSizeEx;
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        SetProcessWorkingSetSizeEx(GetCurrentProcess(), usize::MAX, usize::MAX, 0);
    }
}

/// One of this thread's windows (on the UI thread: the app's) is minimised.
#[cfg(windows)]
#[allow(unsafe_code)]
fn minimised() -> bool {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, IsIconic};
    use windows::core::BOOL;
    unsafe extern "system" fn check(hwnd: HWND, found: LPARAM) -> BOOL {
        // SAFETY: a window this enumeration handed over; `found` is the caller's bool, alive
        // until the enumeration returns.
        unsafe {
            if IsIconic(hwnd).as_bool() {
                *(found.0 as *mut bool) = true;
                return false.into();
            }
        }
        true.into()
    }
    let mut found = false;
    // SAFETY: enumerates this thread's windows with `check`; `found` outlives the call.
    unsafe {
        let _ = EnumThreadWindows(windows_sys::Win32::System::Threading::GetCurrentThreadId(), Some(check), LPARAM(&mut found as *mut bool as isize));
    }
    found
}
