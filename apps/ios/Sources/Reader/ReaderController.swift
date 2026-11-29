import UIKit

/// The page surface: a UIKit scroll view whose content holds the pages, laid out from their sizes
/// before any pixel exists (`PageLayout`: one column, or a spread where the view is wide enough).
/// Each page shows a cheap preview at once and sharp tiles for the zoom on top; a pinch or a new
/// layout scales what's there until the sharp tiles cover the view, and only then are the old ones
/// let go, so nothing goes blank or flashes. Rendering runs on `TileStore`'s workers; page views
/// are pooled, so a thousand-page document costs what a screen does.
@MainActor
final class ReaderController: UIViewController, UIScrollViewDelegate, UIGestureRecognizerDelegate, @preconcurrency UIEditMenuInteractionDelegate, UIPointerInteractionDelegate {
    private let session: ReaderSession
    private var doc: PdfDocument { session.document }
    private let sizes: [CGSize]
    private let scroll = PageScrollView()
    private let content = UIView()
    private var pageLayout = PageLayout.empty
    /// Each page's frame in the content at zoom 1.
    private var frames: [CGRect] { pageLayout.frames }
    /// Content points a page point at zoom 1.
    private var fit: CGFloat { pageLayout.zoom }
    private var laidOut: CGSize = .zero
    private var views: [Int: PageView] = [:]
    private var spare: [PageView] = []
    private let store: TileStore
    /// The sharp tiles' scale, in 1/64 pixels a page point.
    private var level = 0
    private var zooming = false
    private let hitches = HitchMeter()
    /// Pages' text and links read from the core, the most recently read kept (`remember`).
    private var texts: [Int: PageText] = [:]
    private var links: [Int: [PageLink]] = [:]
    private var textOrder: [Int] = []
    private var linkOrder: [Int] = []
    private static let textsKept = 16
    private static let linksKept = 32
    private var selection: (page: Int, range: ClosedRange<Int>)?
    private var selectionAnchor: Int?
    private var editMenu: UIEditMenuInteraction!
    private var firstPixels = false
    private var firstSharp = false
    private var initialPage: Int?

    private static let tile: CGFloat = 512

    init(session: ReaderSession) {
        self.session = session
        sizes = session.document.pageSizes
        let budget = min(Int(ProcessInfo.processInfo.physicalMemory / 48), 128 << 20)
        store = TileStore(budget: budget, workers: 3, name: "tiles")
        initialPage = session.currentPage
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError() }

    deinit { store.shutdown() }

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
        // Pages read left to right whatever the interface's direction.
        content.semanticContentAttribute = .forceLeftToRight
        scroll.onAccessibilityScroll = { [weak self] in self?.voiceOverScroll($0) ?? false }
        scroll.addInteraction(UIPointerInteraction(delegate: self))

