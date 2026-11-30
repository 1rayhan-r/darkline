import SwiftUI
import UIKit

/// Reading mode: the document's text flowed to the screen's width, the core's blocks in reading
/// order (`Flow`), in the reading style (size, serif or sans, theme). Pages are flowed a window at a
/// time off the main thread as the reader nears either end, a window still to come cancelled when
/// the reader scrolls away from it. Every row's height is measured, not estimated, so nothing moves
/// as rows come into view, and a window put in above the reader moves the view down by its height
/// in the same frame: the text under the reader stays where it is. Far windows go again past a
/// limit, so a long read keeps a bounded number of rows.
@MainActor
final class FlowController: UIViewController, UITableViewDataSource, UITableViewDelegate {
    let session: ReaderSession
    private let table = UITableView(frame: .zero, style: .plain)
    private let spinner = UIActivityIndicatorView(style: .medium)

    /// A block as shown: its text in the reading style and its height at the current width.
    private struct Row {
        let block: FlowBlock
        var text: NSAttributedString?
        var height: CGFloat = 0
    }

    private var rows: [Row] = []
    /// The pages flowed, `lo..<hi`.
    private var lo = 0, hi = 0
    private var above: Cancel?, below: Cancel?
    /// Bumped when the flow starts again elsewhere: windows asked for before are dropped.
    private var generation = 0
    private var style = ReadingStyle.saved
    private var colors = ReadingStyle.Colors.light
    private var measuredWidth: CGFloat = 0
    private let sizer = Sizer()
    private var startedAt: CFTimeInterval = 0
    private var shown = false
    /// A place the view couldn't reach yet (too little text above it): put there exactly as more
    /// comes in above, until the reader moves the view.
    private var pending: (page: Int, y: CGFloat)?

    /// Pages a window flows: a small first one (to show soon), then larger ones.
    private static let firstWindow = 3, window = 6
    /// Past this many pages flowed, the farthest windows go again.
    private static let keptPages = 48

    init(session: ReaderSession) {
        self.session = session
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        table.frame = view.bounds
        table.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        table.dataSource = self
        table.delegate = self
        table.separatorStyle = .none
        table.allowsSelection = false
        // Exact heights only (no estimates, which make rows jump as they're measured).
        table.estimatedRowHeight = 0
        table.estimatedSectionHeaderHeight = 0
        table.estimatedSectionFooterHeight = 0
        table.register(TextCell.self, forCellReuseIdentifier: "t")
        table.register(MarkerCell.self, forCellReuseIdentifier: "m")
        view.addSubview(table)
        spinner.hidesWhenStopped = true
        view.addSubview(spinner)
        // The page shows until the flow is ready (up to 150 ms; then the flow, with progress).
        view.isHidden = true
        applyStyle()
        NotificationCenter.default.addObserver(self, selector: #selector(textSizeChanged), name: UIContentSizeCategory.didChangeNotification, object: nil)
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (self: Self, _: UITraitCollection) in self.appearanceChanged() }
        session.flow = self
        let place = session.flowStart ?? (session.currentPage, 0)
        start(page: place.page, y: place.y)
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        spinner.center = CGPoint(x: view.bounds.midX, y: view.bounds.midY)
        guard abs(textWidth - measuredWidth) > 0.5 else { return }
        // A new width (rotation, Split View): measured again, the place kept.
        let place = topPlace()
        remeasure()
        if let place { scroll(toRow: place.row, fraction: place.fraction) }
    }

    deinit {
        MainActor.assumeIsolated {
            above?.cancel()
            below?.cancel()
        }
    }

    // MARK: Style

    /// The text's width: the view's less its margins, at most a comfortable line's.
    private var textWidth: CGFloat {
        let margin: CGFloat = view.bounds.width > 500 ? 32 : 20
        return max(80, min(view.bounds.width - 2 * margin, style.maxLineWidth))
    }

    private var leftMargin: CGFloat { (view.bounds.width - textWidth) / 2 }

    /// The reading style changed (Aa): every row set again, the place kept.
    func setStyle(_ s: ReadingStyle) {
        guard s != style else { return }
        let place = topPlace()
        style = s
        applyStyle()
        for i in rows.indices { rows[i].text = nil }
        remeasure()
        if let place { scroll(toRow: place.row, fraction: place.fraction) }
    }

    @objc private func textSizeChanged() {
        let place = topPlace()
        for i in rows.indices { rows[i].text = nil }
        remeasure()
        if let place { scroll(toRow: place.row, fraction: place.fraction) }
    }

