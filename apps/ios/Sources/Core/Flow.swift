import CoreGraphics
import Foundation
import ReaderFFI

/// A document's pages flowed for reading (reading mode): the core's blocks in reading order
/// (reader_flow, `reader.flow/1`), parsed off the main thread. Pages are 0-based here; the JSON's
/// are 1-based and are converted as it's read.
struct FlowBlock: Sendable {
    enum Kind: Sendable, Equatable {
        /// Before each page's first block; `empty`: the page has no text; `form`: it's mostly a
        /// form to fill in, best read and filled as the page.
        case page(empty: Bool, form: Bool = false)
        case title, heading(Int), para, caption, code, list(ordered: Bool), footnote(n: Int, mark: String), figure, table
    }

    /// A run of text: its style, and a footnote it marks or a link it holds.
    struct Span: Sendable {
        let text: String
        var bold = false, italic = false, code = false, sup = false
        var note: Int?
        var uri: String?
        /// A link to a page (0-based) and the point at its top (page points).
        var page: Int?
        var top: CGFloat?
    }

    struct ListItem: Sendable {
        let depth: Int
        let number: String?
        let spans: [Span]
    }

    /// Where the block is on a page: its lines (page points, from the page's top left).
    struct Source: Sendable {
        let page: Int
        let rects: [CGRect]
    }

    let kind: Kind
    /// The page it starts on (a page marker's own page).
    let page: Int
    let source: [Source]
    var spans: [Span] = []
    var items: [ListItem] = []
    var lines: [String] = []
    /// A figure's or table's place on its page, to draw at screen size.
    var region: (page: Int, rect: CGRect)?
    var alt: String?
    var rows: [[String]] = []
    var headerRows = 0
    /// A table's grid as a reading view sets it (the core's `kept` and `cells`): its kept columns
    /// (those that hold something), and each cell where it starts, over `rows` rows and `cols` kept
    /// columns from kept column `at`; the cells a merged one covers aren't cells.
    var keptColumns = 0
    var cells: [(row: Int, rows: Int, at: Int, cols: Int, text: String)] = []
    /// A table found by its rules (lattice or hybrid), best read as text; an unruled one (stream)
    /// is best shown as its region.
    var ruled = false
    /// The window it was flowed in (its first page and how many, 0-based) and its index among that
    /// flow's blocks: its place for the core's calls (reader_flow_copy).
    var flow: (first: Int, count: Int, index: Int) = (0, 0, 0)

    /// Which block it is, the same whichever window flowed it: its page and its first line's place.
    var key: String {
        let r = source.first?.rects.first ?? region?.rect ?? .zero
        return "\(page):\(Int(r.minX)):\(Int(r.minY)):\(kind)"
    }

    /// Its words, as plain text (search, VoiceOver, Contents).
    var text: String {
        switch kind {
        case .list: items.map { $0.spans.map(\.text).joined() }.joined(separator: "\n")
        case .code: lines.joined(separator: "\n")
        case .figure: alt ?? ""
        case .table: rows.map { $0.joined(separator: " ") }.joined(separator: "\n")
        default: spans.map(\.text).joined()
        }
    }
}

/// Figures a reading view sets together as a gallery (the core's `runs`): each figure's block and
/// its own caption's, a caption under them all, and whether the tiles start at the right; indices
/// into the window's blocks as kept here.
struct FlowRun: Sendable {
    let figures: [(block: Int, caption: Int?)]
    let shared: Int?
    let rtl: Bool
}

enum Flow {
    /// Pages `first..<first + count` flowed (0-based), or nil when cancelled or failed.
    static func blocks(_ document: FfiDocument, first: Int, count: Int, cancel: Cancel) -> [FlowBlock]? {
        window(document, first: first, count: count, cancel: cancel)?.blocks
    }