        let double = UITapGestureRecognizer(target: self, action: #selector(doubleTap(_:)))
        double.numberOfTapsRequired = 2
        let single = UITapGestureRecognizer(target: self, action: #selector(singleTap(_:)))
        single.require(toFail: double)
        let press = UILongPressGestureRecognizer(target: self, action: #selector(longPress(_:)))
        press.minimumPressDuration = 0.35
        for g in [double, single, press] as [UIGestureRecognizer] { scroll.addGestureRecognizer(g) }
        editMenu = UIEditMenuInteraction(delegate: self)
        scroll.addInteraction(editMenu)

        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(memoryWarning), name: UIApplication.didReceiveMemoryWarningNotification, object: nil)
        center.addObserver(self, selector: #selector(backgrounded), name: UIApplication.didEnterBackgroundNotification, object: nil)
        center.addObserver(self, selector: #selector(voiceOverChanged), name: UIAccessibility.voiceOverStatusDidChangeNotification, object: nil)
        store.onReady = { [weak self] in self?.deliver($0) }
        session.surface = self
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        focus()
    }

    /// The pages take the keyboard: arrows, space and Page Up and Down move through them.
    func focus() { scroll.becomeFirstResponder() }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let size = view.bounds.size
        guard size.width > 0, size != laidOut else { return }
        // A new size (rotation, Split View, Stage Manager) keeps the line under the bars where it was.
        let anchor = laidOut.width > 0 ? readingAnchor() : nil
        layout()
        if let anchor {
            restore(anchor)
        } else {
            show(page: initialPage ?? 0, point: nil)
        }
        initialPage = nil
    }

    // MARK: Layout

    private func layout() {
        laidOut = view.bounds.size
        let size = view.bounds.size
        let perRow = PageLayout.perRow(sizes, view: size)
        let inset = scroll.adjustedContentInset
        scroll.zoomScale = 1
        pageLayout = PageLayout(sizes: sizes, zoom: PageLayout.fitZoom(sizes, width: size.width, perRow: perRow),
                                viewport: CGSize(width: size.width, height: size.height - inset.top - inset.bottom),
                                scale: screenScale, arrange: .init(perRow: perRow))
        content.frame = CGRect(origin: .zero, size: pageLayout.size)
        scroll.contentSize = pageLayout.size
        // Pages on screen stay, their tiles scaled, until the sharp ones for the new size arrive.
        for (i, v) in views {
            v.resize(frame: frames[i], scale: fit)
            applyHighlights(v)
        }
        level = levelFor(zoom: 1)
        update()
    }

    /// Where the reader is: the page under the top bar, and the page point there.
    private struct Anchor {
        let page: Int
        let y: CGFloat
    }

    private func readingAnchor() -> Anchor? {
        guard !frames.isEmpty else { return nil }
        let z = scroll.zoomScale
        let top = (scroll.contentOffset.y + scroll.adjustedContentInset.top) / z
        let page = pageLayout.pageAt(y: top)
        return Anchor(page: page, y: (top - frames[page].minY) / fit)
    }

    private func restore(_ a: Anchor) {
        guard frames.indices.contains(a.page) else { return }
        let inset = scroll.adjustedContentInset
        let y = frames[a.page].minY + a.y * fit - inset.top
        scroll.contentOffset = CGPoint(x: 0, y: min(max(y, -inset.top), max(-inset.top, scroll.contentSize.height - scroll.bounds.height + inset.bottom)))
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

    /// The pages whose rows meet `rect` (content, zoom 1).
    private func pages(meeting rect: CGRect) -> Range<Int> { pageLayout.range(rect.minY, rect.maxY) }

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
        wants.removeAll(keepingCapacity: true)
        var added = false
        for i in range {
            let v = views[i] ?? dequeue()
            if views[i] == nil {
                v.show(page: i, frame: frames[i], scale: fit, count: frames.count)
                views[i] = v
                applyHighlights(v)
                added = true
            }
            // Previews come before sharp tiles: by distance alone, at a tenth of it.
            if v.previewLayer.contents == nil {
                wants.append(.init(key: .init(page: i, level: TileStore.preview, x: 0, y: 0), priority: distance(frames[i], vis) / 10))
            }
        }
        if added { pagesChanged() }
        if !zooming {
            let sharp = vis.insetBy(dx: 0, dy: -vis.height / 2)
            for i in pages(meeting: sharp) {
                guard let v = views[i] else { continue }
                for t in neededTiles(i, in: sharp) where v.tiles[t.key] == nil {
                    let page = frames[i]
                    let at = CGRect(x: page.minX + t.frame.minX, y: page.minY + t.frame.minY, width: t.frame.width, height: t.frame.height)
                    wants.append(.init(key: t.key, priority: distance(at, vis)))
                }
            }
        }
        let kept = store.sync(wants) { work($0) }
        if !kept.isEmpty { show(kept) }
        trackPage(vis)
    }

    /// What's wanted this frame (kept between frames, so asking allocates nothing).
    private var wants: [TileStore.Want] = []

    /// The render for `key`: a page's preview, or a tile at its level.
    private func work(_ key: TileStore.Key) -> TileStore.Work {
        let doc = self.doc, page = key.page
        let size = sizes[page]
        if key.level == TileStore.preview {
            let s = previewScale
            let rect = CGRect(x: 0, y: 0, width: (size.width * s).rounded(.up), height: (size.height * s).rounded(.up))
            return { doc.render(page: page, scale: s, rect: rect, cancel: $0) }
        }
        let s = CGFloat(key.level) / 64
        let rect = tileRect(key, size)
        return { doc.render(page: page, scale: s, rect: rect, cancel: $0) }
    }

    /// Tile `key`'s pixels at its level.
    private func tileRect(_ key: TileStore.Key, _ size: CGSize) -> CGRect {
        let s = CGFloat(key.level) / 64, t = Self.tile
        let w = (size.width * s).rounded(.up), h = (size.height * s).rounded(.up)
        let x = CGFloat(key.x) * t, y = CGFloat(key.y) * t
        return CGRect(x: x, y: y, width: min(t, w - x), height: min(t, h - y))
    }

    /// Finished renders, a batch at a time.
    private func deliver(_ batch: [(TileStore.Key, RenderedImage)]) {
        Perf.measure { show(batch.map { ($0.0, $0.1.image) }) }
    }

    /// Puts images on their pages in one transaction; each page touched settles once.
    private func show(_ images: [(TileStore.Key, CGImage)]) {
        var touched = Set<Int>()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        for (key, image) in images {
            guard let v = views[key.page], v.page == key.page else { continue }
            if key.level == TileStore.preview {
                guard v.previewLayer.contents == nil else { continue }
                v.setPreview(image)
                if !firstPixels, frames[key.page].intersects(visibleRect) {
                    firstPixels = true
                    Perf.firstPage(sharp: false, opened: session.opened, pages: frames.count)
                }
            } else if key.level == level {
                let k = CGFloat(key.level) / 64 / fit
                let r = tileRect(key, sizes[key.page])
                v.addTile(key, image: image, frame: CGRect(x: r.minX / k, y: r.minY / k, width: r.width / k, height: r.height / k), z: 2)
                touched.insert(key.page)
            }
        }
        CATransaction.commit()
        for p in touched { settle(p) }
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
        let p = pageLayout.pageAt(y: vis.midY)
        if p != session.currentPage { session.currentPage = p }
    }

    @objc private func memoryWarning() {
        trim()
        Perf.memory("warning")
    }

    /// In the background only what's on screen stays (the system's snapshot shows it).
    @objc private func backgrounded() {
        trim()
        // Once the trim (off the main thread) has let go.
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { Perf.memory("background") }
    }

    /// Lets go of every tile not on screen, the text and links read, and the core's caches.
    private func trim() {
        let shown = Set(views.flatMap { $0.value.tiles.keys })
        store.purge { shown.contains($0) }
        texts = texts.filter { $0.key == selection?.page }
        textOrder = Array(texts.keys)
        links = [:]
        linkOrder = []
        Core.trim()
    }

    // MARK: Moving

    /// Puts page `page` (at `point`, page points, when given) at the top of the view, at once.
    func show(page: Int, point: CGPoint?) {
        guard frames.indices.contains(page) else { return }
        let z = scroll.zoomScale
        let f = frames[page]
        let inset = scroll.adjustedContentInset
        var y = (f.minY + (point?.y ?? 0) * fit) * z - inset.top - (point == nil ? PageLayout.gap : 24)
        y = min(max(y, -inset.top), max(-inset.top, scroll.contentSize.height - scroll.bounds.height + inset.bottom))
        var x = scroll.contentOffset.x
        if let point, z > 1.01 {
            x = min(max(0, (f.minX + point.x * fit) * z - 24), scroll.contentSize.width - scroll.bounds.width)
        }
        scroll.contentOffset = CGPoint(x: x, y: y)
        update()
    }

    /// The next or previous row's first page, at the top, at once (keys, VoiceOver).
    func turn(_ by: Int) {
        guard !frames.isEmpty else { return }
        let row = pageLayout.row(of: session.currentPage)
        let target = by > 0 ? row.upperBound : pageLayout.row(of: max(row.lowerBound - 1, 0)).lowerBound
        show(page: min(max(target, 0), frames.count - 1), point: nil)
    }

    enum Zoom { case zoomIn, zoomOut, fit }

    /// Zooms about the middle of the view (the menu bar's and the keyboard's zoom).
    func zoom(_ z: Zoom) {
        let target: CGFloat = switch z {
        case .zoomIn: min(scroll.zoomScale * 1.25, scroll.maximumZoomScale)
        case .zoomOut: max(scroll.zoomScale / 1.25, 1)
        case .fit: 1
        }
        let vis = visibleRect
        let w = scroll.bounds.width / target, h = scroll.bounds.height / target
        scroll.zoom(to: CGRect(x: vis.midX - w / 2, y: vis.midY - h / 2, width: w, height: h), animated: true)
    }

    // MARK: Keys

    override var keyCommands: [UIKeyCommand]? {
        let keys: [(String, UIKeyModifierFlags, Selector)] = [
            (UIKeyCommand.inputRightArrow, [], #selector(nextPage)),
            (UIKeyCommand.inputLeftArrow, [], #selector(previousPage)),
            // ⌘= as well as ⌘+ (the View menu's), as on a keyboard without Shift.
            ("=", .command, #selector(zoomInKey)),
            (UIKeyCommand.inputEscape, [], #selector(escape)),
        ]
        return keys.map { input, flags, action in
            let k = UIKeyCommand(input: input, modifierFlags: flags, action: action)
            k.wantsPriorityOverSystemBehavior = true
            return k
        }
    }

    @objc private func nextPage() { turn(1) }
    @objc private func previousPage() { turn(-1) }
    @objc private func zoomInKey() { zoom(.zoomIn) }

    @objc private func escape() {
        if selection != nil { clearSelection() } else if session.searchShown { session.searchShown = false }
    }

    // MARK: VoiceOver

    /// VoiceOver's three-finger scroll: a row at a time, saying which page.
    private func voiceOverScroll(_ d: UIAccessibilityScrollDirection) -> Bool {
        switch d {
        case .up, .previous: turn(-1)
        case .down, .next: turn(1)
        default: return false
        }
        UIAccessibility.post(notification: .pageScrolled, argument: Strings.pageOfCount(session.currentPage + 1, frames.count))
        return true
    }

    @objc private func voiceOverChanged() { pagesChanged() }

    /// The pages on screen changed: VoiceOver gets them in order, each with its lines and links.
    private func pagesChanged() {
        guard UIAccessibility.isVoiceOverRunning else { return }
        let shown = views.keys.sorted().compactMap { views[$0] }
        content.accessibilityElements = shown
        for v in shown where !v.described { describe(v) }
        UIAccessibility.post(notification: .layoutChanged, argument: nil)
    }

    private func describe(_ v: PageView) {
        let page = v.page
        withText(page) { [weak self] t in
            self?.withLinks(page) { links in
                guard let self, v.page == page, !v.described else { return }
                v.describe(lines: Self.lines(t), links: links.map { l in
                    (self.label(l, t), l.rect, { @MainActor [weak self] in self?.session.go(to: l.destination) })
                })
            }
        }
    }

    /// A page's text a line at a time, with each line's area.
    private static func lines(_ t: PageText) -> [(String, CGRect)] {
        var out: [(String, CGRect)] = []
        var start = 0
        for i in t.words.indices where i == t.words.count - 1 || t.words[i + 1].line != t.words[i].line {
            let words = t.words[start...i]
            let rect = words.dropFirst().reduce(words.first!.rect) { $0.union($1.rect) }
            let text = t.string(words.first!.chars.lowerBound..<words.last!.chars.upperBound)
            if !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { out.append((text, rect)) }
            start = i + 1
        }
        return out
    }

    /// What a link says: the text under it, else where it goes.
    private func label(_ l: PageLink, _ t: PageText) -> String {
        let under = t.words.filter { $0.rect.intersects(l.rect) }
        if let first = under.first, let last = under.last {
            let s = t.string(first.chars.lowerBound..<last.chars.upperBound).trimmingCharacters(in: .whitespacesAndNewlines)
            if !s.isEmpty { return s }
        }
        return switch l.destination {
        case let .page(p, _): Strings.linkToPage(p + 1)
        case let .url(u): Strings.linkToSite(u.host() ?? u.absoluteString)
        }
    }

    // MARK: Pointer

    func pointerInteraction(_ interaction: UIPointerInteraction, regionFor request: UIPointerRegionRequest, defaultRegion: UIPointerRegion) -> UIPointerRegion? {
        guard let (page, point) = pagePoint(request.location) else { return nil }
        if let l = links[page]?.first(where: { $0.rect.contains(point) }) {
            return UIPointerRegion(rect: viewRect(l.rect, page), identifier: "link \(page) \(l.rect)")
        }
        if links[page] == nil { withLinks(page) { _ in } }
        guard let t = texts[page] else {
            withText(page) { _ in }
            return nil
        }
        guard let w = t.words.first(where: { $0.rect.insetBy(dx: -2, dy: -2).contains(point) }) else { return nil }
        return UIPointerRegion(rect: viewRect(w.rect, page), identifier: "text \(page) \(w.line)")
    }

    func pointerInteraction(_ interaction: UIPointerInteraction, styleFor region: UIPointerRegion) -> UIPointerStyle? {
        guard let id = region.identifier as? String else { return nil }
        if id.hasPrefix("link") { return UIPointerStyle(shape: .roundedRect(region.rect, radius: 4)) }
        return UIPointerStyle(shape: .verticalBeam(length: region.rect.height), constrainedAxes: [])
    }

    /// A page-space rectangle in the scroll view's coordinates.
    private func viewRect(_ r: CGRect, _ page: Int) -> CGRect {
        let c = r.applying(.init(scaleX: fit, y: fit)).offsetBy(dx: frames[page].minX, dy: frames[page].minY)
        return content.convert(c, to: scroll)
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

    func scrollViewDidScroll(_ scrollView: UIScrollView) { Perf.measure { update() } }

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
        guard !frames.isEmpty else { return nil }
        let i = pageLayout.pageAt(c)
        guard frames[i].contains(c) else { return nil }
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
        guard let (page, point) = pagePoint(g.location(in: scroll)) else { return tapped(nil) }
        withLinks(page) { [weak self] links in
            self?.tapped(links.first { $0.rect.insetBy(dx: -4, dy: -4).contains(point) })
        }
    }

    private func tapped(_ link: PageLink?) {
        if let link {
            clearSelection()
            session.go(to: link.destination)
        } else if selection != nil {
            clearSelection()
        } else {
            session.chromeHidden.toggle()
        }
    }

    /// Notes `page` as the latest read; past `max`, the oldest go (not `keeping`).
    private static func remember<V>(_ page: Int, _ order: inout [Int], _ table: inout [Int: V], _ max: Int, keeping: Int?) {
        order.removeAll { $0 == page }
        order.append(page)
        while order.count > max, let i = order.firstIndex(where: { $0 != keeping }) {
            table[order.remove(at: i)] = nil
        }
    }

    /// A page's links, read off the main thread the first time.
    private func withLinks(_ page: Int, _ then: @escaping @MainActor ([PageLink]) -> Void) {
        if let l = links[page] { return then(l) }
        let doc = self.doc
        DispatchQueue.global(qos: .userInitiated).async {
            let l = doc.links(page: page)
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    self.links[page] = l
                    Self.remember(page, &self.linkOrder, &self.links, Self.linksKept, keeping: nil)
                    then(l)
                }
            }
        }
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
                    Self.remember(page, &self.textOrder, &self.texts, Self.textsKept, keeping: self.selection?.page)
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

/// The pages' scroll view. It takes the keyboard, as UIScrollView scrolls with arrows, space and
/// Page Up and Down, and it hands VoiceOver's three-finger scroll to the controller.
final class PageScrollView: UIScrollView {
    var onAccessibilityScroll: ((UIAccessibilityScrollDirection) -> Bool)?

    override var canBecomeFirstResponder: Bool { true }

    override func accessibilityScroll(_ direction: UIAccessibilityScrollDirection) -> Bool {
        onAccessibilityScroll?(direction) ?? false
    }
}
