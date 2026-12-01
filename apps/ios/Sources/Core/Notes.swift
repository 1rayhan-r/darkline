import CoreGraphics
import Foundation
import ReaderFFI

/// A note on a page as the core lists it: a sticky note, or a highlight, underline or
/// strike-through with a comment (the desktop's rules, `reader_core::notes`), with its replies.
struct PageNote: Sendable, Identifiable, Equatable {
    struct Reply: Sendable, Equatable {
        let author: String?
        let modified: String?
        let words: String
    }

    let page: Int
    /// Its place in the page's `/Annots`.
    let index: Int
    let kind: DocumentEdit.Kind
    /// Page points.
    let rect: CGRect
    /// The colour it was given (0...1 RGB).
    let colour: (Float, Float, Float)?
    let words: String
    let author: String?
    /// ISO 8601.
    let modified: String?
    /// The words a text mark covers.
    let quote: String?
    var replies: [Reply] = []

    var id: String { "\(page)-\(index)" }
    /// A sticky note (where it was put, dragged to move); else a markup's comment.
    var sticky: Bool { kind == .note }

    static func == (a: PageNote, b: PageNote) -> Bool {
        a.page == b.page && a.index == b.index && a.kind == b.kind && a.rect == b.rect && a.words == b.words && a.author == b.author
            && a.modified == b.modified && a.quote == b.quote && a.replies == b.replies
            && a.colour.map { [$0.0, $0.1, $0.2] } == b.colour.map { [$0.0, $0.1, $0.2] }
    }

    /// What VoiceOver calls its marker: its kind and first words (as the desktop's).
    var markerName: String {
        let w = Self.firstWords(words, 60)
        if !sticky, let q = quote { return Strings.commentMarker(Self.firstWords(q, 30), w) }
        return w.isEmpty ? Strings.note : Strings.noteMarker(w)
    }

    /// The day it last changed, as the person's calendar writes it (empty: unknown).
    var day: String { Self.day(modified) }

    static func day(_ iso: String?) -> String {
        guard let iso else { return "" }
        let day = ISO8601DateFormatter()
        day.formatOptions = [.withFullDate]
        guard let d = ISO8601DateFormatter().date(from: iso) ?? day.date(from: String(iso.prefix(10))) else { return "" }
        return d.formatted(Date.FormatStyle(date: .abbreviated, time: .omitted, locale: Strings.locale))
    }

    /// About `n` characters of `s`, cut at a word.
    static func firstWords(_ s: String, _ n: Int) -> String {
        let flat = s.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        guard flat.count > n else { return flat }
        let cut = String(flat.prefix(n))
        return (cut.range(of: " ", options: .backwards).map { String(cut[..<$0.lowerBound]) } ?? cut) + "…"
    }
}

/// Where a note's marker goes so it never covers text (`reader_document_note_markers`): view
/// points from the page's top left at the zoom asked for.
struct NoteMarker: Sendable, Equatable {
    let index: Int
    let frame: CGRect
    /// A markup's comment, beside its text; else a sticky note, where it was put.
    let comment: Bool
}

/// A marker's sides in view points: a note's, a comment's, and the badge with no room anywhere.
struct NoteSizes: Sendable {
    var note: CGFloat = 24
    var comment: CGFloat = 20
    var badge: CGFloat = 14
}

extension FfiDocument {
    /// Page `page`'s notes in reading order (top to bottom, then left to right), their replies
    /// with words (review states aren't replies to read); `also` the annotation at that place
    /// though it has no words yet (a highlight just made by Add note).
    func notes(page: Int, also: Int?) -> [PageNote] {
        let n = reader_document_annots(handle, UInt32(page), nil, 0)
        guard n > 0 else { return [] }
        var items = [ReaderPageAnnot](repeating: ReaderPageAnnot(), count: n)
        let got = min(reader_document_annots(handle, UInt32(page), &items, n), n)
        let all = items.prefix(got)
        func text(_ i: UInt32, _ field: Int32) -> String? {
            let len = reader_document_annot_text(handle, UInt32(page), i, UInt32(field), nil, 0)
            guard len > 0 else { return nil }
            var b = [UInt8](repeating: 0, count: len)
            let m = min(reader_document_annot_text(handle, UInt32(page), i, UInt32(field), &b, len), len)
            return String(decoding: b.prefix(m), as: UTF8.self)
        }
        let marks: Set<UInt32> = [UInt32(READER_MARKUP_HIGHLIGHT), UInt32(READER_MARKUP_UNDERLINE), UInt32(READER_MARKUP_STRIKE)]
        var out: [PageNote] = []
        for a in all where a.reply_to < 0 {
            let words = text(a.index, READER_ANNOT_CONTENTS)
            let sticky = a.kind == UInt32(READER_MARKUP_NOTE)
            guard sticky || (marks.contains(a.kind) && (words != nil || Int(a.index) == also)) else { continue }
            let replies = all.filter { $0.reply_to == Int32(a.index) && text($0.index, READER_ANNOT_STATE) == nil }.compactMap { r in
                text(r.index, READER_ANNOT_CONTENTS).map { PageNote.Reply(author: text(r.index, READER_ANNOT_AUTHOR), modified: text(r.index, READER_ANNOT_MODIFIED), words: $0) }
            }
            out.append(PageNote(page: page, index: Int(a.index), kind: DocumentEdit.Kind(rawValue: a.kind) ?? .other,
                                rect: CGRect(x: CGFloat(a.rect.x0), y: CGFloat(a.rect.y0), width: CGFloat(a.rect.x1 - a.rect.x0), height: CGFloat(a.rect.y1 - a.rect.y0)),
                                colour: a.has_color ? (a.color.0, a.color.1, a.color.2) : nil, words: words ?? "",
                                author: text(a.index, READER_ANNOT_AUTHOR), modified: text(a.index, READER_ANNOT_MODIFIED),
                                quote: sticky ? nil : text(a.index, READER_ANNOT_QUOTE), replies: replies))
        }
        return out.sorted { ($0.rect.minY, $0.rect.minX) < ($1.rect.minY, $1.rect.minX) }
    }

    /// Page `page`'s markers at `zoom` view points a page point, `room` view points free beside
    /// the page.
    func noteMarkers(page: Int, zoom: CGFloat, room: CGFloat, sizes: NoteSizes) -> [NoteMarker] {
        let n = reader_document_note_markers(handle, UInt32(page), Float(zoom), Float(room), Float(sizes.note), Float(sizes.comment), Float(sizes.badge), nil, 0)
        guard n > 0 else { return [] }
        var m = [ReaderNoteMarker](repeating: ReaderNoteMarker(), count: n)
        let got = min(reader_document_note_markers(handle, UInt32(page), Float(zoom), Float(room), Float(sizes.note), Float(sizes.comment), Float(sizes.badge), &m, n), n)
        return m.prefix(got).map { NoteMarker(index: Int($0.index), frame: CGRect(x: CGFloat($0.x), y: CGFloat($0.y), width: CGFloat($0.side), height: CGFloat($0.side)), comment: $0.comment != 0) }
    }
}
