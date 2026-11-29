import UIKit

/// The page surface: a UIKit scroll view whose content holds the pages, laid out from their sizes
/// before any pixel exists. Each page shows a cheap preview at once and sharp tiles for the zoom on
/// top; a pinch scales what's there until the sharp tiles for the new zoom cover the view, and only
/// then are the old ones let go, so nothing goes blank or flashes. Rendering runs on `TileStore`'s
/// workers; page views are pooled, so a thousand-page document costs what a screen does.
@MainActor
final class ReaderController: UIViewController, UIScrollViewDelegate, UIGestureRecognizerDelegate, @preconcurrency UIEditMenuInteractionDelegate {
    private let session: ReaderSession
    private var doc: PdfDocument { session.document }
    private let sizes: [CGSize]
    private let scroll = UIScrollView()
    private let content = UIView()
    /// Each page's frame in the content at zoom 1.
    private var frames: [CGRect] = []
    /// Content points a page point at zoom 1.
    private var fit: CGFloat = 1
    private var laidOutWidth: CGFloat = 0
    private var views: [Int: PageView] = [:]
    private var spare: [PageView] = []
    private let store: TileStore
    /// The sharp tiles' scale, in 1/64 pixels a page point.
    private var level = 0
    private var zooming = false
    private let hitches = HitchMeter()
    private var texts: [Int: PageText] = [:]
    private var links: [Int: [PageLink]] = [:]
    private var selection: (page: Int, range: ClosedRange<Int>)?
    private var selectionAnchor: Int?
    private var editMenu: UIEditMenuInteraction!
    private var firstPixels = false
    private var firstSharp = false
    private var initialPage: Int?

    private static let tile: CGFloat = 512
    private static let margin: CGFloat = 8
    private static let gap: CGFloat = 12