    /// Light or dark changed: the Auto theme follows.
    private func appearanceChanged() {
        guard style.theme == .auto else { return }
        applyStyle()
        for i in rows.indices { rows[i].text = nil }
        for i in rows.indices { _ = text(at: i) }
        table.reloadData()
    }

    private func applyStyle() {
        let dark: Bool
        switch style.theme {
        case .auto: dark = traitCollection.userInterfaceStyle == .dark
        case .dark: dark = true
        case .light, .sepia: dark = false
        }
        colors = style.theme == .sepia ? .sepia : dark ? .dark : .light
        // The text's own menus and selection follow the theme, not the system.
        overrideUserInterfaceStyle = style.theme == .auto ? .unspecified : dark ? .dark : .light
        view.backgroundColor = colors.background
        table.backgroundColor = colors.background
        table.indicatorStyle = dark ? .white : .black
    }

    // MARK: Rows

    private func text(at i: Int) -> NSAttributedString? {
        if let t = rows[i].text { return t }
        let t = style.attributed(rows[i].block, colors: colors, traits: traitCollection)
        rows[i].text = t
        return t
    }

    private func measure(_ i: Int) {
        rows[i].height = height(of: rows[i].block, text: text(at: i))
    }

    private func height(of b: FlowBlock, text: NSAttributedString?) -> CGFloat {
        if case .page = b.kind { return MarkerCell.height(style, traits: traitCollection) }
        guard let text else { return 0 }
        let pad = style.padding(b.kind, traits: traitCollection)
        return pad.top + sizer.height(text, width: textWidth) + pad.bottom
    }

    private func remeasure() {
        measuredWidth = textWidth
        for i in rows.indices { measure(i) }
        table.reloadData()
        table.layoutIfNeeded()
    }

    private func make(_ blocks: [FlowBlock]) -> [Row] {
        var out = blocks.map { Row(block: $0) }
        for i in out.indices {
            let t = style.attributed(out[i].block, colors: colors, traits: traitCollection)
            out[i].text = t
            out[i].height = height(of: out[i].block, text: t)
        }
        return out
    }

    // MARK: Loading

