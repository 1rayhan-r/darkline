import SwiftUI
import UniformTypeIdentifiers

/// The camera: a 3:4 preview with the page found outlined in the accent, one line of guidance, the
/// shutter (always live; a ring closes round it as Auto takes the page), the pages so far (they
/// open the review), Auto, the torch, Close (the scan is kept). Dark whatever the appearance; on
/// iPad the controls stand at the side.
struct ScanScreen: View {
    @Bindable var model: ScanModel
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.scenePhase) private var phase

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            if sizeClass == .regular {
                HStack(spacing: 0) {
                    VStack(spacing: 0) {
                        topBar
                        Spacer(minLength: 0)
                        preview
                        Spacer(minLength: 0)
                    }
                    controls(vertical: true).frame(width: 132)
                }
            } else {
                VStack(spacing: 0) {
                    topBar
                    preview
                    Spacer(minLength: 0)
                    controls(vertical: false).padding(.bottom, 8)
                    Spacer(minLength: 0)
                }
            }
        }
        .environment(\.colorScheme, .dark)
        .statusBarHidden()
        .onAppear { model.start() }
        .onChange(of: phase) { _, p in
            if p == .background { model.pause() } else if p == .active { model.resume() }
        }
        .sheet(isPresented: $model.reviewing) {
            ReviewSheet(model: model)
                .presentationDetents([.large])
                .presentationSizing(.page)
                .interactiveDismissDisabled()
        }
    }

    private var topBar: some View {
        HStack {
            GlassIcon(symbol: "xmark", label: Strings.close) { model.close() }
            Spacer()
            Text(model.destination)
                .font(.footnote)
                .foregroundStyle(.white.opacity(0.7))
                .lineLimit(1)
                .truncationMode(.middle)
            Spacer()
            // The torch where there's one; its place kept where there isn't.
            GlassIcon(symbol: model.torch ? "flashlight.on.fill" : "flashlight.off.fill", label: Strings.torch) { model.torch.toggle() }
                .accessibilityAddTraits(model.torch ? .isSelected : [])
                .opacity(model.source?.hasTorch == true ? 1 : 0)
                .allowsHitTesting(model.source?.hasTorch == true)
                .accessibilityHidden(model.source?.hasTorch != true)
        }
        .padding(.horizontal, 16)
        .frame(height: 64)
    }

    private var preview: some View {
        Color.black
            .aspectRatio(3 / 4, contentMode: .fit)
            .overlay {
                switch model.access {
                case .allowed:
                    if let source = model.source { SourceView(view: source.preview) }
                case .denied:
                    Problem(text: Strings.cameraOff) {
                        Button(Strings.openSettings) {
                            if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
                        }
                        .buttonStyle(.glass)
                    }
                case .failed:
                    Problem(text: Strings.cameraFailed) { EmptyView() }
                case .asking:
                    EmptyView()
                }
            }
            .overlay { OutlineView(quad: model.quad, locked: model.locked, small: model.guidance == .closer) }
            .overlay(alignment: .bottom) {
                if model.access == .allowed {
                    Text(model.problem ? Strings.scanWriteFailed : model.guidance.text)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(.white)
                        .multilineTextAlignment(.center)
                        .padding(.horizontal, 16)
                        .frame(minHeight: 36)
                        .glassEffect(.regular, in: .capsule)
                        .padding(.bottom, 20)
                        .accessibilityAddTraits(.updatesFrequently)
                }
            }
            .clipped()
    }

    @ViewBuilder private func controls(vertical: Bool) -> some View {
        let stack = PageStack(model: model)
        let shutter = Shutter(ring: model.auto ? model.ring : 0) { model.capture() }
        let auto = Button { model.auto.toggle() } label: {
            HStack(spacing: 6) {
                Image(systemName: model.auto ? "a.circle.fill" : "a.circle")
                Text(Strings.auto)
            }
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(.white)
            .fixedSize()
            .frame(minHeight: 32)
        }
        .buttonStyle(.glass)
        .accessibilityLabel(Strings.autoCapture)
        .accessibilityAddTraits(model.auto ? .isSelected : [])
        if vertical {
            VStack(spacing: 40) { auto; shutter; stack }.frame(maxHeight: .infinity)
        } else {
            HStack {
                stack.frame(width: 96, alignment: .leading)
                Spacer()
                shutter
                Spacer()
                auto.frame(width: 96, alignment: .trailing)
            }
            .padding(.horizontal, 20)
            .frame(height: 128)
        }
    }
}

