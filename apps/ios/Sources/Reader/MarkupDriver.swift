import UIKit

/// The markup tools on the page surface. While drawing, a drag (one finger, or the Pencil; two
/// fingers scroll) draws live in the page as the input comes, every coalesced touch, the predicted
/// ones at its tip, and is committed on lift; the live drawing stays until the page's new tiles
/// cover it, so nothing blinks. While reading the Pencil draws with Draw's tool, fingers scroll.
/// A tap picks the annotation under it, else the image, with no mode: a frame with handles to
/// move and resize it, and a menu to recolour an annotation, change its text, or delete it; Add's
/// note or text box goes where the next tap is.
@MainActor
final class MarkupDriver: NSObject, @preconcurrency UIEditMenuInteractionDelegate {
    private unowned let host: ReaderController
    private var session: ReaderSession { host.session }
    private let draw = DrawGesture()
    private let frame = AnnotationFrame()
    private var menu: UIEditMenuInteraction!

    /// The stroke or shape being drawn: its page, its tool, its points (page points) and
    /// pressures, and its live drawing in the page.
    private var drawing: (page: Int, tool: MarkupTool, points: [(CGPoint, CGFloat)], layer: CAShapeLayer)?
    private var predicted: [(CGPoint, CGFloat)] = []

    /// What a tap picked: an annotation, or an image the page draws.
    enum Pick {
        case annotation(DocumentEdit.Annotation)
        case image(DocumentEdit.PageImage)

        var rect: CGRect {
            switch self {
            case let .annotation(a): a.rect
            case let .image(i): i.rect
            }
        }
    }

    /// What's picked, and the rectangle it's being dragged to (page points).
    private(set) var picked: (page: Int, item: Pick)?
    private var dragRect: CGRect?

    init(host: ReaderController) {
        self.host = host
        super.init()
    }

