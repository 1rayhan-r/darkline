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
    /// The document the pages render from: the one opened, then as edited.
    @ObservationIgnored private(set) var pagesDocument: PdfDocument
    /// Each page's revision: an edit that redraws a page moves it on (its old images go as the new
    /// ones arrive).
    @ObservationIgnored private var revisions: [Int: Int] = [:]
    /// Its editing session (none for a document that isn't the core's).
    @ObservationIgnored let editing: Editing?
    private(set) var editState = DocumentEdit.State()
    /// Edits a session that ended without saving left (a crash), offered back.
    private(set) var recoverable = 0
    /// The colour new marks take.
    var markupColour = Palette.Markup.yellow
    /// A save that didn't go through: the file can't be changed where it is, or writing it failed.
    var saveFailure: SaveFailure?
    /// A copy written with the edits, for the reader to put somewhere.
    var copyToPlace: URL?
    /// Opens another file in this window (a copy just placed).
    @ObservationIgnored var onReopen: ((URL) -> Void)?

    struct SaveFailure: Identifiable {
        let id = UUID()
        let readOnly: Bool
    }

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
    /// Where each page with hits is in `results`, and how many hits there are in all.
    @ObservationIgnored private var resultIndex: [Int: Int] = [:]
    private(set) var hitCount = 0
    private(set) var searching = false
    /// A search has run for the query shown (so "No matches" means something).
    private(set) var searched = false
    /// The current hit: its page's place in `results` and the hit's on that page.
    private(set) var current: (result: Int, hit: Int)?

    @ObservationIgnored weak var surface: ReaderController?
    @ObservationIgnored private var searchCancel: Cancel?
    /// Where the reader opened it: the page point under the top bar on the first page shown.
    let startOffset: Double?
    @ObservationIgnored private let onPosition: (Int, Double?) -> Void
    @ObservationIgnored private let onClose: () -> Void

    init(document: PdfDocument, password: [UInt8]? = nil, store: TileStore, entry: UUID, url: URL, name: String, page: Int, offset: Double? = nil, opened: ContinuousClock.Instant, onPosition: @escaping (Int, Double?) -> Void, onClose: @escaping () -> Void) {
        self.document = document
        pagesDocument = document
        editing = (document as? FfiDocument).map { Editing(document: $0, url: url, key: entry.uuidString, password: password) }
        self.store = store
        sizes = document.pageSizes
        self.entry = entry
        self.url = url
        self.name = name
        self.opened = opened
        currentPage = min(max(page, 0), document.pageCount - 1)
        self.onPosition = onPosition
        startOffset = offset
        self.onClose = onClose
        // In case the first page has nothing sharp to wait for.
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in self?.firstPageShown() }
    }

    @ObservationIgnored private var restStarted = false
    /// The first page is in: what isn't for it can be made now (the More menu's contents).
    private(set) var firstPageIn = false

    /// The first page is sharp: the work that would have competed with it starts (the outline,
    /// and a long document's exact page sizes, which re-lay the pages out if any differ).
    func firstPageShown() {
        guard !restStarted else { return }
        restStarted = true
        firstPageIn = true
        findFolderName()
        checkRecovery()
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

    /// The folder the document is in, by the name Files gives it (the app's own folder by the app's):
    /// asking the file system for it waits for the first page.
    private(set) var folderName: String?

    private func findFolderName() {
        let url = self.url
        DispatchQueue.global(qos: .utility).async {
            let parent = url.deletingLastPathComponent()
            let name = parent.standardizedFileURL == URL.documentsDirectory.standardizedFileURL
                ? Bundle.main.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String ?? parent.lastPathComponent
                : (try? parent.resourceValues(forKeys: [.localizedNameKey]))?.localizedName ?? parent.lastPathComponent
            DispatchQueue.main.async { MainActor.assumeIsolated { self.folderName = name } }
        }
    }

    /// Files can show where it is: not a copy another app handed over (in this app's inbox or
    /// temporary folder, which Files doesn't list).
    var revealable: Bool {
        let p = url.standardizedFileURL.path
        return !p.hasPrefix(URL.temporaryDirectory.standardizedFileURL.path) && !p.contains("/Inbox/")
    }

    /// Copies the text of the page in view, read off the main thread.
    func copyPageText() {
        let doc = document, page = currentPage
        DispatchQueue.global(qos: .userInitiated).async {
            let text = doc.text(page: page).all
            guard !text.isEmpty else { return }
            DispatchQueue.main.async { UIPasteboard.general.string = text }
        }
    }

    /// The system's print panel for the document's own file (its bytes as they are: nothing
    /// redrawn or re-encoded).
    func print() {
        let info = UIPrintInfo(dictionary: nil)
        info.jobName = name
        info.outputType = .general
        let p = UIPrintInteractionController.shared
        p.printInfo = info
        p.printingItem = url
        p.present(animated: true)
    }

    /// Opens Files at the document's folder (the file's own path would open the file in Files).
    func revealInFiles() {
        guard let path = url.deletingLastPathComponent().standardizedFileURL.path.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed),
              let files = URL(string: "shareddocuments://" + path) else { return }
        UIApplication.shared.open(files)
    }

    func close() {
        searchCancel?.cancel()
        store.shutdown()
        settle()
        // What isn't saved is saved as it closes (kept in the journal if that fails), then the
        // file's access ends.
        if let editing {
            let onClose = self.onClose
            editing.finish { _ in onClose() }
        } else {
            onClose()
        }
        // What closing gave back, once the document's views and workers have gone.
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { Perf.memory("closed") }
    }

    // MARK: Editing

    func revision(of page: Int) -> Int { revisions[page] ?? 0 }

    /// Makes an edit on the edits' queue, then shows it: the pages it redrew are drawn again, what
    /// they showed staying until the new tiles are in.
    func edit(_ change: @escaping @Sendable (DocumentEdit) throws -> DocumentEdit.Change, then: (@MainActor (Result<Void, Error>) -> Void)? = nil) {
        guard let editing else { return }
        editing.run(change) { [weak self] r in
            guard let self else { return }
            if case let .success(c) = r { self.show(c) }
            then?(r.map { _ in })
        }
    }

    private func show(_ c: DocumentEdit.Change) {
        let pages = Set(c.dirty.map(\.page))
        for p in pages { revisions[p, default: 0] += 1 }
        pagesDocument = c.document
        editState = c.state
        surface?.redraw(c.dirty)
        NotificationCenter.default.post(name: .pagesRedrawn, object: self, userInfo: ["pages": pages])
    }

    func undo() { edit { try $0.undo() } }
    func redo() { edit { try $0.redo() } }

    private func checkRecovery() {
        editing?.run({ $0.recoverable }) { [weak self] r in
            if case let .success(n) = r { self?.recoverable = n }
        }
    }

    /// The journaled edits back, unsaved, each a step to undo.
    func restoreRecovered() {
        recoverable = 0
        edit { try $0.recover() }
    }

    func discardRecovered() {
        recoverable = 0
        edit { try $0.discard() }
    }

    /// Saves the edits into the file where it is (the app going to the background): given the time
    /// the system allows it.
    func saveNow() {
        guard let editing, editState.unsaved else { return }
        let task = BackgroundTask()
        editing.run({ try editing.save($0) }) { [weak self] r in
            switch r {
            case let .success(s): self?.editState = s
            case .failure: self?.saveFailure = SaveFailure(readOnly: editing.readOnly)
            }
            task.end()
        }
    }

    /// Writes a copy with the edits, for the reader to put somewhere (the file's own place can't
    /// take them); the window then opens it there.
    func saveCopy() {
        guard let editing else { return }
        let copy = URL.temporaryDirectory.appending(path: "\(name).pdf")
        try? FileManager.default.removeItem(at: copy)
        editing.run({ try $0.save(as: copy) }) { [weak self] r in
            switch r {
            case let .success(s):
                self?.editState = s
                self?.copyToPlace = copy
            case .failure: self?.saveFailure = SaveFailure(readOnly: false)
            }
        }
    }

    /// The pages stopped moving: where the reader is, remembered for the next opening.
    func pageSettled() { settle() }

    private func settle() {
        if let p = surface?.readingPosition { onPosition(p.page, p.offset) } else { onPosition(currentPage, nil) }
    }

    func go(to d: Destination) {
        switch d {
        case let .page(p, point): surface?.show(page: p, point: point)
        case let .url(u): UIApplication.shared.open(u)
        }
    }

    // MARK: Search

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
        guard let i = resultIndex[page] else { return ([], nil) }
        return (results[i].hits, current?.result == i ? current?.hit : nil)
    }

    func runSearch() {
        searchCancel?.cancel()
        results = []
        resultIndex = [:]
        hitCount = 0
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
            doc.search(q, cancel: cancel) { batch in
                DispatchQueue.main.async {
                    MainActor.assumeIsolated {
                        guard !cancel.isCancelled else { return }
                        self.add(batch, from: from)
                    }
                }
            }
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard !cancel.isCancelled else { return }
                    self.searching = false
                    self.announce(self.hitCount > 0 ? Strings.matchTotal(self.hitCount) : Strings.noMatches)
                    if self.current == nil, !self.results.isEmpty {
                        self.current = (0, 0)
                        self.surface?.revealCurrentHit()
                    }
                }
            }
        }
    }

    /// A batch of pages with hits: kept, and shown if any is in view.
    private func add(_ batch: [SearchPage], from: Int) {
        for p in batch {
            resultIndex[p.page] = results.count
            results.append(p)
        }
        hitCount += batch.reduce(0) { $0 + $1.hits.count }
        // The first hit at or after the page the reader is on.
        if current == nil, let i = batch.firstIndex(where: { $0.page >= from }) {
            current = (results.count - batch.count + i, 0)
            surface?.revealCurrentHit()
        } else if let surface, batch.contains(where: { surface.showing($0.page) }) {
            surface.updateHighlights()
        }
    }

    func clearSearch() {
        searchCancel?.cancel()
        query = ""
        resultIndex = [:]
        hitCount = 0
        results = []
        current = nil
        searching = false
        searched = false
        surface?.updateHighlights()
        surface?.focus()
    }

    /// The search results' list shows.
    var resultsShown = false

    /// A match picked from the results' list.
    func select(result: Int, hit: Int) {
        guard results.indices.contains(result), results[result].hits.indices.contains(hit) else { return }
        current = (result, hit)
        surface?.revealCurrentHit()
    }

    /// Where the current match is in the results' list.
    var currentID: String? { current.map { "\($0.result)-\($0.hit)" } }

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
        if let n = currentNumber { announce(Strings.matchCount(n, hitCount)) }
    }

    /// Said to VoiceOver (only when it's on).
    private func announce(_ s: String) {
        if UIAccessibility.isVoiceOverRunning { UIAccessibility.post(notification: .announcement, argument: s) }
    }
}

/// The page surface in SwiftUI.
struct PageSurface: UIViewControllerRepresentable {
    let session: ReaderSession
    let dimmed: Bool
    let fitPage: Bool
    func makeUIViewController(context: Context) -> ReaderController { ReaderController(session: session) }
    func updateUIViewController(_ controller: ReaderController, context: Context) {
        controller.setDimmed(dimmed)
        controller.setFitPage(fitPage)
    }
}

extension Notification.Name {
    /// An edit redrew pages of a session (`object`): userInfo "pages", a Set<Int>.
    static let pagesRedrawn = Notification.Name("pagesRedrawn")
}

/// Time the system gives the app in the background to finish a save.
@MainActor
final class BackgroundTask {
    private var id = UIBackgroundTaskIdentifier.invalid

    init() {
        id = UIApplication.shared.beginBackgroundTask(withName: "save") { [weak self] in self?.end() }
    }

    func end() {
        guard id != .invalid else { return }
        UIApplication.shared.endBackgroundTask(id)
        id = .invalid
    }
}
