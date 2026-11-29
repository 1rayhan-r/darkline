import SwiftUI
import UIKit

/// One open document on screen: where the reader is, the bars, the outline and the search. The
/// page surface (`ReaderController`) reads and drives it; SwiftUI draws the chrome from it.
@MainActor
@Observable
final class ReaderSession: Hashable, Identifiable {
    nonisolated static func == (a: ReaderSession, b: ReaderSession) -> Bool { a === b }
    nonisolated func hash(into h: inout Hasher) { h.combine(ObjectIdentifier(self)) }

    let document: PdfDocument
    /// Each page's size: the document's first answer, then every page read exactly.
    private(set) var sizes: [CGSize]
    /// The pages' renders and kept images; it lives as long as the session (`close` ends it).
    let store: TileStore
    /// Its recent-documents entry, which the window keeps to reopen it.
    let entry: UUID
    let url: URL
    let name: String
    let opened: ContinuousClock.Instant
    var currentPage: Int
    var chromeHidden = false
    var outline: [OutlineItem] = []

    /// The search field shows (the toolbar's search, ⌘F).
    var searchShown = false {
        didSet { if !searchShown, oldValue { clearSearch() } }
    }
    var query = ""
    private(set) var results: [SearchPage] = []
    private(set) var searching = false
    /// A search has run for the query shown (so "No matches" means something).
    private(set) var searched = false
    /// The current hit: its page's place in `results` and the hit's on that page.
    private(set) var current: (result: Int, hit: Int)?

    @ObservationIgnored weak var surface: ReaderController?
    @ObservationIgnored private var searchCancel: Cancel?
    @ObservationIgnored private let onPage: (Int) -> Void
    @ObservationIgnored private let onClose: () -> Void

    init(document: PdfDocument, store: TileStore, entry: UUID, url: URL, name: String, page: Int, opened: ContinuousClock.Instant, onPage: @escaping (Int) -> Void, onClose: @escaping () -> Void) {
        self.document = document
        self.store = store
        sizes = document.pageSizes
        self.entry = entry
        self.url = url
        self.name = name
        self.opened = opened
        currentPage = min(max(page, 0), document.pageCount - 1)
        self.onPage = onPage
        self.onClose = onClose
        // In case the first page has nothing sharp to wait for.
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in self?.firstPageShown() }
    }

    @ObservationIgnored private var restStarted = false

    /// The first page is sharp: the work that would have competed with it starts (the outline,
    /// and a long document's exact page sizes, which re-lay the pages out if any differ).
    func firstPageShown() {
        guard !restStarted else { return }
        restStarted = true
        let doc = document
        DispatchQueue.global(qos: .utility).async {
            let o = doc.outline()
            DispatchQueue.main.async { MainActor.assumeIsolated { self.outline = o } }
            if let exact = doc.exactPageSizes() {
                DispatchQueue.main.async {
                    MainActor.assumeIsolated {
                        guard exact != self.sizes else { return }
                        self.sizes = exact
                        self.surface?.sizesChanged()
                    }
                }
            }
        }
    }

    var title: String { document.title ?? name }

    func close() {
        searchCancel?.cancel()
        store.shutdown()
        onPage(currentPage)
        onClose()
        // What closing gave back, once the document's views and workers have gone.
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { Perf.memory("closed") }
    }

    /// The page stopped moving: remembered for the next opening.
    func pageSettled() { onPage(currentPage) }

    func go(to d: Destination) {
        switch d {
        case let .page(p, point): surface?.show(page: p, point: point)
        case let .url(u): UIApplication.shared.open(u)
        }
    }

    // MARK: Search

    var hitCount: Int { results.reduce(0) { $0 + $1.hits.count } }

    /// The current hit's number among all, from 1.
    var currentNumber: Int? {
        guard let c = current else { return nil }
        return results[..<c.result].reduce(0) { $0 + $1.hits.count } + c.hit + 1
    }

    var currentHitRects: (Int, [CGRect])? {
        guard let c = current else { return nil }
        return (results[c.result].page, results[c.result].hits[c.hit])
    }

    func hits(on page: Int) -> (hits: [[CGRect]], current: Int?) {
        guard let i = results.firstIndex(where: { $0.page == page }) else { return ([], nil) }
        return (results[i].hits, current?.result == i ? current?.hit : nil)
    }

    func runSearch() {
        searchCancel?.cancel()
        results = []
        current = nil
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else {
            surface?.updateHighlights()
            return
        }
        searching = true
        searched = true
        let cancel = Cancel()
        searchCancel = cancel
        let doc = document
        let from = currentPage
        DispatchQueue.global(qos: .userInitiated).async {
            doc.search(q, cancel: cancel) { page in
                DispatchQueue.main.async {
                    MainActor.assumeIsolated {
                        guard !cancel.isCancelled else { return }
                        self.results.append(page)
                        // The first hit at or after the page the reader is on.
                        if self.current == nil, page.page >= from {
                            self.current = (self.results.count - 1, 0)
                            self.surface?.revealCurrentHit()
                        } else {
                            self.surface?.updateHighlights()
                        }
                    }
                }
            }
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard !cancel.isCancelled else { return }
                    self.searching = false
                    if self.current == nil, !self.results.isEmpty {
                        self.current = (0, 0)
                        self.surface?.revealCurrentHit()
                    }
                }
            }
        }
    }

    func clearSearch() {
        searchCancel?.cancel()
        query = ""
        results = []
        current = nil
        searching = false
        searched = false
        surface?.updateHighlights()
        surface?.focus()
    }

    func step(_ by: Int) {
        guard let c = current, hitCount > 0 else { return }
        var r = c.result, h = c.hit + by
        while h < 0 || h >= results[r].hits.count {
            if h < 0 {
                r = (r - 1 + results.count) % results.count
                h = results[r].hits.count + h
            } else {
                h -= results[r].hits.count
                r = (r + 1) % results.count
            }
        }
        current = (r, h)
        surface?.revealCurrentHit()
    }
}

/// The page surface in SwiftUI.
struct PageSurface: UIViewControllerRepresentable {
    let session: ReaderSession
    func makeUIViewController(context: Context) -> ReaderController { ReaderController(session: session) }
    func updateUIViewController(_ controller: ReaderController, context: Context) {}
}
