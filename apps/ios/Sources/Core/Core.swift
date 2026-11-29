import Foundation
import ReaderFFI
import os

/// The core's process-wide settings and caches.
enum Core {
    /// Bounds what the core keeps between calls, before the first document: a thirty-second of what
    /// the system leaves the app, 48 to 96 MB (os_proc_available_memory is 0 in the simulator).
    static func configure() {
        reader_set_memory_budget(min(max(os_proc_available_memory() / 32, 48 << 20), 96 << 20))
    }

    /// Lets go of every cache the core can make again (a memory warning, the app out of sight), off
    /// the main thread.
    static func trim() {
        DispatchQueue.global(qos: .utility).async { reader_trim(UInt32(READER_TRIM_ALL)) }
    }
}