    /// The same, with the document's body text size in points (nil without text): a figure drawn
    /// at its page's scale to the reading text.
    static func window(_ document: FfiDocument, first: Int, count: Int, cancel: Cancel) -> (blocks: [FlowBlock], bodySize: CGFloat?, runs: [FlowRun])? {
        var s: OpaquePointer?
        guard reader_flow(document.handle, UInt32(first), UInt32(count), cancel.handle, &s) == READER_STATUS_OK, let s else { return nil }
        defer { reader_string_free(s) }
        var len = 0
        guard let bytes = reader_string_utf8(s, &len), !cancel.isCancelled else { return nil }
        let data = Data(bytesNoCopy: UnsafeMutableRawPointer(mutating: bytes), count: len, deallocator: .none)
        guard let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any], let blocks = root["blocks"] as? [[String: Any]] else { return nil }
        let body = (root["body_size"] as? Double).flatMap { $0 > 1 ? CGFloat($0) : nil }
        // Each with its window and its index among the core's blocks (some aren't kept here).
        let kept = blocks.enumerated().compactMap { i, b in block(b).map { kept -> FlowBlock in
            var kept = kept
            kept.flow = (first, count, i)
            return kept
        } }
        // The runs, by the blocks kept here: one with a block that isn't is left out.
        let at = Dictionary(uniqueKeysWithValues: kept.enumerated().map { ($1.flow.index, $0) })
        let runs = ((root["runs"] as? [[String: Any]]) ?? []).compactMap { r -> FlowRun? in
            guard let list = r["figures"] as? [[Any]], !list.isEmpty else { return nil }
            var figures: [(block: Int, caption: Int?)] = []
            for f in list {
                guard let b = (f.first as? Int).flatMap({ at[$0] }) else { return nil }
                let caption = f.count > 1 ? f[1] as? Int : nil
                if let c = caption, at[c] == nil { return nil }
                figures.append((b, caption.flatMap { at[$0] }))
            }
            let shared = r["shared"] as? Int
            if let s = shared, at[s] == nil { return nil }
            return FlowRun(figures: figures, shared: shared.flatMap { at[$0] }, rtl: r["rtl"] as? Bool ?? false)
        }
        return (kept, body, runs)
    }

    private static func rect(_ v: Any?) -> CGRect? {
        guard let a = v as? [Double], a.count == 4 else { return nil }
        return CGRect(x: a[0], y: a[1], width: a[2] - a[0], height: a[3] - a[1])
    }

    private static func spans(_ v: Any?) -> [FlowBlock.Span] {
        ((v as? [[String: Any]]) ?? []).map { s in
            var span = FlowBlock.Span(text: s["text"] as? String ?? "")
            span.bold = s["bold"] as? Bool ?? false
            span.italic = s["italic"] as? Bool ?? false
            span.code = s["code"] as? Bool ?? false
            span.sup = s["sup"] as? Bool ?? false
            span.note = s["note"] as? Int
            if let link = s["link"] as? [String: Any] {
                span.uri = link["uri"] as? String
                if let p = link["page"] as? Int { span.page = p - 1 }
                span.top = (link["top"] as? Double).map { CGFloat($0) }
            }
            return span
        }
    }

    private static func block(_ b: [String: Any]) -> FlowBlock? {
        let source: [FlowBlock.Source] = ((b["source"] as? [[String: Any]]) ?? []).compactMap { s in
            guard let p = s["page"] as? Int else { return nil }
            return FlowBlock.Source(page: p - 1, rects: ((s["rects"] as? [Any]) ?? []).compactMap(rect))
        }
        let region: (page: Int, rect: CGRect)? = (b["region"] as? [String: Any]).flatMap { r in
            guard let p = r["page"] as? Int, let rect = rect(r["rect"]) else { return nil }
            return (p - 1, rect)
        }
        let page = (b["page"] as? Int).map { $0 - 1 } ?? source.first?.page ?? region?.page ?? 0
        let kind: FlowBlock.Kind
        switch b["kind"] as? String {
        case "page": kind = .page(empty: b["empty"] as? Bool ?? false, form: b["reflows"] as? Bool == false)
        case "title": kind = .title
        case "heading": kind = .heading(min(max(b["level"] as? Int ?? 2, 1), 6))
        case "para": kind = .para
        case "caption": kind = .caption
        case "code": kind = .code
        case "list": kind = .list(ordered: b["ordered"] as? Bool ?? false)
        case "footnote": kind = .footnote(n: b["n"] as? Int ?? 0, mark: b["mark"] as? String ?? "\(b["n"] as? Int ?? 0)")
        case "figure" where region != nil: kind = .figure
        case "table" where region != nil: kind = .table
        default: kind = .para
        }
        var block = FlowBlock(kind: kind, page: page, source: source)
        block.spans = spans(b["spans"])
        block.items = ((b["items"] as? [[String: Any]]) ?? []).map { FlowBlock.ListItem(depth: $0["depth"] as? Int ?? 0, number: ($0["number"] as? String) ?? ($0["number"] as? Int).map(String.init), spans: spans($0["spans"])) }
        block.lines = (b["lines"] as? [String]) ?? []
        block.region = region
        block.alt = b["alt"] as? String
        block.rows = (b["rows"] as? [[String]]) ?? []
        block.headerRows = b["header_rows"] as? Int ?? 0
        block.keptColumns = (b["kept"] as? [Int])?.count ?? 0
        block.cells = ((b["cells"] as? [[String: Any]]) ?? []).compactMap { c in
            guard let row = c["row"] as? Int, let at = c["at"] as? Int, row >= 0, at >= 0 else { return nil }
            return (row, max(c["rows"] as? Int ?? 1, 1), at, max(c["cols"] as? Int ?? 1, 1), c["text"] as? String ?? "")
        }
        block.ruled = ["lattice", "hybrid"].contains(b["method"] as? String ?? "")
        // A block of unknown kind with no words of its own (and no region to draw) shows nothing.
        if case .para = kind, block.spans.isEmpty, block.items.isEmpty, block.lines.isEmpty { return nil }
        return block
    }
}