    func install(in view: UIView, scroll: UIScrollView) {
        draw.addTarget(self, action: #selector(drew(_:)))
        draw.isEnabled = false
        scroll.addGestureRecognizer(draw)
        frame.isHidden = true
        frame.onDrag = { [weak self] in self?.dragged($0, $1, $2) }
        view.addSubview(frame)
        menu = UIEditMenuInteraction(delegate: self)
        frame.addInteraction(menu)
    }

    /// Draw on or off, another tool picked up, or Highlight on or off.
    func changed(scroll: UIScrollView) {
        let finger = session.tool?.draws ?? false
        // While reading the Pencil draws (Highlight's drag takes it while that's on).
        draw.isEnabled = finger || !session.highlighting
        draw.allowedTouchTypes = (finger ? [UITouch.TouchType.direct, .pencil] : [.pencil]).map { NSNumber(value: $0.rawValue) }
        scroll.panGestureRecognizer.minimumNumberOfTouches = finger || session.highlighting ? 2 : 1
        if session.tool != nil || session.highlighting { unpick() }
    }

    // MARK: Drawing

    @objc private func drew(_ g: DrawGesture) {
        switch g.state {
        case .began:
            unpick()
            guard let (page, p) = host.pagePoint(nearest: g.location(in: host.view)), let v = host.pageView(page) else { return g.cancel() }
            let tool = session.tool.flatMap { $0.draws ? $0 : nil } ?? session.drawTool
            let l = CAShapeLayer()
            let c = session.colours[tool] ?? .red
            l.zPosition = 13
            l.actions = ["path": NSNull()]
            switch tool {
            case .ink: l.fillColor = c.color.cgColor
            case .textBox:
                l.fillColor = nil
                l.strokeColor = Palette.handle.cgColor
                l.lineDashPattern = [4, 3]
                l.lineWidth = 1
            default:
                l.fillColor = nil
                l.strokeColor = c.color.cgColor
                l.lineWidth = 2 * v.scale
                l.lineCap = .round
                l.lineJoin = .round
            }
            v.addOverlay(l)
            drawing = (page, tool, [(p, g.pressure)], l)
        case .changed:
            guard drawing != nil else { return }
            for (pt, pressure) in g.take() { add(pt, pressure) }
            predicted = g.predicted.compactMap { pt, pressure in pagePoint(pt).map { ($0, pressure) } }
            redrawLive()
        case .ended:
            for (pt, pressure) in g.take() { add(pt, pressure) }
            predicted = []
            redrawLive()
            commit()
        default:
            if let d = drawing { d.layer.removeFromSuperlayer() }
            drawing = nil
        }
    }

    /// A point of the drawing, in its page's points: within the page (a stroke belongs to the page it
    /// started on, however far the finger goes).
    private func pagePoint(_ inView: CGPoint) -> CGPoint? {
        guard let d = drawing, let v = host.pageView(d.page) else { return nil }
        let p = host.view.convert(inView, to: v)
        let w = v.bounds.width / v.scale, h = v.bounds.height / v.scale
        return CGPoint(x: min(max(p.x / v.scale, 0), w), y: min(max(p.y / v.scale, 0), h))
    }

    private func add(_ inView: CGPoint, _ pressure: CGFloat) {
        guard let p = pagePoint(inView) else { return }
        drawing?.points.append((p, pressure))
    }

    /// The live drawing: ink as an outline whose width follows the pressure, a shape from the first
    /// point to the last, a text box's area dashed.
    private func redrawLive() {
        guard let d = drawing, let v = host.pageView(d.page), let first = d.points.first else { return }
        let k = v.scale
        let pts = (d.points + predicted).map { (CGPoint(x: $0.0.x * k, y: $0.0.y * k), $0.1) }
        let last = pts.last!.0, a = CGPoint(x: first.0.x * k, y: first.0.y * k)
        let path: CGPath
        switch d.tool {
        case .ink: path = Ink.outline(pts, width: CGFloat(Self.inkWidth) * k)
        case .rectangle, .textBox: path = CGPath(rect: CGRect(x: min(a.x, last.x), y: min(a.y, last.y), width: abs(last.x - a.x), height: abs(last.y - a.y)), transform: nil)
        case .arrow: path = Ink.arrow(from: a, to: last, head: 10 * k)
        case .note: return
        }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        d.layer.path = path
        CATransaction.commit()
    }

    nonisolated static let inkWidth: Float = 3

    private func commit() {
        guard let d = drawing, d.points.count > 0 else { return }
        drawing = nil
        let page = d.page, layer = d.layer, colour = session.colours[d.tool] ?? .red
        let a = d.points.first!.0, b = d.points.last!.0
        let change: @Sendable (DocumentEdit) throws -> DocumentEdit.Change
        switch d.tool {
        case .ink:
            let stroke = d.points
            change = { try $0.addInk(page: page, strokes: [stroke], style: colour.style(.ink, width: Self.inkWidth)) }
        case .rectangle: change = { try $0.addShape(page: page, .rectangle, from: a, to: b, style: colour.style(.rectangle)) }
        case .arrow: change = { try $0.addShape(page: page, .arrow, from: a, to: b, style: colour.style(.arrow)) }
        case .textBox:
            layer.removeFromSuperlayer()
            var r = CGRect(x: min(a.x, b.x), y: min(a.y, b.y), width: abs(b.x - a.x), height: abs(b.y - a.y))
            if r.width < 40 || r.height < 16 { r = CGRect(x: a.x, y: a.y, width: 200, height: 40) }
            r = r.intersection(pageBounds(page))
            session.tool = nil
            session.textEntry = TextEntry(.textBox(page: page, rect: r))
            return
        case .note: return
        }
        // The live drawing stays until the page's new revision covers it.
        session.edit(change) { [weak self] r in
            guard let self, let v = self.host.pageView(page) else { return layer.removeFromSuperlayer() }
            if case .success = r {
                v.keepOverlay(layer, until: self.session.revision(of: page))
                self.host.settleNow(page)
            } else {
                layer.removeFromSuperlayer()
            }
        }
    }

    // MARK: Tapping

    /// A tap on the pages: the annotation under it picked, else the image (not one that fills most
    /// of the page: a scan's page or a background, where a tap shows and hides the bars); else
    /// `otherwise` (a link, the bars).
    func tap(_ inView: CGPoint, otherwise: @escaping @MainActor () -> Void) {
        guard let (page, p) = host.pagePoint(nearest: inView), let editing = session.editing else { return otherwise() }
        let area = pageBounds(page).width * pageBounds(page).height
        editing.run({ e -> Pick? in
            if let id = e.hit(page: page, at: p), let a = e.annotations(page: page).first(where: { $0.id == id }) { return .annotation(a) }
            if let i = e.image(page: page, at: p), i.rect.width * i.rect.height < area * Self.backdrop { return .image(i) }
            return nil
        }) { [weak self] r in
            guard let self else { return }
            if case let .success(item?) = r { self.pick(page, item) } else { otherwise() }
        }
    }

    /// An image covering this much of its page or more is the page's backdrop (a scan): not picked by a tap.
    nonisolated private static let backdrop: CGFloat = 0.8

    /// Add's note or text box where the tap is (a text box of a usual size, its top left there),
    /// its text typed next; the pages go back to reading.
    func place(_ tool: MarkupTool, at inView: CGPoint) {
        session.tool = nil
        guard let (page, p) = host.pagePoint(nearest: inView) else { return }
        if tool == .note {
            session.textEntry = TextEntry(.note(page: page, at: p))
        } else {
            let r = CGRect(x: p.x, y: p.y, width: 200, height: 40).intersection(pageBounds(page))
            session.textEntry = TextEntry(.textBox(page: page, rect: r))
        }
    }

    /// The topmost annotation of `kind` on `page` picked (a signature just placed), and brought into view.
    func pickNewest(page: Int, kind: DocumentEdit.Kind) {
        guard let editing = session.editing else { return }
        editing.run({ $0.annotations(page: page).last { $0.kind == kind } }) { [weak self] r in
            guard let self, case let .success(a?) = r else { return }
            self.host.reveal(a.rect, page: page)
            self.pick(page, .annotation(a))
        }
    }

    /// The topmost image an editor added to `page` picked (one just put there), to move.
    func pickNewestImage(page: Int) {
        guard let editing = session.editing else { return }
        editing.run({ $0.images(page: page).last { $0.added } }) { [weak self] r in
            guard let self, case let .success(i?) = r else { return }
            self.host.reveal(i.rect, page: page)
            self.pick(page, .image(i))
        }
    }

    /// A tap on a signature field outside markup mode: the signature in it picked, if it has one;
    /// else `otherwise`.
    func pickSignature(at p: CGPoint, page: Int, otherwise: @escaping @MainActor () -> Void) {
        guard let editing = session.editing else { return otherwise() }
        editing.run({ e -> DocumentEdit.Annotation? in
            guard let id = e.hit(page: page, at: p) else { return nil }
            return e.annotations(page: page).first { $0.id == id && $0.kind == .signature }
        }) { [weak self] r in
            if case let .success(a?) = r { self?.pick(page, .annotation(a)) } else { otherwise() }
        }
    }

    private func pick(_ page: Int, _ item: Pick) {
        picked = (page, item)
        switch item {
        case let .annotation(a):
            frame.resizable = a.resizable
            frame.movable = a.movable
        case let .image(i):
            frame.resizable = i.movable
            frame.movable = i.movable
        }
        frame.isHidden = false
        place()
        showMenu()
    }

    func unpick() {
        picked = nil
        dragRect = nil
        frame.isHidden = true
        menu?.dismissMenu()
    }

    /// What's picked as it is now (after a change), or let go if it's gone (an undo).
    func refresh() {
        guard let (page, item) = picked, let editing = session.editing else { return }
        editing.run({ e -> Pick? in
            switch item {
            case let .annotation(a): e.annotations(page: page).first { $0.id == a.id }.map { .annotation($0) }
            case let .image(i): e.images(page: page).first { $0.index == i.index }.map { .image($0) }
            }
        }) { [weak self] r in
            if case let .success(n?) = r { self?.picked = (page, n); self?.place() } else { self?.unpick() }
        }
    }

    /// The frame over what's picked (or where it's being dragged), in the view.
    func place() {
        guard let (page, item) = picked else { return }
        frame.place(host.rectInView(dragRect ?? item.rect, page: page).insetBy(dx: -6, dy: -6))
    }

    /// The frame dragged: moved (its middle) or resized (a corner); committed when let go.
    private func dragged(_ corner: AnnotationFrame.Grip, _ delta: CGPoint, _ ended: Bool) {
        guard let (page, item) = picked, let v = host.pageView(page) else { return }
        menu.dismissMenu()
        let k = v.scale * host.scrollView.zoomScale
        let dx = delta.x / k, dy = delta.y / k
        let start = item.rect
        var r = start
        switch corner {
        case .middle: r = r.offsetBy(dx: dx, dy: dy)
        case .topLeft: r = CGRect(x: r.minX + dx, y: r.minY + dy, width: r.width - dx, height: r.height - dy)
        case .topRight: r = CGRect(x: r.minX, y: r.minY + dy, width: r.width + dx, height: r.height - dy)
        case .bottomLeft: r = CGRect(x: r.minX + dx, y: r.minY, width: r.width - dx, height: r.height + dy)
        case .bottomRight: r = CGRect(x: r.minX, y: r.minY, width: r.width + dx, height: r.height + dy)
        }
        // Within its page (an image within the room its clip leaves it): moved, the whole of it;
        // resized, cut to it.
        var bounds = pageBounds(page)
        let keepsShape: Bool
        switch item {
        case let .annotation(a): keepsShape = a.kind == .signature
        case let .image(i):
            keepsShape = true
            bounds = bounds.intersection(i.room)
        }
        if keepsShape, corner != .middle {
            // A signature or a picture keeps its shape: the corner across from the one held stays,
            // the size following the drag's longer way, as far as there's room.
            let k = start.width / max(start.height, 1)
            let left = corner == .topLeft || corner == .bottomLeft, top = corner == .topLeft || corner == .topRight
            let anchor = CGPoint(x: left ? start.maxX : start.minX, y: top ? start.maxY : start.minY)
            let roomW = left ? anchor.x - bounds.minX : bounds.maxX - anchor.x
            let roomH = top ? anchor.y - bounds.minY : bounds.maxY - anchor.y
            let w = max(12, min(max(r.width, r.height * k), roomW, roomH * k)), h = w / k
            r = CGRect(x: left ? anchor.x - w : anchor.x, y: top ? anchor.y - h : anchor.y, width: w, height: h)
        }
        r = r.standardized
        if corner == .middle {
            r.origin.x = min(max(r.minX, bounds.minX), bounds.maxX - r.width)
            r.origin.y = min(max(r.minY, bounds.minY), bounds.maxY - r.height)
        } else if !keepsShape {
            r = r.intersection(bounds)
        }
        guard !r.isNull, r.width >= 4, r.height >= 4 else { return }
        dragRect = r
        place()
        guard ended else { return }
        let to = r
        let change: @Sendable (DocumentEdit) throws -> DocumentEdit.Change
        switch item {
        case let .annotation(a):
            let id = a.id
            change = { try $0.move(page: page, id: id, to: to) }
        case let .image(i):
            let index = i.index
            change = { try $0.moveImage(page: page, index: index, to: to) }
        }
        session.edit(change) { [weak self] _ in
            self?.dragRect = nil
            self?.refresh()
            self?.showMenu()
        }
    }

    /// Page `page`, in its own points.
    private func pageBounds(_ page: Int) -> CGRect {
        CGRect(origin: .zero, size: session.sizes.indices.contains(page) ? session.sizes[page] : .zero)
    }

    private func showMenu() {
        guard !frame.isHidden else { return }
        // Above the frame, never over a small annotation (where it would take the drag that moves it).
        let c = UIEditMenuConfiguration(identifier: nil, sourcePoint: CGPoint(x: frame.bounds.midX, y: 0))
        c.preferredArrowDirection = .down
        menu.presentEditMenu(with: c)
    }

    func editMenuInteraction(_ interaction: UIEditMenuInteraction, menuFor configuration: UIEditMenuConfiguration, suggestedActions: [UIMenuElement]) -> UIMenu? {
        guard let (page, item) = picked else { return nil }
        var items: [UIMenuElement] = []
        let delete: @Sendable (DocumentEdit) throws -> DocumentEdit.Change
        switch item {
        case let .image(i):
            let index = i.index
            delete = { try $0.deleteImage(page: page, index: index) }
        case let .annotation(a):
            if a.restylable {
                let colours = Palette.Markup.allCases.map { c in
                    UIAction(title: c.name, image: Self.swatch(c.color)) { [weak self] _ in
                        var st = c.style(a.kind == .other ? .ink : a.kind, width: a.style.width)
                        st.opacity = a.style.opacity
                        let style = st
                        self?.session.edit({ try $0.restyle(page: page, id: a.id, style: style, text: nil) }) { _ in self?.refresh() }
                    }
                }
                items.append(UIMenu(title: Strings.colour, image: UIImage(systemName: "paintpalette"), children: colours))
            }
            if a.kind == .note || a.kind == .textBox {
                items.append(UIAction(title: Strings.editText, image: UIImage(systemName: "pencil")) { [weak self] _ in
                    self?.session.textEntry = TextEntry(.change(page: page, annotation: a), text: a.text)
                })
            }
            let id = a.id
            delete = { try $0.delete(page: page, ids: [id]) }
        }
        // Destructive last, in red.
        items.append(UIMenu(options: .displayInline, children: [UIAction(title: Strings.delete, image: UIImage(systemName: "trash"), attributes: .destructive) { [weak self] _ in
            self?.unpick()
            self?.session.edit(delete)
        }]))
        return UIMenu(children: items)
    }

    /// A colour's swatch for a menu.
    private static func swatch(_ c: UIColor) -> UIImage {
        UIGraphicsImageRenderer(size: CGSize(width: 20, height: 20)).image { ctx in
            c.setFill()
            ctx.cgContext.fillEllipse(in: CGRect(x: 1, y: 1, width: 18, height: 18))
        }.withRenderingMode(.alwaysOriginal)
    }
}

/// A drag that draws: it starts on the first movement (a tap stays a tap), every touch the screen
/// coalesced kept (120 Hz and the Pencil's 240), the predicted ones offered for the tip, and the
/// Pencil's pressure (a finger presses fully).
final class DrawGesture: UIGestureRecognizer {
    private var pending: [(CGPoint, CGFloat)] = []
    private(set) var predicted: [(CGPoint, CGFloat)] = []
    private(set) var pressure: CGFloat = 1
    private var start: CGPoint = .zero