/// The source's own view (the camera's preview layer, or a debug still).
private struct SourceView: UIViewRepresentable {
    let view: UIView
    func makeUIView(context: Context) -> UIView { view }
    func updateUIView(_ uiView: UIView, context: Context) {}
    /// The box it's given (a still's own size would spill out of it).
    func sizeThatFits(_ proposal: ProposedViewSize, uiView: UIView, context: Context) -> CGSize? { proposal.replacingUnspecifiedDimensions() }
}

/// What went wrong with the camera, where its picture would be, and what to do.
private struct Problem<Action: View>: View {
    let text: String
    @ViewBuilder let action: Action

    var body: some View {
        VStack(spacing: 16) {
            Text(text)
                .font(.body)
                .foregroundStyle(.white)
                .multilineTextAlignment(.center)
            action
        }
        .padding(32)
    }
}

/// A round glass button: an icon, a 44 pt target, a name for VoiceOver.
struct GlassIcon: View {
    let symbol: String
    let label: String
    let action: () -> Void

    init(symbol: String, label: String, action: @escaping () -> Void) {
        self.symbol = symbol
        self.label = label
        self.action = action
    }

    var body: some View {
        Button(action: action) { Image(systemName: symbol).font(.body.weight(.semibold)).frame(width: 44, height: 44) }
            .buttonStyle(.glass)
            .buttonBorderShape(.circle)
            .accessibilityLabel(label)
    }
}

/// The page found: the accent, a light fill, the rest dimmed; dots at its corners once it's held
/// steady; dashed white while it's too small. Decoration: VoiceOver has the guidance.
private struct OutlineView: View {
    let quad: Quad?
    let locked: Bool
    let small: Bool

