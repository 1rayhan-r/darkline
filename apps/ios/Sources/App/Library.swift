import Foundation
import Observation

/// The documents opened before, most recent first, shared by every window. A recent document is a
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
    @ObservationIgnored private var launchDocument: URL?

    private static let key = "recents"
    private static let keep = 30

    init() {
        if let data = UserDefaults.standard.data(forKey: Self.key), let e = try? JSONDecoder().decode([Entry].self, from: data) { entries = e }
        launchDocument = Self.launchArgument()
    }

    func entry(_ id: Entry.ID) -> Entry? { entries.first { $0.id == id } }

    /// Where the entry's file is now, if it's still there.
    func url(of e: Entry) -> URL? {
        var stale = false
        return try? URL(resolvingBookmarkData: e.bookmark, bookmarkDataIsStale: &stale)
    }

    /// The page `name` was left at, when it's been opened before.
    func lastPage(_ name: String) -> Int? { entries.first { $0.name == name }?.page }

    func remove(_ ids: [Entry.ID]) {
        entries.removeAll { ids.contains($0.id) }
        save()
    }

    func remember(url: URL, name: String, pages: Int, page: Int) -> Entry.ID {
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

    func pageRecorder(_ id: Entry.ID) -> (Int) -> Void {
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

    /// The document asked for at launch, for the first window to open (once).
    func takeLaunchDocument() -> URL? {
        defer { launchDocument = nil }
        return launchDocument
    }

    /// `-ReaderOpen PATH` (absolute, or in the app's Documents) opens a document at launch, as Files
    /// would, for measuring; `-ReaderSample` (debug builds) opens a made-up one for the smoke test.
    private static func launchArgument() -> URL? {
        let args = ProcessInfo.processInfo.arguments
        if let i = args.firstIndex(of: "-ReaderOpen"), i + 1 < args.count {
            let p = args[i + 1]
            return p.hasPrefix("/") ? URL(fileURLWithPath: p) : URL.documentsDirectory.appending(path: p)
        }
        #if DEBUG
        if args.contains("-ReaderSample") { return Sample.make() }
        #endif
        return nil
    }
}
