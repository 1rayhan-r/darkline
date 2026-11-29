import CoreGraphics
import Foundation

/// Where pages sit in the continuous vertical scroll, the desktop's layout (apps/desktop/src/
/// layout.rs, `Layout::arranged`) in Swift: pages in rows of `perRow` (1, a column; 2, a
/// spread), page 1 in the first row's second cell as a book's cover, rows right to left, each edge
/// on a device pixel. An axis has margins only where the pages overflow it (`gap` once they
/// overflow by twice that); on an axis they fit they sit in the middle. A spread's pages meet at
/// the spine, `gap` apart. Change both together.
struct PageLayout {
    struct Arrange: Equatable {
        var perRow = 1
        var cover = false
        var r2l = false
    }

    /// Space between pages and around them, in view points.
    static let gap: CGFloat = 12
    /// The widest a page gets in one column (a tablet's portrait), as a book page reads best.
    static let column: CGFloat = 980
    /// A spread is used where each page shows at least this big: 12 pt text at 9 pt.
    static let readable: CGFloat = 0.75

    let arrange: Arrange
    /// View points a page point.
    let zoom: CGFloat
    let frames: [CGRect]
    /// Each page's row, top and bottom: equal along a row and never decreasing, so the pages in a
    /// band are found by binary search whatever the arrangement.
    let rowTops: [CGFloat]
    let rowBottoms: [CGFloat]
    /// The scrollable content's size.
    let size: CGSize

    static let empty = PageLayout(arrange: .init(), zoom: 1, frames: [], rowTops: [], rowBottoms: [], size: .zero)

    /// Pages per row for a view: two (a spread) where both pages fit across it at a readable size
    /// and the view is wider than tall or the file asks for two pages side by side; else one.
    static func perRow(_ sizes: [CGSize], view: CGSize, hints: LayoutHints = .init()) -> Int {
        guard view.width > view.height || hints.twoPages else { return 1 }
        let maxW = sizes.map(\.width).max() ?? 612
        return (view.width - 3 * gap) / (2 * maxW) >= readable ? 2 : 1
    }

    /// The arrangement for `perRow`: a spread pairs pages as the file asks (cover alone, right to
    /// left), as the desktop's does.
    static func arrange(perRow: Int, hints: LayoutHints) -> Arrange {
        Arrange(perRow: perRow, cover: hints.coverAlone, r2l: hints.rightToLeft)
    }

    /// The zoom at which a row of `perRow` pages fills `width` (a column no wider than `column`),
    /// or, given `height` (Fit page), at which a whole page fits in it as well.
    static func fitZoom(_ sizes: [CGSize], width: CGFloat, perRow: Int, height: CGFloat? = nil) -> CGFloat {
        let n = CGFloat(perRow)
        let maxW = max(sizes.map(\.width).max() ?? 612, 1)
        var z = min((width - (n + 1) * gap) / n, column) / maxW
        if let height {
            let maxH = max(sizes.map(\.height).max() ?? 792, 1)
            z = min(z, (height - 2 * gap) / maxH)
        }
        return max(z, 0.01)
    }

    /// Fit page (a whole page in view) rather than fit width: the reader's choice, for every document.
    static var fitsPage: Bool { UserDefaults.standard.bool(forKey: "fit-page") }

    private init(arrange: Arrange, zoom: CGFloat, frames: [CGRect], rowTops: [CGFloat], rowBottoms: [CGFloat], size: CGSize) {
        self.arrange = arrange
        self.zoom = zoom
        self.frames = frames
        self.rowTops = rowTops
        self.rowBottoms = rowBottoms
        self.size = size
    }

