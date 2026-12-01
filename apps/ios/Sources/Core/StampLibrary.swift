import Foundation
import UIKit
import ReaderFFI

/// The stamps one has made, the same library as the desktop's (reader-ops' edit/stamps.rs,
/// through reader_stamps_*): in the app's own folder, kept out of backups. The standard stamps
/// (Approved, Draft…) aren't in it; each is drawn with its word in the app's language, the name
/// kept here and today's date.
@MainActor
@Observable
final class StampLibrary {
    static let shared = StampLibrary()

    /// The library for an edit session's work, off the main thread (the core locks it).
    struct Handle: @unchecked Sendable {
        let pointer: OpaquePointer
    }

    /// What a stamp's fields hold: the standard stamp's word, the name, today in the app's language.
    struct Fill: Sendable {
        var word = ""
        var name = ""
        var date = ""

        func withFFI<R>(_ body: (UnsafePointer<ReaderStampFill>) -> R) -> R {
            word.withCString { w in name.withCString { n in date.withCString { d in
                var f = ReaderStampFill(word: w, name: n, date: d)
                return body(&f)
            } } }
        }
    }

    enum Standard: String, CaseIterable, Sendable {
        case approved, rejected, draft, final, confidential, received, reviewed, forComment = "for-comment"

        var word: String {
            switch self {
            case .approved: Strings.stampApproved
            case .rejected: Strings.stampRejected
            case .draft: Strings.stampDraft
            case .final: Strings.stampFinal
            case .confidential: Strings.stampConfidential
            case .received: Strings.stampReceived
            case .reviewed: Strings.stampReviewed
            case .forComment: Strings.stampForComment
            }
        }
    }

    struct Mine: Identifiable, Sendable, Equatable {
        let id: String
        let label: String
        let image: Bool
    }

    /// A text stamp of one's own as made: its words, colour and frame.
    struct Words: Sendable {
        var text: String
        var color: (Float, Float, Float)
        /// READER_STAMP_BORDER_*.
        var border: UInt32
    }

    let handle: Handle
    private(set) var mine: [Mine] = []
    private(set) var name: String = ""
    /// Bumped as the library changes, so pictures are drawn again.
    private(set) var version = 0
    @ObservationIgnored private var pictures: [String: UIImage] = [:]

    private init() {
        let dir = URL.applicationSupportDirectory.appending(path: "Stamps", directoryHint: .isDirectory)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        var d = dir
        try? d.setResourceValues(values)
        var l: OpaquePointer?
        _ = dir.withUnsafeFileSystemRepresentation { reader_stamps_open($0, &l) }
        handle = Handle(pointer: l!)
        reload()
    }

    private static func text(_ f: (UnsafeMutablePointer<UInt8>?, Int) -> Int) -> String {
        let n = f(nil, 0)
        guard n > 0 else { return "" }
        var b = [UInt8](repeating: 0, count: n)
        let m = b.withUnsafeMutableBufferPointer { f($0.baseAddress, n) }
        return String(decoding: b.prefix(min(m, n)), as: UTF8.self)
    }

    private func reload() {
        let p = handle.pointer
        mine = (0..<reader_stamps_count(p)).map { i in
            Mine(id: Self.text { reader_stamps_id(p, i, $0, $1) }, label: Self.text { reader_stamps_label(p, i, $0, $1) }, image: reader_stamps_kind(p, i) == UInt32(READER_STAMP_IMAGE))
        }
        name = Self.text { reader_stamps_name(p, $0, $1) }
        pictures = [:]
        version += 1
    }

    /// Today as the app's language writes a date ("1 Dec 2026", "1. Dez. 2026").
    static var today: String {
        let f = DateFormatter()
        f.locale = Locale(identifier: Bundle.main.preferredLocalizations.first ?? Locale.current.identifier)
        f.setLocalizedDateFormatFromTemplate("dMMMy")
        return f.string(from: .now)
    }

    func fill(_ standard: Standard?) -> Fill {
        Fill(word: standard?.word ?? "", name: name, date: Self.today)
    }