    var body: some View {
        GeometryReader { g in
            if let quad {
                let p = quad.points.map { CGPoint(x: $0.x * g.size.width, y: $0.y * g.size.height) }
                let shape = Path { $0.addLines(p); $0.closeSubpath() }
                if !small {
                    Path { $0.addRect(CGRect(origin: .zero, size: g.size)); $0.addPath(shape) }
                        .fill(.black.opacity(0.28), style: FillStyle(eoFill: true))
                    shape.fill(Color(Palette.accent).opacity(0.10))
                }
                shape.stroke(small ? Color.white.opacity(0.85) : Color(Palette.accent), style: StrokeStyle(lineWidth: 3, lineJoin: .round, dash: small ? [10, 8] : []))
                if locked, !small {
                    ForEach(0..<4, id: \.self) { i in
                        Circle().fill(.white).frame(width: 12, height: 12).overlay(Circle().stroke(Color(Palette.accent), lineWidth: 3)).position(p[i])
                    }
                }
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// The shutter, 88 pt, white; Auto's ring in the accent round it.
private struct Shutter: View {
    let ring: Double
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            ZStack {
                Circle().stroke(.white, lineWidth: 4).frame(width: 76, height: 76)
                Circle().fill(.white).frame(width: 62, height: 62)
                Circle().trim(from: 0, to: ring).stroke(Color(Palette.accent), style: StrokeStyle(lineWidth: 4, lineCap: .round)).rotationEffect(.degrees(-90)).frame(width: 86, height: 86)
            }
            .frame(width: 88, height: 88)
            .contentShape(.circle)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(Strings.capturePage)
        .accessibilityIdentifier("scan-shutter")
    }
}

/// The pages so far: the last on top, the count under it; it opens the review.
private struct PageStack: View {
    let model: ScanModel

    var body: some View {
        let pages = model.draft.pages
        if pages.isEmpty {
            Color.clear.frame(width: 60, height: 70)
        } else {
            Button { model.reviewing = true } label: {
                VStack(spacing: 6) {
                    ZStack {
                        ForEach(Array(pages.suffix(3).reversed().enumerated()), id: \.element.id) { k, p in
                            Group {
                                if let t = model.thumbs[p.id] { Image(uiImage: t).resizable().aspectRatio(contentMode: .fit) } else { Color.white }
                            }
                            .frame(width: 44, height: 62)
                            .background(.white)
                            .clipShape(.rect(cornerRadius: 3))
                            .shadow(color: .black.opacity(0.45), radius: 2, y: 1)
                            .rotationEffect(.degrees(Double(k) * -5))
                            .offset(x: CGFloat(k) * -4)
                            .zIndex(Double(-k))
                        }
                    }
                    .frame(width: 60, height: 70)
                    Text(Strings.pageCount(pages.count))
                        .font(.caption.weight(.medium))
                        .monospacedDigit()
                        .foregroundStyle(.white)
                }
                .frame(minWidth: 60, minHeight: 44)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Strings.pagesCaptured(pages.count))
            .accessibilityIdentifier("scan-pages")
        }
    }
}

/// The review, over the camera (still warm under it): the pages in a strip (dragged to reorder),
/// the selected one large with its actions, its colour mode, and the button named for what it does.
struct ReviewSheet: View {
    @Bindable var model: ScanModel
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var selected: UUID?
    @State private var dragging: UUID?

    private var pages: [ScanPage] { model.draft.pages }
    private var current: ScanPage? { pages.first { $0.id == selected } ?? pages.last }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 20) {
                    filmstrip
                    if let page = current {
                        // A fixed box, the page fitted in it: turned or recut, nothing around it moves.
                        Color.clear
                            .frame(height: sizeClass == .regular ? 560 : 290)
                            .frame(maxWidth: .infinity)
                            .overlay {
                                if let p = model.pictures[page.id] {
                                    Image(uiImage: p).resizable().aspectRatio(contentMode: .fit)
                                        .background(.white)
                                        .clipShape(.rect(cornerRadius: 4))
                                        .shadow(color: .black.opacity(0.18), radius: 6, y: 2)
                                }
                            }
                        .onTapGesture { model.cropping = page }
                        .accessibilityElement()
                        .accessibilityLabel(Strings.page(index(page) + 1))
                        .accessibilityAddTraits(.isButton)
                        .accessibilityAction { model.cropping = page }
                        HStack(spacing: 0) {
                            PageAction(title: Strings.crop, symbol: "crop") { model.cropping = page }
                            PageAction(title: Strings.rotate, symbol: "rotate.right") {
                                var p = page
                                p.turns = (p.turns + 1) % 4
                                model.update(p)
                            }
                            PageAction(title: Strings.retake, symbol: "camera") { model.retake(page) }
                            PageAction(title: Strings.delete, symbol: "trash", destructive: true) { model.remove(page) }
                        }
                        ModePicker(mode: Binding(get: { page.mode }, set: { m in
                            var p = page
                            p.mode = m
                            model.update(p)
                        }), sizes: page.sizes)
                    }
                }
                .padding(.horizontal, 16)
                .padding(.top, 8)
            }
            .safeAreaInset(edge: .bottom) {
                VStack(spacing: 8) {
                Button { model.save() } label: {
                    Text(model.draft.target.name.map { Strings.addPages(pages.count, $0) } ?? Strings.saveAsPdf)
                        .font(.body.weight(.semibold))
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .foregroundStyle(Color(Palette.onContrast))
                        .frame(maxWidth: .infinity, minHeight: 34)
                }
                .buttonStyle(.glassProminent)
                .tint(Color(Palette.contrast))
                .controlSize(.large)
                    footer
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
            }
            .navigationTitle(Strings.pageCount(pages.count))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) { Button(Strings.keepScanning) { model.reviewing = false } }
            }
        }
        .fullScreenCover(item: $model.cropping) { CornerEditor(model: model, page: $0) }
    }

    private func index(_ page: ScanPage) -> Int { pages.firstIndex { $0.id == page.id } ?? 0 }

    /// Under the button: what saving waits for (a bar while it does), why it failed, or the pages'
    /// size in the file once every one is made.
    @ViewBuilder private var footer: some View {
        if model.saving, !model.recognising.isEmpty {
            VStack(spacing: 6) {
                ProgressView(value: Double(model.readingPage - 1), total: Double(pages.count))
                Text(Strings.makingSearchable(model.readingPage, pages.count)).font(.footnote).monospacedDigit().foregroundStyle(.secondary)
            }
        } else if model.problem {
            Text(Strings.scanWriteFailed).font(.footnote).foregroundStyle(.red).multilineTextAlignment(.center)
        } else if model.saveFailed {
            Text(Strings.scanNotSaved(pages.count)).font(.footnote).foregroundStyle(.red).multilineTextAlignment(.center)
        } else {
            // Its line kept while the first sizes are made (shown once there are).
            Text(Strings.scanSummary(pages.count, Self.bytes(pages.reduce(0) { $0 + $1.size })))
                .font(.footnote)
                .monospacedDigit()
                .foregroundStyle(.secondary)
                .opacity(pages.allSatisfy({ $0.size > 0 }) ? 1 : 0)
        }
    }

    static func bytes(_ n: Int) -> String { ByteCountFormatter.string(fromByteCount: Int64(n), countStyle: .file) }

    private var filmstrip: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 12) {
                ForEach(Array(pages.enumerated()), id: \.element.id) { i, p in
                    let on = p.id == current?.id
                    Button { selected = p.id } label: {
                        VStack(spacing: 6) {
                            Group {
                                if let t = model.thumbs[p.id] { Image(uiImage: t).resizable().aspectRatio(contentMode: .fit) } else { Color.white.aspectRatio(1 / 1.414, contentMode: .fit) }
                            }
                            .frame(height: 72)
                            .background(.white)
                            .clipShape(.rect(cornerRadius: 3))
                            .overlay(RoundedRectangle(cornerRadius: 5).stroke(on ? Color(Palette.accent) : Color(.separator), lineWidth: on ? 3 : 1).padding(-3))
                            Text("\(i + 1)").font(.caption.weight(on ? .semibold : .regular)).monospacedDigit().foregroundStyle(on ? .primary : .secondary)
                        }
                        .frame(minWidth: 44, minHeight: 44)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(p.size > 0 ? Strings.scannedPage(i + 1, Self.bytes(p.size)) : Strings.page(i + 1))
                    .accessibilityAddTraits(on ? .isSelected : [])
                    .accessibilityActions {
                        Button(Strings.retake) { model.retake(p) }
                        Button(Strings.rotate) {
                            var r = p
                            r.turns = (r.turns + 1) % 4
                            model.update(r)
                        }
                        Button(Strings.delete) { model.remove(p) }
                    }
                    .onDrag {
                        dragging = p.id
                        return NSItemProvider(object: p.id.uuidString as NSString)
                    }
                    .onDrop(of: [.text], delegate: Reorder(target: p.id, dragging: $dragging, model: model))
                }
            }
            .padding(.vertical, 6)
            .frame(maxWidth: .infinity)
        }
    }
}