    init(session: ReaderSession) {
        self.session = session
        sizes = session.document.pageSizes
        let budget = min(Int(ProcessInfo.processInfo.physicalMemory / 48), 128 << 20)
        store = TileStore(budget: budget, workers: 3, name: "tiles")
        initialPage = session.currentPage
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = Palette.canvas
        scroll.frame = view.bounds
        scroll.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        scroll.delegate = self
        scroll.minimumZoomScale = 1
        scroll.maximumZoomScale = 8
        scroll.contentInsetAdjustmentBehavior = .automatic
        scroll.showsHorizontalScrollIndicator = false
        scroll.backgroundColor = Palette.canvas
        scroll.addSubview(content)
        view.addSubview(scroll)

        let double = UITapGestureRecognizer(target: self, action: #selector(doubleTap(_:)))
        double.numberOfTapsRequired = 2
        let single = UITapGestureRecognizer(target: self, action: #selector(singleTap(_:)))
        single.require(toFail: double)
        let press = UILongPressGestureRecognizer(target: self, action: #selector(longPress(_:)))
        press.minimumPressDuration = 0.35
        for g in [double, single, press] as [UIGestureRecognizer] { scroll.addGestureRecognizer(g) }
        editMenu = UIEditMenuInteraction(delegate: self)
        scroll.addInteraction(editMenu)

        NotificationCenter.default.addObserver(self, selector: #selector(memoryWarning), name: UIApplication.didReceiveMemoryWarningNotification, object: nil)
        session.surface = self
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        guard view.bounds.width > 0, view.bounds.width != laidOutWidth else { return }
        let keep = laidOutWidth > 0 ? session.currentPage : (initialPage ?? 0)
        layout()
        show(page: keep, point: nil)
        initialPage = nil
    }

    // MARK: Layout

    private func layout() {
        laidOutWidth = view.bounds.width
        let width = view.bounds.width
        let column = min(width - 2 * Self.margin, 980)
        fit = column / (sizes.map(\.width).max() ?? 612)
        var y = Self.margin
        frames = sizes.map { s in
            let r = CGRect(x: ((width - s.width * fit) / 2).rounded(), y: y, width: (s.width * fit).rounded(), height: (s.height * fit).rounded())
            y = r.maxY + Self.gap
            return r
        }
        scroll.zoomScale = 1
        content.frame = CGRect(x: 0, y: 0, width: width, height: y - Self.gap + Self.margin)
        scroll.contentSize = content.frame.size
        for v in views.values { recycle(v) }
        views = [:]
        level = levelFor(zoom: 1)
        update()
    }

    private var screenScale: CGFloat { view.window?.screen.scale ?? traitCollection.displayScale }

    /// Sharp tiles' scale for `zoom`: rounded up to a quarter octave, so a small zoom change keeps the
    /// tiles there and they're never softer than the screen.
    private func levelFor(zoom: CGFloat) -> Int {
        let steps = (log2(max(zoom, 1)) * 4).rounded(.up)
        let s = fit * screenScale * pow(2, steps / 4)
        return Int((s * 64).rounded())
    }

    private var previewScale: CGFloat { fit * screenScale * 0.4 }

    /// The pages whose frames meet `rect` (content, zoom 1).
    private func pages(meeting rect: CGRect) -> Range<Int> {
        guard !frames.isEmpty else { return 0..<0 }
        var lo = 0, hi = frames.count
        while lo < hi {
            let m = (lo + hi) / 2
            if frames[m].maxY < rect.minY { lo = m + 1 } else { hi = m }
        }
        var end = lo
        while end < frames.count, frames[end].minY <= rect.maxY { end += 1 }
        return lo..<max(lo, end)
    }

    private var visibleRect: CGRect { scroll.convert(scroll.bounds, to: content) }

    // MARK: Pages and tiles

    private func update() {
        guard !frames.isEmpty else { return }
        let vis = visibleRect
        let near = vis.insetBy(dx: 0, dy: -vis.height)
        let range = pages(meeting: near)
        for (i, v) in views where !range.contains(i) {
            recycle(v)
            views[i] = nil
        }
        var wanted = Set<TileStore.Key>()
        for i in range {
            let v = views[i] ?? dequeue()
            if views[i] == nil {
                v.show(page: i, frame: frames[i], scale: fit, count: frames.count)
                views[i] = v
                applyHighlights(v)
            }
            wanted.insert(preview(i, v, vis))
        }
        if !zooming {
            let sharp = vis.insetBy(dx: 0, dy: -vis.height / 2)
            for i in pages(meeting: sharp) {
                guard let v = views[i] else { continue }
                for t in neededTiles(i, in: sharp) {
                    wanted.insert(t.key)
                    requestTile(t.key, frame: t.frame, rect: t.rect, v, vis)
                }
            }
        }
        store.cancel { wanted.contains($0) }
        trackPage(vis)
    }

    private func dequeue() -> PageView {
        let v = spare.popLast() ?? PageView(frame: .zero)
        content.addSubview(v)
        return v
    }

    private func recycle(_ v: PageView) {
        v.removeFromSuperview()
        v.removeTiles { _ in true }
        spare.append(v)
    }

    /// Asks for page `i`'s preview, which stays until the page leaves; returns its key.
    private func preview(_ i: Int, _ v: PageView, _ vis: CGRect) -> TileStore.Key {
        let key = TileStore.Key(page: i, level: TileStore.preview, x: 0, y: 0)
        guard v.previewLayer.contents == nil else { return key }
        if let image = store.cached(key) {
            v.setPreview(image)
            return key
        }
        let s = previewScale
        let rect = CGRect(x: 0, y: 0, width: (sizes[i].width * s).rounded(.up), height: (sizes[i].height * s).rounded(.up))
        let doc = self.doc
        // Previews come before sharp tiles: by distance alone, at a tenth of it.
        store.request(key, priority: distance(frames[i], vis) / 10, work: { doc.render(page: i, scale: s, rect: rect, cancel: $0) }) { [weak self] image in
            guard let self, let v = self.views[i], v.page == i else { return }
            v.setPreview(image.image)
            if !self.firstPixels, self.frames[i].intersects(self.visibleRect) {
                self.firstPixels = true
                Perf.firstPage(sharp: false, opened: self.session.opened, pages: self.frames.count)
            }
        }
        return key
    }

    private struct Needed {
        let key: TileStore.Key
        /// Pixels at the level.
        let rect: CGRect
        /// The tile's frame in the page view.
        let frame: CGRect
    }

    /// The tiles at the current level covering `area`'s part of page `i`.
    private func neededTiles(_ i: Int, in area: CGRect) -> [Needed] {
        let page = frames[i]
        let part = area.intersection(page)
        guard !part.isNull, part.width > 0, part.height > 0 else { return [] }
        let s = CGFloat(level) / 64
        let k = s / fit
        let px = CGRect(x: (part.minX - page.minX) * k, y: (part.minY - page.minY) * k, width: part.width * k, height: part.height * k)
        let w = (sizes[i].width * s).rounded(.up), h = (sizes[i].height * s).rounded(.up)
        let t = Self.tile
        var out: [Needed] = []
        for ty in Int(px.minY / t)...max(Int(px.minY / t), Int((min(px.maxY, h) - 1) / t)) {
            for tx in Int(px.minX / t)...max(Int(px.minX / t), Int((min(px.maxX, w) - 1) / t)) {
                let r = CGRect(x: CGFloat(tx) * t, y: CGFloat(ty) * t, width: min(t, w - CGFloat(tx) * t), height: min(t, h - CGFloat(ty) * t))
                guard r.width > 0, r.height > 0 else { continue }
                out.append(Needed(key: .init(page: i, level: level, x: tx, y: ty), rect: r, frame: CGRect(x: r.minX / k, y: r.minY / k, width: r.width / k, height: r.height / k)))
            }
        }
        return out
    }

    private func requestTile(_ key: TileStore.Key, frame: CGRect, rect: CGRect, _ v: PageView, _ vis: CGRect) {
        guard v.tiles[key] == nil else { return }
        if let image = store.cached(key) {
            v.addTile(key, image: image, frame: frame, z: 2)
            settle(key.page)
            return
        }
        let page = frames[key.page]
        let center = CGRect(x: page.minX + frame.minX, y: page.minY + frame.minY, width: frame.width, height: frame.height)
        let s = CGFloat(key.level) / 64
        let doc = self.doc
        store.request(key, priority: distance(center, vis), work: { doc.render(page: key.page, scale: s, rect: rect, cancel: $0) }) { [weak self] image in
            guard let self, key.level == self.level, let v = self.views[key.page], v.page == key.page else { return }
            v.addTile(key, image: image.image, frame: frame, z: 2)
            self.settle(key.page)
        }
    }

    /// Once the current level covers the visible part of page `i`, earlier levels' tiles go.
    private func settle(_ i: Int) {
        guard let v = views[i] else { return }
        let vis = visibleRect
        let needed = neededTiles(i, in: vis)
        guard needed.allSatisfy({ v.tiles[$0.key] != nil }) else { return }
        let level = self.level
        v.removeTiles { $0.level != level }
        if !firstSharp, !needed.isEmpty {
            firstSharp = true
            Perf.firstPage(sharp: true, opened: session.opened, pages: frames.count)
            Perf.memory("first-page")
        }
    }

    private func distance(_ r: CGRect, _ vis: CGRect) -> Double {
        let dy = max(0, max(r.minY - vis.maxY, vis.minY - r.maxY))
        let dx = max(0, max(r.minX - vis.maxX, vis.minX - r.maxX))
        return Double(dx + dy) + Double(abs(r.midY - vis.midY)) / 100
    }

    private func trackPage(_ vis: CGRect) {
        let r = pages(meeting: CGRect(x: 0, y: vis.midY, width: 1, height: 1))
        let p = r.isEmpty ? min(pages(meeting: vis).lowerBound, frames.count - 1) : r.lowerBound
        if p != session.currentPage { session.currentPage = p }
    }

    @objc private func memoryWarning() {
        let shown = Set(views.flatMap { $0.value.tiles.keys })
        store.purge { shown.contains($0) }
        texts = [:]
        links = [:]
        FfiDocument.trim()
        Perf.memory("warning")
    }

    // MARK: Moving

    /// Puts page `page` (at `point`, page points, when given) at the top of the view, at once.
    func show(page: Int, point: CGPoint?) {
        guard frames.indices.contains(page) else { return }
        let z = scroll.zoomScale
        let f = frames[page]
        let inset = scroll.adjustedContentInset
        var y = (f.minY + (point?.y ?? 0) * fit) * z - inset.top - (point == nil ? Self.margin : 24)
        y = min(max(y, -inset.top), max(-inset.top, scroll.contentSize.height - scroll.bounds.height + inset.bottom))
        var x = scroll.contentOffset.x
        if let point, z > 1.01 {
            x = min(max(0, (f.minX + point.x * fit) * z - 24), scroll.contentSize.width - scroll.bounds.width)
        }
        scroll.contentOffset = CGPoint(x: x, y: y)
        update()
    }

    /// Makes the current search hit visible if it isn't.
    func revealCurrentHit() {
        guard let (page, rects) = session.currentHitRects, let first = rects.first else { return }
        let r = first.applying(.init(scaleX: fit, y: fit)).offsetBy(dx: frames[page].minX, dy: frames[page].minY)
        if !visibleRect.insetBy(dx: 0, dy: 40).contains(r) { show(page: page, point: CGPoint(x: first.minX, y: max(0, first.minY - 60))) }
        updateHighlights()
    }

    func updateHighlights() {
        for v in views.values { applyHighlights(v) }
    }

    private func applyHighlights(_ v: PageView) {
        let h = session.hits(on: v.page)
        v.setHits(h.hits, current: h.current)
        if let s = selection, s.page == v.page, let t = texts[s.page] { v.setSelection(rects(t, s.range)) } else { v.setSelection([]) }
    }

    // MARK: UIScrollViewDelegate

    func viewForZooming(in scrollView: UIScrollView) -> UIView? { content }

    func scrollViewDidScroll(_ scrollView: UIScrollView) { update() }

    func scrollViewWillBeginZooming(_ scrollView: UIScrollView, with view: UIView?) {
        zooming = true
        hideMenu()
    }

    func scrollViewDidEndZooming(_ scrollView: UIScrollView, with view: UIView?, atScale scale: CGFloat) {
        zooming = false
        level = levelFor(zoom: scale)
        update()
    }

    func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
        hitches.start()
        hideMenu()
    }

    func scrollViewDidEndDragging(_ scrollView: UIScrollView, willDecelerate decelerate: Bool) {
        if !decelerate { scrollEnded() }
    }

    func scrollViewDidEndDecelerating(_ scrollView: UIScrollView) { scrollEnded() }

    private func scrollEnded() {
        hitches.stop("\(frames.count)p")
        Perf.memory("scroll")
        session.pageSettled()
    }

    // MARK: Gestures

    /// The page and page point under `p` (in the scroll view).
    private func pagePoint(_ p: CGPoint) -> (page: Int, point: CGPoint)? {
        let c = scroll.convert(p, to: content)
        guard let i = pages(meeting: CGRect(x: c.x, y: c.y, width: 1, height: 1)).first, frames[i].contains(c) else { return nil }
        return (i, CGPoint(x: (c.x - frames[i].minX) / fit, y: (c.y - frames[i].minY) / fit))
    }

    @objc private func doubleTap(_ g: UITapGestureRecognizer) {
        if scroll.zoomScale > 1.01 {
            scroll.setZoomScale(1, animated: true)
        } else {
            let c = g.location(in: content)
            let z: CGFloat = 2.5
            let size = CGSize(width: scroll.bounds.width / z, height: scroll.bounds.height / z)
            scroll.zoom(to: CGRect(x: c.x - size.width / 2, y: c.y - size.height / 2, width: size.width, height: size.height), animated: true)
        }
    }

    @objc private func singleTap(_ g: UITapGestureRecognizer) {
        if let (page, point) = pagePoint(g.location(in: scroll)) {
            if links[page] == nil { links[page] = doc.links(page: page) }
            if let link = links[page]?.first(where: { $0.rect.insetBy(dx: -4, dy: -4).contains(point) }) {
                clearSelection()
                session.go(to: link.destination)
                return
            }
        }
        if selection != nil {
            clearSelection()
            return
        }
        session.chromeHidden.toggle()
    }

    @objc private func longPress(_ g: UILongPressGestureRecognizer) {
        guard let (page, point) = pagePoint(g.location(in: scroll)) else { return }
        switch g.state {
        case .began:
            hideMenu()
            withText(page) { [weak self] t in
                guard let self, let w = self.word(t, at: point) else { return }
                self.selectionAnchor = w
                self.select(page, w...w)
                if g.state != .began && g.state != .changed { self.presentMenu() }
            }
        case .changed:
            guard let s = selection, s.page == page, let anchor = selectionAnchor, let t = texts[page], let w = word(t, at: point) else { return }
            select(page, min(anchor, w)...max(anchor, w))
        case .ended:
            if selection != nil { presentMenu() }
        default:
            break
        }
    }

    private func withText(_ page: Int, _ then: @escaping @MainActor (PageText) -> Void) {
        if let t = texts[page] { return then(t) }
        let doc = self.doc
        DispatchQueue.global(qos: .userInitiated).async {
            let t = doc.text(page: page)
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    self.texts[page] = t
                    then(t)
                }
            }
        }
    }

    /// The word at `p` (page points), or the nearest on its line.
    private func word(_ t: PageText, at p: CGPoint) -> Int? {
        if let i = t.words.firstIndex(where: { $0.rect.insetBy(dx: -2, dy: -2).contains(p) }) { return i }
        return t.words.indices.min { d(t.words[$0].rect, p) < d(t.words[$1].rect, p) }
    }

    private func d(_ r: CGRect, _ p: CGPoint) -> CGFloat {
        let dx = max(0, max(r.minX - p.x, p.x - r.maxX)), dy = max(0, max(r.minY - p.y, p.y - r.maxY))
        return dx + dy * 4
    }

    private func select(_ page: Int, _ range: ClosedRange<Int>) {
        selection = (page, range)
        if let v = views[page], let t = texts[page] { v.setSelection(rects(t, range)) }
    }

    private func clearSelection() {
        if let s = selection { views[s.page]?.setSelection([]) }
        selection = nil
        selectionAnchor = nil
        hideMenu()
    }

    /// One rectangle a line for the words in `range`.
    private func rects(_ t: PageText, _ range: ClosedRange<Int>) -> [CGRect] {
        var out: [CGRect] = []
        var line = -1
        for w in t.words[range.clamped(to: 0...(t.words.count - 1))] {
            if w.line == line, let last = out.popLast() { out.append(last.union(w.rect)) } else { out.append(w.rect) }
            line = w.line
        }
        return out
    }

    /// The selection as copying gives it: the core joins lines by newlines and joins up hyphenated words.
    private func selectedText() -> String? {
        guard let s = selection, let t = texts[s.page] else { return nil }
        return t.string(t.words[s.range.lowerBound].chars.lowerBound..<t.words[s.range.upperBound].chars.upperBound)
    }

    private func presentMenu() {
        guard let s = selection, let t = texts[s.page], let first = rects(t, s.range).first else { return }
        let p = first.applying(.init(scaleX: fit, y: fit)).offsetBy(dx: frames[s.page].minX, dy: frames[s.page].minY)
        editMenu.presentEditMenu(with: UIEditMenuConfiguration(identifier: nil, sourcePoint: content.convert(CGPoint(x: p.midX, y: p.minY), to: scroll)))
    }

    private func hideMenu() { editMenu?.dismissMenu() }

    func editMenuInteraction(_ interaction: UIEditMenuInteraction, menuFor configuration: UIEditMenuConfiguration, suggestedActions: [UIMenuElement]) -> UIMenu? {
        UIMenu(children: [UIAction(title: Strings.copy, image: UIImage(systemName: "doc.on.doc")) { [weak self] _ in
            guard let self, let text = self.selectedText() else { return }
            UIPasteboard.general.string = text
            self.clearSelection()
        }])
    }
}
