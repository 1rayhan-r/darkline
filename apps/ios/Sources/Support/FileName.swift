import Foundation

/// A file's name as a person types it (Save as PDF, Rename): why one won't do, and the file renamed
/// where it is.
enum FileName {
    /// What a file name can't hold here: the path's separator, and the colon Files shows as one.
    private static let forbidden: [Character] = ["/", ":"]

    /// Why `name` (trimmed, without its extension) won't do; nil when it will.
    static func problem(_ name: String) -> String? {
        if name.isEmpty { return Strings.nameEmpty }
        let bad = forbidden.filter { name.contains($0) }
        return bad.isEmpty ? nil : Strings.nameCharacters(bad.map(String.init).joined(separator: " "))
    }

    /// `url` named `name` in its own folder, its extension kept.
    static func target(_ url: URL, _ name: String) -> URL {
        let ext = url.pathExtension
        return url.deletingLastPathComponent().appending(path: ext.isEmpty ? name : name + "." + ext)
    }

    /// Another file in `url`'s folder has `name` (not the file itself in other letter case).
    static func taken(_ url: URL, _ name: String) -> Bool {
        let t = target(url, name)
        return t.path.lowercased() != url.path.lowercased() && FileManager.default.fileExists(atPath: t.path)
    }

    /// The file at `from` renamed `to`, coordinated with its other readers and writers (Files, a
    /// file provider); it fails rather than replace another file.
    static func move(_ from: URL, to: URL) throws {
        let c = NSFileCoordinator()
        var coordinated: NSError?, failure: Error?
        c.coordinate(writingItemAt: from, options: .forMoving, writingItemAt: to, options: .forReplacing, error: &coordinated) { a, b in
            do {
                if a.path.lowercased() != b.path.lowercased(), FileManager.default.fileExists(atPath: b.path) { throw CocoaError(.fileWriteFileExists) }
                c.item(at: a, willMoveTo: b)
                try FileManager.default.moveItem(at: a, to: b)
                c.item(at: a, didMoveTo: b)
            } catch {
                failure = error
            }
        }
        if let e = coordinated ?? failure { throw e }
    }
}
