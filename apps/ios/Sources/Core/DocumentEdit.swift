import CoreGraphics
import Foundation
import ReaderFFI

/// An editing session on a document: the core's (reader_edit_*), the desktop's model. Its
/// changes are journaled in the app's own folder as they're made, so a crash or the system
/// closing the app loses none: the next session on the file offers them back. Every call reads or
/// writes the file, so callers make them off the main thread, one at a time.
final class DocumentEdit: @unchecked Sendable {
    struct State: Equatable, Sendable {
        var revision: UInt64 = 0
        var canUndo = false
        var canRedo = false
        var unsaved = false
    }

    /// What a change redrew: part of a page (page points), or all of it.
    struct Dirty: Sendable {
        let page: Int
        let whole: Bool
        let rect: CGRect
    }

    /// A change made: the session's state, what it redrew, and the document as edited now.
    struct Change: @unchecked Sendable {
        let state: State
        let dirty: [Dirty]
        let document: PdfDocument
    }

    enum Kind: UInt32, Sendable {
        case other = 0, highlight, underline, strike, note, ink, rectangle, arrow, textBox
    }

    /// How a mark looks: colour, opacity, and the line's width (a text box's text size).
    struct Style: Equatable, Sendable {
        var red: Float, green: Float, blue: Float
        var opacity: Float = 1
        var width: Float = 2

        var ffi: ReaderMarkupStyle { ReaderMarkupStyle(color: (red, green, blue), opacity: opacity, width: width) }
    }

    struct Annotation: Sendable, Identifiable {
        let id: UInt64
        let kind: Kind
        let movable: Bool
        let resizable: Bool
        let restylable: Bool
        let rect: CGRect
        let style: Style
        let text: String
    }

    struct Failure: Error {
        let status: ReaderStatus
        let detail: String
    }

    private let handle: OpaquePointer
    private let original: FfiDocument

    /// Begins editing `document`, its journal in `journal` under `key` (the file's path).
    init(document: FfiDocument, password: [UInt8]?, journal: URL, key: String) throws {
        try? FileManager.default.createDirectory(at: journal, withIntermediateDirectories: true)
        var e: OpaquePointer?
        let status = journal.withUnsafeFileSystemRepresentation { dir in
            key.withCString { k in
                password.map { p in p.withUnsafeBufferPointer { reader_edit_begin(document.handle, $0.baseAddress, $0.count, dir, k, &e) } }
                    ?? reader_edit_begin(document.handle, nil, 0, dir, k, &e)
            }
        }
        guard status == READER_STATUS_OK, let e else { throw Failure(status: status, detail: FfiDocument.lastError) }
        handle = e
        original = document
    }

    deinit { reader_edit_end(handle) }

    /// Edits a session that ended without saving left in the journal (0: none, or the file changed).
    var recoverable: Int { Int(reader_edit_recoverable(handle)) }

    var state: State {
        var s = ReaderEditState()
        _ = reader_edit_state(handle, &s)
        return Self.state(s)
    }

    func recover() throws -> Change { try change { reader_edit_recover(handle, &$0) } }
    func discard() throws -> Change { try change { reader_edit_discard(handle, &$0) } }
    func undo() throws -> Change { try change { reader_edit_undo(handle, &$0) } }
    func redo() throws -> Change { try change { reader_edit_redo(handle, &$0) } }

    /// Marks the selection's text (highlight, underline or strike-through): one step over its pages.
    func mark(_ selection: TextSelection, _ kind: Kind, _ style: Style) throws -> Change {
        var st = style.ffi
        return try change { s in selection.withHandle { reader_edit_mark_selection(handle, $0, kind.rawValue, &st, &s) } }
    }

    /// Adds ink to `page`: strokes of points (page points) with the pen's pressure 0...1.
    func addInk(page: Int, strokes: [[(CGPoint, CGFloat)]], style: Style) throws -> Change {
        let points = strokes.flatMap { $0 }.map { ReaderInkPoint(x: Float($0.0.x), y: Float($0.0.y), pressure: Float($0.1)) }
        let lengths = strokes.map { UInt32($0.count) }
        var st = style.ffi
        return try change { s in reader_edit_add_ink(handle, UInt32(page), points, lengths, lengths.count, &st, &s) }
    }

    func addNote(page: Int, at p: CGPoint, text: String, style: Style) throws -> Change {
        var st = style.ffi
        return try change { s in reader_edit_add_note(handle, UInt32(page), Float(p.x), Float(p.y), text, &st, &s) }
    }

    /// A rectangle (`from`, `to` its corners) or an arrow (from its tail to its head).
    func addShape(page: Int, _ kind: Kind, from a: CGPoint, to b: CGPoint, style: Style) throws -> Change {
        var st = style.ffi
        return try change { s in reader_edit_add_shape(handle, UInt32(page), kind.rawValue, Float(a.x), Float(a.y), Float(b.x), Float(b.y), &st, &s) }
    }

    func addTextBox(page: Int, rect: CGRect, text: String, style: Style) throws -> Change {
        var st = style.ffi
        return try change { s in reader_edit_add_text_box(handle, UInt32(page), Self.ffi(rect), text, &st, &s) }
    }