    /// The points come since the last call.
    func take() -> [(CGPoint, CGFloat)] {
        defer { pending = [] }
        return pending
    }

    func cancel() { state = .cancelled }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        guard touches.count == 1, numberOfTouches <= 1, let t = touches.first else { state = .failed; return }
        start = t.location(in: view?.window)
        pending = [(t.location(in: view?.window), Self.pressure(t))]
        pressure = Self.pressure(t)
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent) {
        guard let t = touches.first else { return }
        let coalesced = event.coalescedTouches(for: t) ?? [t]
        pending += coalesced.map { ($0.location(in: view?.window), Self.pressure($0)) }
        predicted = (event.predictedTouches(for: t) ?? []).map { ($0.location(in: view?.window), Self.pressure($0)) }
        if state == .possible {
            let p = t.location(in: view?.window)
            if t.type == .pencil || hypot(p.x - start.x, p.y - start.y) > 3 { state = .began }
        } else {
            state = .changed
        }
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) {
        if let t = touches.first { pending += (event.coalescedTouches(for: t) ?? [t]).map { ($0.location(in: view?.window), Self.pressure($0)) } }
        state = state == .possible ? .failed : .ended
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) { state = .cancelled }

    override func reset() {
        pending = []
        predicted = []
    }

    /// The points are in the window: the driver converts them (the view it's on scrolls).
    override func location(in view: UIView?) -> CGPoint {
        view?.convert(pending.last?.0 ?? start, from: self.view?.window) ?? start
    }