    /// Stamp `key` drawn `height` points tall (its fields filled in as placing would), or nil.
    func picture(_ key: String, standard: Standard?, height: CGFloat = 30) -> UIImage? {
        let id = "\(key)|\(height)|\(Self.today)|\(name)|\(version)"
        if let i = pictures[id] { return i }
        let scale = UITraitCollection.current.displayScale
        let px = UInt32((height * max(scale, 2)).rounded())
        var w: UInt32 = 0, h: UInt32 = 0
        let f = fill(standard)
        let p = handle.pointer
        guard f.withFFI({ fp in key.withCString { reader_stamps_render(p, $0, fp, px, 4 * px * 8, nil, 0, 0, &w, &h) } }) == READER_STATUS_OK, w > 0, h > 0 else { return nil }
        var data = [UInt8](repeating: 0, count: Int(w * h * 4))
        let ok = data.withUnsafeMutableBytes { b in
            f.withFFI { fp in key.withCString { reader_stamps_render(p, $0, fp, px, 4 * px * 8, b.baseAddress?.assumingMemoryBound(to: UInt8.self), Int(w * 4), b.count, &w, &h) } }
        }
        guard ok == READER_STATUS_OK, let provider = CGDataProvider(data: Data(data) as CFData),
              let cg = CGImage(width: Int(w), height: Int(h), bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: Int(w * 4), space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue), provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
        else { return nil }
        let image = UIImage(cgImage: cg, scale: max(scale, 2), orientation: .up)
        pictures[id] = image
        return image
    }

    /// Stamp `key`'s shape: its width over its height.
    func aspect(_ key: String, standard: Standard?) -> Double {
        guard let i = picture(key, standard: standard) else { return 3 }
        return Double(i.size.width / max(i.size.height, 1))
    }

    func addWords(_ w: Words, label: String) throws {
        var c: [Float] = [w.color.0, w.color.1, w.color.2]
        let st = label.withCString { l in w.text.withCString { t in reader_stamps_add_words(handle.pointer, l, t, &c, w.border) } }
        guard st == READER_STATUS_OK else { throw DocumentEdit.Failure(status: st, detail: FfiDocument.lastError) }
        reload()
    }

    /// An image stamp from a PNG, JPEG or PDF file's bytes; `paperOut` takes the paper out (a photo
    /// of a seal on paper), else its own transparency is kept.
    func addImage(_ data: Data, label: String, paperOut: Bool) throws {
        let st = label.withCString { l in
            data.withUnsafeBytes { b in reader_stamps_add_image(handle.pointer, l, b.bindMemory(to: UInt8.self).baseAddress, b.count, paperOut, 1) }
        }
        guard st == READER_STATUS_OK else { throw DocumentEdit.Failure(status: st, detail: FfiDocument.lastError) }
        reload()
    }

    func remove(_ m: Mine) {
        _ = m.id.withCString { reader_stamps_remove(handle.pointer, $0) }
        reload()
    }

    func setName(_ n: String) {
        _ = n.withCString { reader_stamps_set_name(handle.pointer, $0) }
        reload()
    }

    /// Added after Save to my stamps (the core kept it).
    func changed() { reload() }

    /// The library in one file, to share.
    func export() throws -> URL {
        let url = FileManager.default.temporaryDirectory.appending(path: Strings.stampsTitle + ".json")
        let st = url.withUnsafeFileSystemRepresentation { reader_stamps_export(handle.pointer, $0) }
        guard st == READER_STATUS_OK else { throw DocumentEdit.Failure(status: st, detail: FfiDocument.lastError) }
        return url
    }

    /// How many stamps an exported file added.
    func importFile(_ url: URL) throws -> Int {
        var added: UInt32 = 0
        let st = url.withUnsafeFileSystemRepresentation { reader_stamps_import(handle.pointer, $0, &added) }
        guard st == READER_STATUS_OK else { throw DocumentEdit.Failure(status: st, detail: FfiDocument.lastError) }
        reload()
        return Int(added)
    }
}