    /// The flow begins again at page `page`, at `y` (page points) on it: the window there first.
    func start(page: Int, y: CGFloat) {
        let n = session.document.pageCount
        let page = min(max(page, 0), max(n - 1, 0))
        generation += 1
        above?.cancel()
        below?.cancel()
        above = nil
        below = nil
        startedAt = CACurrentMediaTime()
        // From the page before, so there's text above the place to put at the view's top.
        let from = max(0, page - 1)
        let gen = generation, count = min(Self.firstWindow + page - from, n - from)
        guard let doc = session.pagesDocument as? FfiDocument, count > 0 else { return }
        let cancel = Cancel()
        below = cancel
        if !shown {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) { [weak self] in
                guard let self, !self.shown, self.generation == gen else { return }
                self.view.isHidden = false
                self.spinner.startAnimating()
            }
        }
        DispatchQueue.global(qos: .userInitiated).async {
            let t0 = CACurrentMediaTime()
            let blocks = Flow.blocks(doc, first: from, count: count, cancel: cancel)
            let ms = (CACurrentMediaTime() - t0) * 1000
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard self.generation == gen, let blocks else { return }
                    self.below = nil
                    self.rows = self.make(blocks)
                    self.lo = from
                    self.hi = from + count
                    self.measuredWidth = self.textWidth
                    self.table.reloadData()
                    self.table.layoutIfNeeded()
                    let target = self.row(page: page, y: y)
                    self.pending = self.scroll(toRow: target.row, fraction: target.fraction) ? nil : (page, y)
                    self.spinner.stopAnimating()
                    self.view.isHidden = false
                    if !self.shown {
                        self.shown = true
                        UIAccessibility.post(notification: .screenChanged, argument: nil)
                    }
                    Perf.report("reading window-ms=\(String(format: "%.1f", ms)) shown-ms=\(String(format: "%.1f", (CACurrentMediaTime() - self.startedAt) * 1000)) pages=\(count) blocks=\(blocks.count)")
                    self.session.flowShown(target.row < self.rows.count ? self.rows[target.row].block.page : page)
                    self.loadMore()
                }
            }
        }
    }

    /// Windows asked for where the reader is near an end; one far from the reader cancelled.
    private func loadMore() {
        guard !rows.isEmpty, measuredWidth > 0 else { return }
        let top = table.contentOffset.y + table.adjustedContentInset.top
        let bottom = table.contentOffset.y + table.bounds.height
        let screen = max(table.bounds.height, 1)
        let n = session.document.pageCount
        if hi < n, below == nil, table.contentSize.height - bottom < 3 * screen { load(from: hi, count: min(Self.window, n - hi), above: false) }
        if lo > 0, above == nil, top < 3 * screen { load(from: max(0, lo - Self.window), count: lo - max(0, lo - Self.window), above: true) }
        // Scrolled away from a window still to come: it's let go, and asked for again on return.
        if let c = below, table.contentSize.height - bottom > 6 * screen { c.cancel(); below = nil }
        if let c = above, top > 6 * screen { c.cancel(); above = nil }
    }

    private func load(from first: Int, count: Int, above isAbove: Bool) {
        guard count > 0, let doc = session.pagesDocument as? FfiDocument else { return }
        let cancel = Cancel(), gen = generation
        if isAbove { above = cancel } else { below = cancel }
        DispatchQueue.global(qos: .userInitiated).async {
            let blocks = Flow.blocks(doc, first: first, count: count, cancel: cancel)
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard self.generation == gen, !cancel.isCancelled, let blocks else { return }
                    if isAbove {
                        guard first + count == self.lo else { return }
                        self.above = nil
                        self.insertAbove(self.make(blocks))
                        self.lo = first
                    } else {
                        guard first == self.hi else { return }
                        self.below = nil
                        let start = self.rows.count
                        self.rows += self.make(blocks)
                        UIView.performWithoutAnimation {
                            self.table.insertRows(at: (start..<self.rows.count).map { IndexPath(row: $0, section: 0) }, with: .none)
                        }
                        self.hi = first + count
                    }
                    self.trim()
                    self.loadMore()
                    self.searchChanged()
                }
            }
        }
    }

    /// Rows put in above the reader: the view moves down by their height in the same frame (its
    /// bounds, so a scroll in flight goes on).
    private func insertAbove(_ new: [Row]) {
        guard !new.isEmpty else { return }
        let added = new.reduce(0) { $0 + $1.height }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        UIView.performWithoutAnimation {
            rows.insert(contentsOf: new, at: 0)
            table.insertRows(at: (0..<new.count).map { IndexPath(row: $0, section: 0) }, with: .none)
            table.bounds.origin.y += added
            if let p = pending {
                let t = row(page: p.page, y: p.y)
                if scroll(toRow: t.row, fraction: t.fraction) { pending = nil }
            }
        }
        CATransaction.commit()
    }

    /// Past `keptPages` flowed, the windows farthest from the reader go (above: the view moves up
    /// by their height in the same frame).
    private func trim() {
        guard hi - lo > Self.keptPages, let top = topPlace() else { return }
        let page = rows[top.row].block.page
        if page - lo > hi - page {
            let cut = lo + Self.window
            let n = rows.prefix { $0.block.page < cut }.count
            guard n > 0, n < top.row else { return }
            let removed = rows[..<n].reduce(0) { $0 + $1.height }
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            UIView.performWithoutAnimation {
                rows.removeFirst(n)
                table.deleteRows(at: (0..<n).map { IndexPath(row: $0, section: 0) }, with: .none)
                table.bounds.origin.y -= removed
            }
            CATransaction.commit()
            lo = cut
        } else {
            let cut = hi - Self.window
            guard let first = rows.firstIndex(where: { $0.block.page >= cut }), first > top.row + 1 else { return }
            UIView.performWithoutAnimation {
                let gone = (first..<rows.count).map { IndexPath(row: $0, section: 0) }
                rows.removeSubrange(first...)
                table.deleteRows(at: gone, with: .none)
            }
            hi = cut
        }
    }

    // MARK: Places

    /// The row at the top of the view and how far down it the top is (0...1).
    func topPlace() -> (row: Int, fraction: CGFloat)? {
        guard !rows.isEmpty else { return nil }
        let top = table.contentOffset.y + table.adjustedContentInset.top
        var y: CGFloat = 0
        for (i, r) in rows.enumerated() {
            if y + r.height > top || i == rows.count - 1 { return (i, r.height > 0 ? min(max((top - y) / r.height, 0), 1) : 0) }
            y += r.height
        }
        return nil
    }

    /// The row holding page `page` at `y` (page points), and how far down it: the first block on
    /// the page whose lines reach `y`, the line there.
    private func row(page: Int, y: CGFloat) -> (row: Int, fraction: CGFloat) {
        let onPage = rows.indices.filter { i in rows[i].block.source.contains { $0.page == page } }
        for i in onPage {
            let lines = rows[i].block.source.flatMap(\.rects)
            guard let at = rows[i].block.source.firstIndex(where: { $0.page == page }) else { continue }
            let before = rows[i].block.source[..<at].reduce(0) { $0 + $1.rects.count }
            let here = rows[i].block.source[at].rects
            if let line = here.firstIndex(where: { $0.maxY > y }) {
                return (i, lines.isEmpty ? 0 : CGFloat(before + line) / CGFloat(lines.count))
            }
        }
        if let last = onPage.last { return (last, 0) }
        return (rows.firstIndex { $0.block.page >= page } ?? 0, 0)
    }

    private func rowTop(_ i: Int) -> CGFloat { rows[..<i].reduce(0) { $0 + $1.height } }

    /// Puts row `i` (`fraction` down it) at the top of the view, at once; false when the view's
    /// top couldn't go there (too little text above or below it).
    @discardableResult
    private func scroll(toRow i: Int, fraction: CGFloat) -> Bool {
        guard rows.indices.contains(i) else { return true }
        let inset = table.adjustedContentInset
        let y = rowTop(i) + fraction * rows[i].height - inset.top
        let maxY = max(-inset.top, table.contentSize.height - table.bounds.height + inset.bottom)
        let to = min(max(y, -inset.top), maxY)
        table.contentOffset = CGPoint(x: 0, y: to)
        return abs(to - y) < 1
    }

    /// The page and point the top of the view shows (page points), from the top row's lines.
    func pagePlace() -> (page: Int, point: CGPoint)? {
        guard let (i, f) = topPlace() else { return nil }
        let b = rows[i].block
        let lines = b.source.flatMap { s in s.rects.map { (s.page, $0) } }
        guard !lines.isEmpty else { return (b.page, CGPoint(x: 0, y: 0)) }
        let (page, rect) = lines[min(Int(f * CGFloat(lines.count)), lines.count - 1)]
        return (page, rect.origin)
    }

    /// Goes to page `page` (at `point` when given): scrolled there if it's flowed, else flowed there.
    func show(page: Int, point: CGPoint?) {
        let y = point?.y ?? 0
        if page >= lo, page < hi, rows.contains(where: { $0.block.page == page }) {
            let t = row(page: page, y: y)
            pending = scroll(toRow: t.row, fraction: t.fraction) ? nil : (page, y)
            loadMore()
        } else {
            start(page: page, y: y)
        }
    }

    /// Pages moved (an edit, an undo): flowed again from the document as it is, at the same page.
    func pagesMoved() {
        let place = pagePlace()
        start(page: place?.page ?? session.currentPage, y: place?.point.y ?? 0)
    }

    // MARK: Search (step 4)

    func searchChanged() {}

    // MARK: UITableView

    func tableView(_ t: UITableView, numberOfRowsInSection section: Int) -> Int { rows.count }

    func tableView(_ t: UITableView, heightForRowAt ip: IndexPath) -> CGFloat { rows[ip.row].height }

    func tableView(_ t: UITableView, cellForRowAt ip: IndexPath) -> UITableViewCell {
        let b = rows[ip.row].block
        if case let .page(empty) = b.kind {
            let c = t.dequeueReusableCell(withIdentifier: "m", for: ip) as! MarkerCell
            c.show(page: b.page, empty: empty, colors: colors, style: style, traits: traitCollection)
            return c
        }
        let c = t.dequeueReusableCell(withIdentifier: "t", for: ip) as! TextCell
        let pad = style.padding(b.kind, traits: traitCollection)
        c.show(text(at: ip.row), frame: CGRect(x: leftMargin, y: pad.top, width: textWidth, height: rows[ip.row].height - pad.top - pad.bottom), colors: colors)
        return c
    }

    func scrollViewDidScroll(_ s: UIScrollView) {
        guard shown else { return }
        if let (i, _) = topPlace(), rows[i].block.page != session.currentPage { session.currentPage = rows[i].block.page }
        loadMore()
    }

    func scrollViewWillBeginDragging(_ s: UIScrollView) { pending = nil }

    func scrollViewDidEndDecelerating(_ s: UIScrollView) { session.pageSettled() }
    func scrollViewDidEndDragging(_ s: UIScrollView, willDecelerate d: Bool) { if !d { session.pageSettled() } }
}

