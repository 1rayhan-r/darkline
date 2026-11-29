import Foundation
import Observation

/// The documents opened before, most recent first, shared by every window. A recent document is a
/// security-scoped bookmark, so it opens again from wherever it lives (Files, iCloud Drive, another
/// app's folder) without asking. Making a bookmark asks the file system (and a file provider) and
/// saving encodes the list, so both happen on `io`, never on the main thread.
@MainActor
@Observable
final class Library {
    struct Entry: Codable, Identifiable, Hashable {
        var id = UUID()
        var name: String
        var bookmark: Data
        var page: Int
        /// Where on `page` the reader was: the page point under the top bar (nil from before it
        /// was kept: the page's top).
        var offset: Double?
        var pages: Int
        var opened: Date
    }

    private(set) var entries: [Entry] = []
    @ObservationIgnored private var launchDocument: URL?
    @ObservationIgnored private let io = DispatchQueue(label: "recents", qos: .utility)
    @ObservationIgnored private var saveQueued = false

    private static let key = "recents"
    private static let keep = 30

    init() {
        if let data = UserDefaults.standard.data(forKey: Self.key), let e = try? JSONDecoder().decode([Entry].self, from: data) { entries = e }
        launchDocument = Self.launchArgument()
    }

    func entry(_ id: Entry.ID) -> Entry? { entries.first { $0.id == id } }

    /// The entry of a document by its name, when it's been opened before.
    func entryID(_ name: String) -> Entry.ID? { entries.first { $0.name == name }?.id }

    /// Where the entry's file is now, if it's still there.
    func url(of e: Entry) -> URL? {
        var stale = false
        return try? URL(resolvingBookmarkData: e.bookmark, bookmarkDataIsStale: &stale)
    }

    /// Where `name` was left, when it's been opened before.
    func lastPosition(_ name: String) -> (page: Int, offset: Double?)? {
        entries.first { $0.name == name }.map { ($0.page, $0.offset) }
    }

    func remove(_ ids: [Entry.ID]) {
        entries.removeAll { ids.contains($0.id) }
        save()
    }

    /// Puts the document first in the list now; its bookmark follows from `io`.
    func remember(url: URL, name: String, pages: Int, page: Int) -> Entry.ID {
        var e = entries.first(where: { $0.name == name && $0.pages == pages }) ?? Entry(name: name, bookmark: Data(), page: page, pages: pages, opened: .now)
        e.opened = .now
        entries.removeAll { $0.id == e.id }
        entries.insert(e, at: 0)
        entries = Array(entries.prefix(Self.keep))
        let id = e.id
        io.async {
            guard let bookmark = try? url.bookmarkData() else { return }
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard let i = self.entries.firstIndex(where: { $0.id == id }) else { return }
                    self.entries[i].bookmark = bookmark
                    self.save()
                }
            }
        }
        save()
        return id
    }

    func positionRecorder(_ id: Entry.ID) -> (Int, Double?) -> Void {
        { [weak self] p, y in self?.setPosition(id, p, y) }
    }

    private func setPosition(_ id: Entry.ID, _ page: Int, _ offset: Double?) {
        guard let i = entries.firstIndex(where: { $0.id == id }), entries[i].page != page || entries[i].offset != offset else { return }
        entries[i].page = page
        entries[i].offset = offset
        save()
    }

    /// Writes the list from `io`, at most twice a second: changes meanwhile go in the same write.
    private func save() {
        guard !saveQueued else { return }
        saveQueued = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
            MainActor.assumeIsolated {
                self.saveQueued = false
                let list = self.entries, key = Self.key
                self.io.async {
                    if let data = try? JSONEncoder().encode(list) { UserDefaults.standard.set(data, forKey: key) }
                }
            }
        }
    }

    /// Lets go of journals no edit will come back from, a moment after launch, off the main thread:
    /// those of documents no longer in the list, those untouched for 30 days, and loose files of the
    /// layout before (a journal is a folder named by its entry now). The folders are listed first,
    /// so a session begun meanwhile (its entry in the list) isn't touched.
    func pruneJournals() {
        let kept = Set(entries.map(\.id.uuidString))
        DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + 1) {
            let fm = FileManager.default
            let keys: [URLResourceKey] = [.contentModificationDateKey, .isDirectoryKey]
            guard let items = try? fm.contentsOfDirectory(at: Editing.journal, includingPropertiesForKeys: keys) else { return }
            let old = Date.now.addingTimeInterval(-30 * 24 * 3600)
            for url in items {
                let v = try? url.resourceValues(forKeys: Set(keys))
                let stale = (v?.contentModificationDate ?? .distantPast) < old
                if v?.isDirectory != true || !kept.contains(url.lastPathComponent) || stale { try? fm.removeItem(at: url) }
            }
        }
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
