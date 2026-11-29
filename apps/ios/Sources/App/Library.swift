import Foundation
import Observation
import SwiftUI

/// The documents opened before, most recent first, and the one open now. A recent document is a
/// security-scoped bookmark, so it opens again from wherever it lives (Files, iCloud Drive, another
/// app's folder) without asking.
@MainActor
@Observable
final class Library {
    struct Entry: Codable, Identifiable, Hashable {
        var id = UUID()
        var name: String
        var bookmark: Data
        var page: Int
        var pages: Int
        var opened: Date
    }

    private(set) var entries: [Entry] = []
    var current: ReaderSession?
    /// The name of a document taking more than a moment to open.
    private(set) var opening: String?
    var failure: String?

    @ObservationIgnored private var opens = 0
    @ObservationIgnored private var pendingOpen: Int?

    private static let key = "recents"
    private static let keep = 30

    init() {
        if let data = UserDefaults.standard.data(forKey: Self.key), let e = try? JSONDecoder().decode([Entry].self, from: data) { entries = e }
        launchArguments()
    }

    func open(_ e: Entry) {
        var stale = false
        guard let url = try? URL(resolvingBookmarkData: e.bookmark, bookmarkDataIsStale: &stale) else {
            failure = "“\(e.name)” is no longer where it was. Open it again from Files."
            return
        }
        open(url: url, page: e.page)
    }

    /// Opens `url`. `animated`: the platform's push, for a tap here; a document handed over (at
    /// launch, by Files or "Open in") shows at once.
    func open(url: URL, page: Int? = nil, animated: Bool = true) {
        let started = ContinuousClock.now
        let scoped = url.startAccessingSecurityScopedResource()
        let name = url.deletingPathExtension().lastPathComponent
        opens += 1
        let token = opens
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(150))
            if pendingOpen == token { opening = name }
        }
        pendingOpen = token
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result { try Documents.open(url: url) }
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    if self.pendingOpen == token {
                        self.pendingOpen = nil
                        self.opening = nil
                    }
                    switch result {
                    case let .success(doc):
                        let start = page ?? self.entries.first(where: { $0.name == name })?.page ?? 0
                        let id = self.remember(url: url, name: name, pages: doc.pageCount, page: start)
                        let session = ReaderSession(document: doc, url: url, name: name, page: start, opened: started,
                            onPage: self.pageRecorder(id),
                            onClose: { if scoped { url.stopAccessingSecurityScopedResource() } })
                        var t = Transaction()
                        t.disablesAnimations = !animated
                        withTransaction(t) { self.current = session }
                    case let .failure(error):
                        if scoped { url.stopAccessingSecurityScopedResource() }
                        self.failure = "Couldn’t open “\(name)”. \(error.localizedDescription)"
                    }
                }
            }
        }
    }

    func remove(_ ids: [Entry.ID]) {
        entries.removeAll { ids.contains($0.id) }
        save()
    }

    private func remember(url: URL, name: String, pages: Int, page: Int) -> Entry.ID {
        let bookmark = (try? url.bookmarkData()) ?? Data()
        var e = entries.first(where: { $0.name == name && $0.pages == pages }) ?? Entry(name: name, bookmark: bookmark, page: page, pages: pages, opened: .now)
        e.bookmark = bookmark.isEmpty ? e.bookmark : bookmark
        e.opened = .now
        entries.removeAll { $0.id == e.id }
        entries.insert(e, at: 0)
        entries = Array(entries.prefix(Self.keep))
        save()
        return e.id
    }

    private func pageRecorder(_ id: Entry.ID) -> (Int) -> Void {
        { [weak self] p in self?.setPage(id, p) }
    }

    private func setPage(_ id: Entry.ID, _ page: Int) {
        guard let i = entries.firstIndex(where: { $0.id == id }), entries[i].page != page else { return }
        entries[i].page = page
        save()
    }

    private func save() {
        if let data = try? JSONEncoder().encode(entries) { UserDefaults.standard.set(data, forKey: Self.key) }
    }

    /// `-ReaderOpen PATH` (absolute, or in the app's Documents) opens a document at launch, as Files
    /// would, for measuring; `-ReaderSample` (debug builds) opens a made-up one for the smoke test.
    private func launchArguments() {
        let args = ProcessInfo.processInfo.arguments
        if let i = args.firstIndex(of: "-ReaderOpen"), i + 1 < args.count {
            let p = args[i + 1]
            open(url: p.hasPrefix("/") ? URL(fileURLWithPath: p) : URL.documentsDirectory.appending(path: p), page: 0, animated: false)
            return
        }
        #if DEBUG
        if args.contains("-ReaderSample") { open(url: Sample.make(), page: 0, animated: false) }
        #endif
    }
}