/// A page dragged in the strip: the others make way as it passes over them.
private struct Reorder: DropDelegate {
    let target: UUID
    @Binding var dragging: UUID?
    let model: ScanModel

    func dropEntered(info: DropInfo) {
        let pages = model.draft.pages
        guard let d = dragging, d != target, let from = pages.firstIndex(where: { $0.id == d }), let to = pages.firstIndex(where: { $0.id == target }) else { return }
        withAnimation(.snappy(duration: 0.2)) { model.draft.move(from: from, to: to) }
    }

    func dropUpdated(info: DropInfo) -> DropProposal? { DropProposal(operation: .move) }

    func performDrop(info: DropInfo) -> Bool {
        dragging = nil
        return true
    }
}

/// One of a page's actions: its symbol over its name, a 44 pt target.
private struct PageAction: View {
    let title: String
    let symbol: String
    var destructive = false
    let action: () -> Void

    var body: some View {
        Button(role: destructive ? .destructive : nil, action: action) {
            VStack(spacing: 4) {
                Image(systemName: symbol).font(.title3)
                Text(title).font(.caption)
            }
            .foregroundStyle(destructive ? Color.red : Color.primary)
            .frame(maxWidth: .infinity, minHeight: 52)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

/// Auto, Text or Colour, with the size each makes of the page under its name (once it's made).
private struct ModePicker: View {
    @Binding var mode: ScanMode
    let sizes: [Int]

    var body: some View {
        VStack(spacing: 6) {
            Picker(Strings.colourMode, selection: $mode) {
                ForEach(ScanMode.allCases, id: \.self) { Text($0.name).tag($0) }
            }
            .pickerStyle(.segmented)
            .accessibilityValue(sizes[mode.rawValue] > 0 ? "\(mode.name), \(ReviewSheet.bytes(sizes[mode.rawValue]))" : mode.name)
            HStack(spacing: 0) {
                    ForEach(ScanMode.allCases, id: \.self) { m in
                        Text(ReviewSheet.bytes(sizes[m.rawValue]))
                            .font(.caption.weight(m == mode ? .semibold : .regular))
                            .monospacedDigit()
                            .foregroundStyle(m == mode ? .primary : .secondary)
                            .frame(maxWidth: .infinity)
                    }
            }
            // Its line kept while the sizes are first made.
            .opacity(sizes.allSatisfy({ $0 > 0 }) ? 1 : 0)
            .accessibilityHidden(true)
        }
    }
}

/// A page's corners on its photo: four handles (44 pt targets) dragged with a loupe over the
/// finger, Reset to where they were found, a quarter turn, the colour mode; Looks right keeps them.
struct CornerEditor: View {
    let model: ScanModel
    @State private var page: ScanPage
    @State private var photo: UIImage?
    @State private var held: Int?
    @Environment(\.dismiss) private var dismiss

    init(model: ScanModel, page: ScanPage) {
        self.model = model
        _page = State(initialValue: page)
    }

    private var number: Int { (model.draft.pages.firstIndex { $0.id == page.id } ?? 0) + 1 }

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            VStack(spacing: 16) {
                HStack {
                    GlassIcon(symbol: "xmark", label: Strings.cancel) { dismiss() }
                    Spacer()
                    Text(Strings.page(number)).font(.headline).foregroundStyle(.white)
                    Spacer()
                    GlassIcon(symbol: "rotate.right", label: Strings.rotate) { page.turns = (page.turns + 1) % 4 }
                }
                .padding(.horizontal, 16)
                .frame(height: 56)
                picture
                VStack(spacing: 16) {
                    ModePicker(mode: $page.mode, sizes: model.draft.pages.first { $0.id == page.id }?.sizes ?? [0, 0, 0])
                    HStack {
                        Button(Strings.reset) { page.corners = page.found }.buttonStyle(.glass).controlSize(.large)
                        Spacer()
                        Button {
                            model.update(page)
                            dismiss()
                        } label: {
                            Text(Strings.looksRight).font(.body.weight(.semibold)).foregroundStyle(.black).padding(.horizontal, 12)
                        }
                        .buttonStyle(.glassProminent)
                        .tint(.white)
                        .controlSize(.large)
                    }
                }
                .padding(.horizontal, 16)
                .padding(.bottom, 8)
                .frame(maxWidth: 560)
            }
        }
        .environment(\.colorScheme, .dark)
        .statusBarHidden()
        .task {
            model.draft.photo(page.id) { url in
                guard let url else { return }
                Task { photo = await Task.detached(priority: .userInitiated) { ScanImages.photo(url, maxSide: 2000) }.value }
            }
        }
    }

    private var picture: some View {
        let names = [Strings.cornerTopLeft, Strings.cornerTopRight, Strings.cornerBottomRight, Strings.cornerBottomLeft]
        return Color.clear
            .aspectRatio(photo.map { $0.size.width / max($0.size.height, 1) } ?? 3 / 4, contentMode: .fit)
            .overlay { if let photo { Image(uiImage: photo).resizable() } }
            .overlay {
                GeometryReader { g in
                    let p = page.corners.points.map { CGPoint(x: $0.x * g.size.width, y: $0.y * g.size.height) }
                    let shape = Path { $0.addLines(p); $0.closeSubpath() }
                    Path { $0.addRect(CGRect(origin: .zero, size: g.size)); $0.addPath(shape) }
                        .fill(.black.opacity(0.55), style: FillStyle(eoFill: true))
                    shape.stroke(.white, lineWidth: 2)
                    ForEach(0..<4, id: \.self) { i in
                        Circle().fill(.white).frame(width: 24, height: 24)
                            .overlay(Circle().stroke(Color(Palette.accent), lineWidth: 3))
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                            .position(p[i])
                            .gesture(DragGesture(minimumDistance: 0, coordinateSpace: .named("photo"))
                                .onChanged { v in
                                    held = i
                                    page.corners.points[i] = CGPoint(x: min(max(v.location.x / g.size.width, 0), 1), y: min(max(v.location.y / g.size.height, 0), 1))
                                }
                                .onEnded { _ in held = nil })
                            .accessibilityElement()
                            .accessibilityLabel(names[i])
                            .accessibilityAdjustableAction { d in nudge(i, out: d == .increment) }
                    }
                    if let i = held, let photo {
                        // Over the finger, to the side away from the photo's edge.
                        Loupe(image: photo, at: page.corners.points[i], size: g.size)
                            .position(x: p[i].x + (p[i].x > g.size.width / 2 ? -70 : 70), y: max(p[i].y - 110, 60))
                    }
                }
                .coordinateSpace(name: "photo")
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .padding(.horizontal, 16)
    }

    /// VoiceOver's swipe up or down: the corner a little out from the page's middle, or in.
    private func nudge(_ i: Int, out: Bool) {
        let c = page.corners.points.reduce(CGPoint.zero) { CGPoint(x: $0.x + $1.x / 4, y: $0.y + $1.y / 4) }
        let p = page.corners.points[i], k: CGFloat = out ? 1.03 : 0.97
        page.corners.points[i] = CGPoint(x: min(max(c.x + (p.x - c.x) * k, 0), 1), y: min(max(c.y + (p.y - c.y) * k, 0), 1))
    }
}

/// What's under the finger, three times larger, above it, with a cross at the corner.
private struct Loupe: View {
    let image: UIImage
    let at: CGPoint
    let size: CGSize

    var body: some View {
        let d: CGFloat = 116, k: CGFloat = 3
        Image(uiImage: image)
            .resizable()
            .frame(width: size.width * k, height: size.height * k)
            .offset(x: d / 2 - at.x * size.width * k, y: d / 2 - at.y * size.height * k)
            .frame(width: d, height: d, alignment: .topLeading)
            .clipShape(Circle())
            .overlay {
                ZStack {
                    Rectangle().fill(Color(Palette.accent)).frame(width: 2, height: 22)
                    Rectangle().fill(Color(Palette.accent)).frame(width: 22, height: 2)
                }
            }
            .overlay(Circle().stroke(.white, lineWidth: 3))
            .shadow(color: .black.opacity(0.5), radius: 8, y: 3)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }
}