/// Measures text as the cells' text views lay it out (TextKit 1, no padding, no insets).
@MainActor
private final class Sizer {
    private let storage = NSTextStorage()
    private let layout = NSLayoutManager()
    private let container = NSTextContainer(size: .zero)

    init() {
        container.lineFragmentPadding = 0
        layout.addTextContainer(container)
        storage.addLayoutManager(layout)
    }

    func height(_ s: NSAttributedString, width: CGFloat) -> CGFloat {
        container.size = CGSize(width: width, height: .greatestFiniteMagnitude)
        storage.setAttributedString(s)
        layout.ensureLayout(for: container)
        return ceil(layout.usedRect(for: container).height)
    }
}

/// A block's text: a text view (selectable, its links and footnote marks tappable, read by
/// VoiceOver), laid out as the sizer measured it.
final class TextCell: UITableViewCell {
    let textView = UITextView(usingTextLayoutManager: false)

    override init(style: UITableViewCell.CellStyle, reuseIdentifier: String?) {
        super.init(style: style, reuseIdentifier: reuseIdentifier)
        backgroundColor = .clear
        selectionStyle = .none
        textView.isEditable = false
        textView.isSelectable = true
        textView.isScrollEnabled = false
        textView.textContainerInset = .zero
        textView.textContainer.lineFragmentPadding = 0
        textView.backgroundColor = .clear
        textView.dataDetectorTypes = []
        contentView.addSubview(textView)
    }