    func move(page: Int, id: UInt64, to rect: CGRect) throws -> Change {
        try change { s in reader_edit_move_annot(handle, UInt32(page), id, Self.ffi(rect), &s) }
    }

    /// A new look, and for a note or a text box new text (nil keeps it).
    func restyle(page: Int, id: UInt64, style: Style, text: String?) throws -> Change {
        var st = style.ffi
        return try change { s in
            if let text { text.withCString { reader_edit_restyle_annot(handle, UInt32(page), id, &st, $0, &s) } } else { reader_edit_restyle_annot(handle, UInt32(page), id, &st, nil, &s) }
        }
    }

    func delete(page: Int, ids: [UInt64]) throws -> Change {
        try change { s in reader_edit_delete_annots(handle, UInt32(page), ids, ids.count, &s) }
    }

    /// The topmost annotation under `p` (page points) of `page`.
    func hit(page: Int, at p: CGPoint) -> UInt64? {
        var id: UInt64 = 0
        guard reader_edit_hit(handle, UInt32(page), Float(p.x), Float(p.y), &id) == READER_STATUS_OK, id != 0 else { return nil }
        return id
    }

    /// Page `page`'s annotations as edited now, bottom to top.
    func annotations(page: Int) -> [Annotation] {
        var a: OpaquePointer?
        guard reader_edit_annots(handle, UInt32(page), &a) == READER_STATUS_OK, let a else { return [] }
        defer { reader_annots_free(a) }
        var n = 0, len = 0
        guard let items = reader_annots_items(a, &n) else { return [] }
        let strings = reader_annots_strings(a, &len)
        return (0..<n).map { i in
            let it = items[i]
            let text = strings.map { String(decoding: UnsafeBufferPointer(start: $0 + Int(it.text_offset), count: Int(it.text_len)), as: UTF8.self) } ?? ""
            return Annotation(id: it.id, kind: Kind(rawValue: it.kind) ?? .other,
                              movable: it.abilities & UInt32(READER_ANNOT_MOVABLE) != 0,
                              resizable: it.abilities & UInt32(READER_ANNOT_RESIZABLE) != 0,
                              restylable: it.abilities & UInt32(READER_ANNOT_RESTYLABLE) != 0,
                              rect: CGRect(x: CGFloat(it.rect.x0), y: CGFloat(it.rect.y0), width: CGFloat(it.rect.x1 - it.rect.x0), height: CGFloat(it.rect.y1 - it.rect.y0)),
                              style: Style(red: it.style.color.0, green: it.style.color.1, blue: it.style.color.2, opacity: it.style.opacity, width: it.style.width),
                              text: text)
        }
    }

    /// Saves into the document's own file: written beside it and renamed over it (atomic), from its
    /// path (the caller holds its security scope and coordinates the write).
    func save() throws -> State {
        var report = ReaderSaveReport(), s = ReaderEditState()
        let status = reader_edit_save(handle, -1, &report, &s)
        guard status == READER_STATUS_OK else { throw Failure(status: status, detail: FfiDocument.lastError) }
        return Self.state(s)
    }

    /// Saves the document as edited to a new file at `url`; the session goes on from it.
    func save(as url: URL) throws -> State {
        var report = ReaderSaveReport(), s = ReaderEditState()
        let status = url.withUnsafeFileSystemRepresentation { reader_edit_save_as(handle, $0, -1, nil, &report, &s) }
        guard status == READER_STATUS_OK else { throw Failure(status: status, detail: FfiDocument.lastError) }
        return Self.state(s)
    }

    // MARK: -

    /// Makes a change, then reads what it redrew and the document as it is now.
    private func change(_ call: (inout ReaderEditState) -> ReaderStatus) throws -> Change {
        var s = ReaderEditState()
        let status = call(&s)
        guard status == READER_STATUS_OK else { throw Failure(status: status, detail: FfiDocument.lastError) }
        // What it redrew, copied out under the session's lock.
        var records = [ReaderDirty](repeating: ReaderDirty(), count: reader_edit_dirty(handle, nil, 0))
        let n = min(reader_edit_dirty(handle, &records, records.count), records.count)
        let dirty: [Dirty] = records.prefix(n).map { d in
            Dirty(page: Int(d.page), whole: d.whole != 0,
                  rect: CGRect(x: CGFloat(d.rect.x0), y: CGFloat(d.rect.y0), width: CGFloat(d.rect.x1 - d.rect.x0), height: CGFloat(d.rect.y1 - d.rect.y0)))
        }
        var doc: OpaquePointer?
        guard reader_edit_document(handle, &doc) == READER_STATUS_OK, let doc else { throw Failure(status: READER_STATUS_INTERNAL, detail: FfiDocument.lastError) }
        return Change(state: Self.state(s), dirty: dirty, document: FfiDocument(edited: doc, like: original))
    }

    private static func state(_ s: ReaderEditState) -> State {
        State(revision: s.revision, canUndo: s.can_undo != 0, canRedo: s.can_redo != 0, unsaved: s.unsaved != 0)
    }

    private static func ffi(_ r: CGRect) -> ReaderRect {
        ReaderRect(x0: Float(r.minX), y0: Float(r.minY), x1: Float(r.maxX), y1: Float(r.maxY))
    }
}
