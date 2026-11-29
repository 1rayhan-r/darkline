import CoreGraphics
import Foundation
import ReaderFFI
import Synchronization

/// One open document from the Rust core, through its C interface. Every call may come from any
/// thread: rendering, text and search run off the main thread. Geometry is in page points, the
/// origin at the page's top left, y down, with the page's rotation applied.
protocol PdfDocument: AnyObject, Sendable {
    var pageCount: Int { get }
    /// Each page's size in points, as shown: a long document's may be the quick layout's (the
    /// first page's for most) until `exactPageSizes` has read them all.
    var pageSizes: [CGSize] { get }
    /// Every page's size read exactly, when `pageSizes` wasn't (nil when it was); slow for a long
    /// document: off the main thread.
    func exactPageSizes() -> [CGSize]?
    var title: String? { get }
    /// How the file asks to be laid out side by side (its `/PageLayout` and `/Direction`).
    var layoutHints: LayoutHints { get }
    /// The part `rect` (pixels) of page `page` drawn at `scale` pixels a point, on white; nil when
    /// cancelled or failed.
    func render(page: Int, scale: CGFloat, rect: CGRect, cancel: Cancel) -> RenderedImage?
    func outline() -> [OutlineItem]
    func links(page: Int) -> [PageLink]
    func text(page: Int) -> PageText
    /// A new, empty selection of the document's text.
    func makeSelection() -> TextSelection?
    /// Calls `found` (on the calling thread) with the pages that have matches, in page order, a
    /// batch at a time (the pages searched since the last).
    func search(_ query: String, cancel: Cancel, found: ([SearchPage]) -> Void)
}

/// How a file asks its spreads to be paired: two pages side by side, the first alone (a book's
/// cover), read right to left.
struct LayoutHints: Equatable, Sendable {
    var twoPages = false
    var coverAlone = false
    var rightToLeft = false
}

/// A render: its pixels, or the one colour of a tile that's all one colour (blank paper, a
/// margin), which shows as a layer's background with no pixels kept. Immutable once made.
struct RenderedImage: @unchecked Sendable {
    let image: CGImage?
    let solid: CGColor?
    var bytes: Int { image.map { $0.bytesPerRow * $0.height } ?? 64 }
}

/// Stops a render or a search: set from any thread, read by the work (and by the core, which stops
/// at its next check).
final class Cancel: @unchecked Sendable {
    private let flag = Atomic<Bool>(false)
    let handle: OpaquePointer = reader_cancel_new()
    deinit { reader_cancel_free(handle) }
    func cancel() {
        flag.store(true, ordering: .relaxed)
        reader_cancel_cancel(handle)
    }
    var isCancelled: Bool { flag.load(ordering: .relaxed) }
}

enum Destination: Sendable, Equatable {
    /// A page, and the point at its top (page points) when the link names one.
    case page(Int, CGPoint?)
    case url(URL)
}

struct OutlineItem: Identifiable, Sendable {
    let id: Int
    let title: String
    let destination: Destination?
    var children: [OutlineItem]?
}

struct PageLink: Sendable {
    let rect: CGRect
    let destination: Destination
}

struct TextWord: Sendable {
    let rect: CGRect
    /// Words on the same line share it; lines go in reading order.
    let line: Int
    /// Its characters in the page's text.
    let chars: Range<Int>
}

/// A page's text: its words for selecting, and the characters' text for copying.
final class PageText: @unchecked Sendable {
    let words: [TextWord]
    private let handle: OpaquePointer?

    init(words: [TextWord], handle: OpaquePointer?) {
        self.words = words
        self.handle = handle
    }

    deinit { if let handle { reader_text_free(handle) } }

    static let empty = PageText(words: [], handle: nil)

    /// The whole page's text, lines joined by newlines.
    var all: String {
        guard let handle else { return "" }
        var n = 0
        guard let p = reader_text_utf8(handle, &n), n > 0 else { return "" }
        return String(decoding: UnsafeBufferPointer(start: p, count: n), as: UTF8.self)
    }

    /// Characters `chars` as copying gives them (lines joined by newlines, a hyphenated word joined up).
    func string(_ chars: Range<Int>) -> String {
        guard let handle else { return "" }
        let n = reader_text_range(handle, chars.lowerBound, chars.upperBound, nil, 0)
        guard n > 0 else { return "" }
        var bytes = [UInt8](repeating: 0, count: n)
        _ = reader_text_range(handle, chars.lowerBound, chars.upperBound, &bytes, n)
        return String(decoding: bytes, as: UTF8.self)
    }
}

struct SearchPage: Sendable {
    let page: Int
    /// Each match, as one rectangle a line it spans.
    let hits: [[CGRect]]
}

enum Documents {
    /// Opens the file at `url` (the caller holds its security scope). It reads the file's
    /// structure: call it off the main thread.
    /// `start`: the page shown first, whose size is read exactly however long the document.
    static func open(url: URL, password: String? = nil, start: Int = 0) throws -> PdfDocument { try FfiDocument(url: url, password: password, start: start) }
}
