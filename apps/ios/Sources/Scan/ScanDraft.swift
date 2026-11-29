import Foundation
import CoreGraphics

/// A page's corners in its photo, normalised to the photo as it's shown (upright) from its top
/// left: top left, top right, bottom right, bottom left.
struct Quad: Codable, Equatable, Sendable {
    var points: [CGPoint]

    /// The whole photo, a little in: where the corners start when no page was found.
    static let inset = Quad(points: [CGPoint(x: 0.08, y: 0.06), CGPoint(x: 0.92, y: 0.06), CGPoint(x: 0.92, y: 0.94), CGPoint(x: 0.08, y: 0.94)])

    /// Its share of the photo.
    var area: CGFloat {
        var a: CGFloat = 0
        for i in 0..<points.count {
            let p = points[i], q = points[(i + 1) % points.count]
            a += p.x * q.y - q.x * p.y
        }
        return abs(a) / 2
    }

    /// How far its corners are from `o`'s, the farthest (a share of the photo's side).
    func distance(to o: Quad) -> CGFloat {
        zip(points, o.points).map { hypot($0.x - $1.x, $0.y - $1.y) }.max() ?? 1
    }
}

/// How a scanned page keeps its colours: by itself (a page of text in black and white, others in
/// colour, coloured ink kept), black and white, or every colour.
enum ScanMode: Int, Codable, CaseIterable, Sendable {
    case auto, text, colour

    var name: String {
        switch self {
        case .auto: Strings.auto
        case .text: Strings.textMode
        case .colour: Strings.colourMode
        }
    }
}

/// A captured page: its photo (the camera's JPEG), the corners found in it and the ones it's cut
/// at, its colour mode, and its quarter turns clockwise.
struct ScanPage: Codable, Identifiable, Equatable, Sendable {
    var id = UUID()
    var photo: String
    var detected: Quad
    var corners: Quad
    var mode = ScanMode.auto
    var turns = 0
}

/// Where a scan's pages go: after a recent document's page `after` (0-based), or (no entry) a
/// new PDF in Scans.
struct ScanTarget: Codable, Equatable, Sendable {
    var entry: UUID?
    var name: String?
    var after: Int?
}

struct ScanManifest: Codable, Sendable, Identifiable {
    var id: UUID
    var created: Date
    var target: ScanTarget
    var pages: [ScanPage]
}

/// A scan under way, on disk as it's made, so nothing captured is lost: each photo is written and
/// synced, then the manifest that lists it (replaced whole, synced), before its thumbnail shows. A
/// crash, the system closing the app or the camera closed leaves it to resume (Home's Resume scan)
/// until it's saved or discarded. In Application Support/ScanDrafts/<id>, kept out of backups
/// (photos of private papers; nothing goes to the Photos library).
@MainActor
@Observable
final class ScanDraft {
    private(set) var manifest: ScanManifest
    var pages: [ScanPage] { manifest.pages }
    var target: ScanTarget { manifest.target }
    @ObservationIgnored let dir: URL
    @ObservationIgnored private let io = DispatchQueue(label: "scan-draft", qos: .userInitiated)

    nonisolated static var root: URL { URL.applicationSupportDirectory.appending(path: "ScanDrafts", directoryHint: .isDirectory) }

    init(target: ScanTarget) {
        let id = UUID()
        manifest = ScanManifest(id: id, created: .now, target: target, pages: [])
        dir = Self.root.appending(path: id.uuidString, directoryHint: .isDirectory)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        var root = Self.root, values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? root.setResourceValues(values)
        persist()
    }

    init(resuming m: ScanManifest) {
        manifest = m
        dir = Self.root.appending(path: m.id.uuidString, directoryHint: .isDirectory)
    }