    private static func pressure(_ t: UITouch) -> CGFloat {
        guard t.type == .pencil, t.maximumPossibleForce > 0 else { return 1 }
        return min(max(t.force / t.maximumPossibleForce * 1.6, 0.15), 1)
    }
}

/// Paths for the live drawing.
enum Ink {
    /// An ink stroke's outline: each point widened across its direction by the pressure, joined
    /// smoothly (midpoint curves), with round ends.
    static func outline(_ pts: [(CGPoint, CGFloat)], width: CGFloat) -> CGPath {
        let path = CGMutablePath()
        guard let first = pts.first else { return path }
        if pts.count == 1 {
            let r = width * first.1 / 2
            path.addEllipse(in: CGRect(x: first.0.x - r, y: first.0.y - r, width: 2 * r, height: 2 * r))
            return path
        }
        var left: [CGPoint] = [], right: [CGPoint] = []
        for i in pts.indices {
            let a = pts[max(i - 1, 0)].0, b = pts[min(i + 1, pts.count - 1)].0
            var dx = b.x - a.x, dy = b.y - a.y
            let len = max(hypot(dx, dy), 0.0001)
            dx /= len
            dy /= len
            let r = width * pts[i].1 / 2
            left.append(CGPoint(x: pts[i].0.x - dy * r, y: pts[i].0.y + dx * r))
            right.append(CGPoint(x: pts[i].0.x + dy * r, y: pts[i].0.y - dx * r))
        }
        func smooth(_ p: [CGPoint], into path: CGMutablePath) {
            for i in 1..<p.count {
                let mid = CGPoint(x: (p[i - 1].x + p[i].x) / 2, y: (p[i - 1].y + p[i].y) / 2)
                path.addQuadCurve(to: mid, control: p[i - 1])
            }
            path.addLine(to: p[p.count - 1])
        }
        path.move(to: left[0])
        smooth(left, into: path)
        let end = pts[pts.count - 1]
        path.addArc(center: end.0, radius: width * end.1 / 2, startAngle: atan2(left.last!.y - end.0.y, left.last!.x - end.0.x), endAngle: atan2(right.last!.y - end.0.y, right.last!.x - end.0.x), clockwise: true)
        smooth(right.reversed(), into: path)
        path.addArc(center: first.0, radius: width * first.1 / 2, startAngle: atan2(right[0].y - first.0.y, right[0].x - first.0.x), endAngle: atan2(left[0].y - first.0.y, left[0].x - first.0.x), clockwise: true)
        path.closeSubpath()
        return path
    }

