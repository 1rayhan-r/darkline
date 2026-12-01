import CoreGraphics
import Foundation
import ReaderFFI

/// A text box's text as it's set while it's typed in place (the desktop's text box, through
/// reader_text_box_layout): its lines, how wide and tall its text is (page points, its padding
/// included), and its glyphs drawn as the saved file will draw them: `image`, at `scale` pixels a
/// point, its top left at page point `origin`. Indices are UTF-16 offsets (NSString's and
/// UITextInput's). Made off the main thread (`make`).
struct TextBoxSet: @unchecked Sendable {
    /// A line: the text it shows (`start` until `end`), its top and bottom, and the caret's x at each
    /// index from `start` to `end` (page points).
    struct Line: Sendable {
        let start: Int
        let end: Int
        let top: CGFloat
        let bottom: CGFloat
        let carets: [CGFloat]
    }

    let text: String
    let lines: [Line]
    let width: CGFloat
    let height: CGFloat
    let image: CGImage?
    let origin: CGPoint
    let scale: CGFloat

    /// The index nearest page point `p`.
    func index(at p: CGPoint) -> Int {
        guard let l = lines.first(where: { p.y < $0.bottom }) ?? lines.last, !l.carets.isEmpty else { return 0 }
        let k = l.carets.indices.min { abs(l.carets[$0] - p.x) < abs(l.carets[$1] - p.x) } ?? 0
        return l.start + k
    }

    /// The line `index` is on.
    func line(of index: Int) -> Int { max(0, lines.lastIndex { index >= $0.start } ?? 0) }

    /// The caret's x at `index` on line `k`.
    func caretX(_ k: Int, _ index: Int) -> CGFloat {
        let l = lines[k]
        let i = min(max(index, l.start), l.end) - l.start
        return l.carets.indices.contains(i) ? l.carets[i] : (l.carets.last ?? 0)
    }

    /// The box that holds the text set in `rect`: as wide as it was given, or (one that `grows`) as its
    /// text; as tall as its lines.
    func fitted(_ rect: CGRect, grows: Bool, size: CGFloat) -> CGRect {
        // A point over its widest line, whole: set again at exactly its width, rounding wrapped the last word.
        let w = grows ? max((width + 1).rounded(.up), size) : rect.width
        return CGRect(x: rect.minX, y: rect.minY, width: w, height: height)
    }

    /// Set at its width, it wraps nowhere but at its line breaks: a box that goes on growing.
    var wrapsNowhere: Bool { lines.count == text.split(separator: "\n", omittingEmptySubsequences: false).count }

    /// `text` set in a box at `rect` (page points: its top left, and the width it wraps at), `size`
    /// points high; its glyphs drawn in `color` (RGB, 0 to 1) at `scale` pixels a point when it's
    /// above 0. Nil when it can't be set (a letter no font has). Not on the main thread.
    static func make(text: String, rect: CGRect, size: CGFloat, color: (Float, Float, Float), scale: CGFloat) -> TextBoxSet? {
        var h: OpaquePointer?
        let r = ReaderRect(x0: Float(rect.minX), y0: Float(rect.minY), x1: Float(rect.maxX), y1: Float(rect.maxY))
        guard reader_text_box_layout(text, r, Float(size), &h) == READER_STATUS_OK, let h else { return nil }
        defer { reader_text_box_free(h) }
        var n = 0, nc = 0
        let lp = reader_text_box_lines(h, &n), cp = reader_text_box_carets(h, &nc)
        let carets = cp.map { Array(UnsafeBufferPointer(start: $0, count: nc)) } ?? []
        var w: Float = 0, hh: Float = 0
        reader_text_box_extent(h, &w, &hh)
        let lines: [Line] = lp.map { lp in
            (0..<n).map { i in
                let l = lp[i]
                let off = min(Int(l.carets_offset), carets.count)
                let end = min(carets.count, off + Int(l.end) - Int(l.start) + 1)
                return Line(start: Int(l.start), end: Int(l.end), top: CGFloat(l.top), bottom: CGFloat(l.bottom), carets: carets[off..<end].map { CGFloat($0) })
            }
        } ?? []
        let width = CGFloat(w), height = CGFloat(hh)
        guard scale > 0 else { return TextBoxSet(text: text, lines: lines, width: width, height: height, image: nil, origin: rect.origin, scale: 0) }
        // The box the text takes, a little over for glyphs that reach past their advance.
        let x = (rect.minX * scale - 2).rounded(.down) / scale, y = (rect.minY * scale - 2).rounded(.down) / scale
        let pw = min(4096, max(1, Int(((rect.minX + max(width, rect.width)) * scale + 2 - x * scale).rounded(.up))))
        let ph = min(4096, max(1, Int(((rect.minY + height) * scale + 2 - y * scale).rounded(.up))))
        let stride = (pw * 4 + 63) & ~63, bytes = stride * ph
        let pixels = UnsafeMutableRawPointer.allocate(byteCount: bytes, alignment: 64)
        let rgb: [Float] = [color.0, color.1, color.2]
        guard reader_text_box_draw(h, rgb, Float(scale), Float(x), Float(y), UInt32(pw), UInt32(ph), pixels.assumingMemoryBound(to: UInt8.self), stride, bytes) == READER_STATUS_OK,
              let provider = CGDataProvider(dataInfo: nil, data: pixels, size: bytes, releaseData: { _, data, _ in UnsafeMutableRawPointer(mutating: data).deallocate() })
        else {
            pixels.deallocate()
            return TextBoxSet(text: text, lines: lines, width: width, height: height, image: nil, origin: CGPoint(x: x, y: y), scale: scale)
        }
        // Premultiplied RGBA, as reader_render's.
        let image = CGImage(width: pw, height: ph, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: stride, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                            bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue), provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
        return TextBoxSet(text: text, lines: lines, width: width, height: height, image: image, origin: CGPoint(x: x, y: y), scale: scale)
    }
}
