import Foundation
import ReaderFFI

/// The core's process-wide settings and caches.
enum Core {
    /// Set once at launch.
    static func configure() {}

    /// Lets go of what the core keeps that it can read again (memory warnings, the background).
    static func trim() {}
}