    /// The drafts on disk, newest first; those with no page are let go of. Off the main thread.
    nonisolated static func all() -> [ScanManifest] {
        let fm = FileManager.default
        guard let dirs = try? fm.contentsOfDirectory(at: root, includingPropertiesForKeys: nil) else { return [] }
        return dirs.compactMap { d -> ScanManifest? in
            guard let data = try? Data(contentsOf: d.appending(path: "manifest.json")), let m = try? JSONDecoder().decode(ScanManifest.self, from: data), !m.pages.isEmpty else {
                try? fm.removeItem(at: d)
                return nil
            }
            return m
        }
        .sorted { $0.created > $1.created }
    }

    func photoURL(_ p: ScanPage) -> URL { dir.appending(path: p.photo) }

    /// Keeps a capture (in place of page `replacing`, a retake): the photo on disk, then the manifest
    /// listing it; `done` once both are (nil if they couldn't be written).
    func add(_ jpeg: Data, quad: Quad, replacing: Int? = nil, done: @escaping @MainActor (ScanPage?) -> Void) {
        let page = ScanPage(photo: "page-\(UUID().uuidString.prefix(8)).jpg", detected: quad, corners: quad)
        let dir = self.dir
        io.async {
            do {
                try Self.write(jpeg, to: dir.appending(path: page.photo))
            } catch {
                return DispatchQueue.main.async { MainActor.assumeIsolated { done(nil) } }
            }
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    var old: String?
                    if let i = replacing, self.manifest.pages.indices.contains(i) {
                        old = self.manifest.pages[i].photo
                        self.manifest.pages[i] = page
                    } else {
                        self.manifest.pages.append(page)
                    }
                    self.persist { ok in
                        if ok, let old { try? FileManager.default.removeItem(at: dir.appending(path: old)) }
                        done(ok ? page : nil)
                    }
                }
            }
        }
    }

    func update(_ page: ScanPage) {
        guard let i = manifest.pages.firstIndex(where: { $0.id == page.id }), manifest.pages[i] != page else { return }
        manifest.pages[i] = page
        persist()
    }

    func move(from: IndexSet, to: Int) {
        manifest.pages.move(fromOffsets: from, toOffset: to)
        persist()
    }

    func remove(_ id: UUID) {
        guard let i = manifest.pages.firstIndex(where: { $0.id == id }) else { return }
        let photo = manifest.pages.remove(at: i).photo
        persist { _ in try? FileManager.default.removeItem(at: self.dir.appending(path: photo)) }
    }

    /// Lets the draft go: its folder and everything in it.
    func discard() {
        let dir = self.dir
        io.async { try? FileManager.default.removeItem(at: dir) }
    }

    /// Lets a draft on disk go (Home's Discard).
    nonisolated static func discard(_ m: ScanManifest) {
        let dir = root.appending(path: m.id.uuidString, directoryHint: .isDirectory)
        DispatchQueue.global(qos: .utility).async { try? FileManager.default.removeItem(at: dir) }
    }

    /// The manifest as it is now, written in order after what's queued.
    private func persist(_ done: (@MainActor (Bool) -> Void)? = nil) {
        let m = manifest, dir = self.dir
        io.async {
            let ok = (try? JSONEncoder().encode(m)).map { (try? Self.write($0, to: dir.appending(path: "manifest.json"))) != nil } ?? false
            if let done { DispatchQueue.main.async { MainActor.assumeIsolated { done(ok) } } }
        }
    }

    /// `data` in `url`, whole or not at all: a file beside it, synced, renamed over it.
    nonisolated private static func write(_ data: Data, to url: URL) throws {
        let tmp = url.deletingLastPathComponent().appending(path: "." + url.lastPathComponent + ".tmp")
        guard FileManager.default.createFile(atPath: tmp.path, contents: nil) else { throw CocoaError(.fileWriteUnknown) }
        let h = try FileHandle(forWritingTo: tmp)
        defer { try? h.close() }
        try h.write(contentsOf: data)
        try h.synchronize()
        guard rename(tmp.path, url.path) == 0 else { throw CocoaError(.fileWriteUnknown) }
    }
}