    static func arrow(from a: CGPoint, to b: CGPoint, head: CGFloat) -> CGPath {
        let path = CGMutablePath()
        path.move(to: a)
        path.addLine(to: b)
        let angle = atan2(b.y - a.y, b.x - a.x)
        for s in [CGFloat.pi * 0.85, -CGFloat.pi * 0.85] {
            path.move(to: b)
            path.addLine(to: CGPoint(x: b.x + cos(angle + s) * head, y: b.y + sin(angle + s) * head))
        }
        return path
    }
}

/// The frame around a picked annotation: drag inside to move it, a corner to resize it.
final class AnnotationFrame: UIView {
    enum Grip { case middle, topLeft, topRight, bottomLeft, bottomRight }

    var onDrag: ((Grip, CGPoint, Bool) -> Void)?
    var movable = true
    var resizable = true {
        didSet { for k in knobs { k.isHidden = !resizable } }
    }
    private let border = CAShapeLayer()
    private var knobs: [UIView] = []
    private var grip = Grip.middle
    private var startPoint: CGPoint = .zero

    override init(frame: CGRect) {
        super.init(frame: frame)
        border.fillColor = nil
        border.lineWidth = 1.5
        border.actions = ["path": NSNull()]
        layer.addSublayer(border)
        for _ in 0..<4 {
            let k = UIView(frame: CGRect(x: 0, y: 0, width: 12, height: 12))
            k.backgroundColor = .white
            k.layer.borderWidth = 1.5
            k.layer.cornerRadius = 6
            k.isUserInteractionEnabled = false
            addSubview(k)
            knobs.append(k)
        }
        ThemeColor.observe(self) { [unowned self] in
            border.strokeColor = Palette.handle.cgColor
            for k in knobs { k.layer.borderColor = Palette.handle.cgColor }
        }
        addGestureRecognizer(UIPanGestureRecognizer(target: self, action: #selector(pan(_:))))
        isAccessibilityElement = false
    }

    required init?(coder: NSCoder) { fatalError() }

    /// Around `r` (in the superview), with 22 points to grab outside it.
    func place(_ r: CGRect) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        frame = r.insetBy(dx: -22, dy: -22)
        let inner = CGRect(x: 22, y: 22, width: r.width, height: r.height)
        border.path = CGPath(rect: inner, transform: nil)
        let corners = [CGPoint(x: inner.minX, y: inner.minY), CGPoint(x: inner.maxX, y: inner.minY), CGPoint(x: inner.minX, y: inner.maxY), CGPoint(x: inner.maxX, y: inner.maxY)]
        for (k, c) in zip(knobs, corners) { k.center = c }
        CATransaction.commit()
    }

    @objc private func pan(_ g: UIPanGestureRecognizer) {
        let p = g.location(in: self)
        if g.state == .began {
            startPoint = p
            let inner = bounds.insetBy(dx: 22, dy: 22)
            let near = { (c: CGPoint) in hypot(c.x - p.x, c.y - p.y) < 30 }
            // Well inside the annotation moves it, however small it is; near a corner resizes.
            let core = inner.insetBy(dx: 22 + min(14, inner.width / 4 - 6), dy: 22 + min(14, inner.height / 4 - 6))
            grip = !resizable || core.contains(p) ? .middle
                : near(CGPoint(x: inner.minX, y: inner.minY)) ? .topLeft
                : near(CGPoint(x: inner.maxX, y: inner.minY)) ? .topRight
                : near(CGPoint(x: inner.minX, y: inner.maxY)) ? .bottomLeft
                : near(CGPoint(x: inner.maxX, y: inner.maxY)) ? .bottomRight : .middle
            if grip == .middle, !movable { g.state = .cancelled }
            return
        }
        let t = g.translation(in: superview)
        onDrag?(grip, t, g.state == .ended)
    }
}