    init(sizes: [CGSize], zoom: CGFloat, viewport: CGSize, scale: CGFloat, arrange a: Arrange) {
        let gap = Self.gap
        let snap = { (v: CGFloat) in (v * scale).rounded() / scale }
        let n = max(a.perRow, 1)
        let maxW = sizes.map(\.width).max() ?? 0
        // A cover leaves the first cell empty, so each pair of cells holds a spread (2-3, 4-5, ...).
        let cover = a.cover && n % 2 == 0
        let first = cover ? min(n - 1, sizes.count) : 0
        var rows: [Range<Int>] = first > 0 ? [0..<first] : []
        rows += stride(from: first, to: sizes.count, by: n).map { $0..<min($0 + n, sizes.count) }
        let rowH = { (r: Range<Int>) in sizes[r].map(\.height).max().map { $0 * zoom } ?? 0 }
        let cell = maxW * zoom
        let rowW = CGFloat(n) * cell + CGFloat(n - 1) * gap
        let pagesH = rows.map(rowH).reduce(0, +) + gap * CGFloat(max(rows.count - 1, 0))
        let margin = { (pages: CGFloat, view: CGFloat) in min(max((pages - view) * 0.5, 0), gap) }
        let width = max(viewport.width, rowW + 2 * margin(rowW, viewport.width))
        let height = max(viewport.height, pagesH + 2 * margin(pagesH, viewport.height))
        let x0 = (width - rowW) * 0.5
        var frames: [CGRect] = [], tops: [CGFloat] = [], bottoms: [CGFloat] = []
        frames.reserveCapacity(sizes.count)
        var y = (height - pagesH) * 0.5
        for r in rows {
            let top = snap(y), h = rowH(r)
            // The cover sits in the second cell, beside the spine.
            let skip = cover && r.lowerBound == 0 ? 1 : 0
            for (k, i) in r.enumerated() {
                let pw = sizes[i].width * zoom, ph = sizes[i].height * zoom
                let slot = k + skip
                let col = a.r2l ? n - 1 - slot : slot
                let cx = x0 + CGFloat(col) * (cell + gap)
                let left: CGFloat = switch n {
                case 1: (width - pw) * 0.5
                // A spread's pages meet at the spine.
                case 2 where col == 0: cx + cell - pw
                case 2: cx
                default: cx + (cell - pw) * 0.5
                }
                let l = snap(left), t = snap(top + (h - ph) * 0.5)
                frames.append(CGRect(x: l, y: t, width: snap(left + pw) - l, height: snap(top + (h - ph) * 0.5 + ph) - t))
                tops.append(top)
                bottoms.append(top + h)
            }
            y = top + h + gap
        }
        self.init(arrange: a, zoom: zoom, frames: frames, rowTops: tops, rowBottoms: bottoms, size: CGSize(width: width, height: height))
    }

    /// Pages whose rows meet the band `y0..<y1`.
    func range(_ y0: CGFloat, _ y1: CGFloat) -> Range<Int> {
        let first = partition(rowBottoms) { $0 <= y0 }
        let last = partition(rowTops) { $0 < y1 }
        return first..<max(last, first)
    }

    /// The first page of the row at height `y`, the nearer row in a gap.
    func pageAt(y: CGFloat) -> Int {
        guard !frames.isEmpty else { return 0 }
        var i = max(partition(rowTops) { $0 <= y } - 1, 0)
        if i + 1 < frames.count, y > (rowBottoms[i] + rowTops[i + 1]) * 0.5 { i += 1 }
        return row(of: i).lowerBound
    }

    /// The page at a content point: in its row, the one nearest across.
    func pageAt(_ p: CGPoint) -> Int {
        let r = row(of: pageAt(y: p.y))
        guard r.count > 1 else { return r.lowerBound }
        let off = { (j: Int) in max(frames[j].minX - p.x, p.x - frames[j].maxX, 0) }
        return r.min { off($0) < off($1) } ?? r.lowerBound
    }

    /// The pages of `i`'s row.
    func row(of i: Int) -> Range<Int> {
        guard frames.indices.contains(i) else { return i..<i }
        let t = rowTops[i]
        return partition(rowTops) { $0 < t }..<partition(rowTops) { $0 <= t }
    }

    /// The first index where `before` stops holding (it holds for a prefix).
    private func partition(_ a: [CGFloat], _ before: (CGFloat) -> Bool) -> Int {
        var lo = 0, hi = a.count
        while lo < hi {
            let m = (lo + hi) / 2
            if before(a[m]) { lo = m + 1 } else { hi = m }
        }
        return lo
    }
}