    required init?(coder: NSCoder) { fatalError() }

    func show(_ text: NSAttributedString?, frame: CGRect, colors: ReadingStyle.Colors) {
        textView.attributedText = text
        textView.frame = frame
        textView.linkTextAttributes = [.foregroundColor: colors.ink, .underlineStyle: NSUnderlineStyle.single.rawValue]
    }
}

/// Between pages: the next page's number, small, between two hairlines.
final class MarkerCell: UITableViewCell {
    private let label = UILabel()
    private let left = UIView(), right = UIView()

    static func font(_ traits: UITraitCollection) -> UIFont {
        UIFontMetrics(forTextStyle: .caption2).scaledFont(for: .monospacedDigitSystemFont(ofSize: 11, weight: .regular), compatibleWith: traits)
    }

    static func height(_ style: ReadingStyle, traits: UITraitCollection) -> CGFloat { ceil(font(traits).lineHeight) + 28 }

    override init(style: UITableViewCell.CellStyle, reuseIdentifier: String?) {
        super.init(style: style, reuseIdentifier: reuseIdentifier)
        backgroundColor = .clear
        selectionStyle = .none
        label.textAlignment = .center
        for v in [left, right, label] { contentView.addSubview(v) }
        isAccessibilityElement = true
        accessibilityTraits = .header
    }

    required init?(coder: NSCoder) { fatalError() }

    func show(page: Int, empty: Bool, colors: ReadingStyle.Colors, style: ReadingStyle, traits: UITraitCollection) {
        label.font = Self.font(traits)
        label.textColor = colors.faint
        label.text = empty ? "\(page + 1) · " + Strings.pageNoText : "\(page + 1)"
        left.backgroundColor = colors.line
        right.backgroundColor = colors.line
        accessibilityLabel = empty ? Strings.page(page + 1) + ", " + Strings.pageNoText : Strings.page(page + 1)
        setNeedsLayout()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let b = contentView.bounds
        let w = min(b.width - 40, 680)
        let x = (b.width - w) / 2
        let size = label.sizeThatFits(CGSize(width: w, height: b.height))
        label.frame = CGRect(x: (b.width - size.width) / 2, y: (b.height - size.height) / 2, width: size.width, height: size.height)
        let scale = window?.screen.scale ?? 2
        left.frame = CGRect(x: x, y: b.midY, width: max(0, label.frame.minX - 8 - x), height: 1 / scale)
        right.frame = CGRect(x: label.frame.maxX + 8, y: b.midY, width: max(0, x + w - label.frame.maxX - 8), height: 1 / scale)
    }
}

/// The flow in SwiftUI, over the pages.
struct FlowSurface: UIViewControllerRepresentable {
    let session: ReaderSession
    let style: ReadingStyle
    func makeUIViewController(context: Context) -> FlowController { FlowController(session: session) }
    func updateUIViewController(_ c: FlowController, context: Context) { c.setStyle(style) }
}
