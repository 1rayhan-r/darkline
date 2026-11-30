import SwiftUI

/// The phone's bar under the pages: Pages, Highlight, Draw, Sign and Add, each its word under its
/// icon. While drawing, the Draw pill takes its place at the same height, so nothing moves.
struct ToolBar: View {
    @Bindable var session: ReaderSession
    let pages: () -> Void

    /// The bar's and the pill's height: a 44-point target and its word, in the glass.
    static let height: CGFloat = 60

    var body: some View {
        HStack(spacing: 0) {
            BarButton(Strings.pages, "square.grid.2x2", action: pages)
                .accessibilityIdentifier("tool-pages")
            BarButton(Strings.highlight, "highlighter", on: session.highlighting) { session.toggleHighlight() }
            BarButton(Strings.draw, "pencil.tip.crop.circle") { session.draw(true) }
            BarButton(Strings.sign, "signature") { session.sign() }
            // Its menu is made once the first page is in (building a menu costs the first page
            // time): until then the same button, looking the same.
            if session.firstPageIn {
                Menu { AddItems(session: session) } label: { BarLabel(Strings.add, "plus.circle") }
                    .menuOrder(.fixed)
            } else {
                BarButton(Strings.add, "plus.circle") {}
            }
        }
        .padding(.horizontal, 6)
        .frame(height: Self.height)
        .contentShape(.capsule)
        .barGlass(in: .capsule)
        .padding(.horizontal, 16)
    }
}

/// Add's menu: what's put on a page (the phone's Add; the iPad's ⋯).
struct AddItems: View {
    let session: ReaderSession

    var body: some View {
        Button(Strings.note, systemImage: "note.text") { session.place(.note) }
        Button(Strings.textBox, systemImage: "character.textbox") { session.place(.textBox) }
        Button(Strings.image, systemImage: "photo") { session.endTools(); session.imagePicking = true }
        Button(Strings.stamp, systemImage: "seal") { session.endTools(); session.stamping = StampEntry() }
        Button(Strings.scanPages, systemImage: "doc.viewfinder") { session.onScan?() }
    }
}

/// Drawing, the only mode: Pen, Rectangle and Arrow, the colour, Undo, and Done, in the bar's
/// place (the phone) or under the pages (the iPad). Undo keeps its place when there's nothing to
/// undo (hidden, not greyed), so the pill doesn't change.
struct DrawPill: View {
    @Bindable var session: ReaderSession

    var body: some View {
        HStack(spacing: 0) {
            ForEach([MarkupTool.ink, .rectangle, .arrow], id: \.self) { t in
                BarButton(t.name, t.symbol, on: session.tool == t) { session.drawWith(t) }
            }
            Menu {
                ForEach(Palette.Markup.allCases) { c in
                    Button { session.toolColour = c } label: {
                        Label { Text(c.name) } icon: { Image(uiImage: Self.swatch(c.color)) }
                    }
                }
            } label: {
                BarLabel(Strings.colour) {
                    Circle()
                        .fill(Color(session.toolColour.color))
                        .overlay(Circle().strokeBorder(.primary.opacity(0.25), lineWidth: 1))
                        .frame(width: 20, height: 20)
                }
            }
            .menuOrder(.fixed)
            .accessibilityValue(session.toolColour.name)
            BarButton(Strings.undo, "arrow.uturn.backward") { session.undo() }
                .opacity(session.editState.canUndo ? 1 : 0)
                .allowsHitTesting(session.editState.canUndo)
                .accessibilityHidden(!session.editState.canUndo)
            Button { session.draw(false) } label: {
                Text(Strings.done)
                    .fontWeight(.semibold)
                    .foregroundStyle(Color(Palette.onContrast))
                    .padding(.horizontal, 6)
                    .frame(minHeight: 44)
            }
            .buttonStyle(.glassProminent)
            .tint(Color(Palette.contrast))
            .fixedSize()
            .layoutPriority(1)
            .padding(.leading, 4)
            .accessibilityIdentifier("draw-done")
        }
        .padding(.leading, 6)
        .padding(.trailing, 8)
        .frame(height: ToolBar.height)
        .contentShape(.capsule)
        .barGlass(in: .capsule)
        .padding(.horizontal, 16)
    }

    static func swatch(_ c: UIColor) -> UIImage {
        UIGraphicsImageRenderer(size: CGSize(width: 20, height: 20)).image { ctx in
            c.setFill()
            ctx.cgContext.fillEllipse(in: CGRect(x: 1, y: 1, width: 18, height: 18))
        }.withRenderingMode(.alwaysOriginal)
    }
}

extension View {
    /// The glass of the bars and pills over the pages, tinted with the background: the glass alone
    /// turns light over white paper while what's on it stays light in dark mode, and goes unseen.
    func barGlass(in shape: some Shape) -> some View {
        // Tinted nearly to the background: the words and icons keep their contrast over any page.
        glassEffect(.regular.tint(Color(.systemBackground).opacity(0.94)), in: shape)
    }
}

/// A bar's or pill's button: its icon with its word under it, on a tinted ground while it's on.
struct BarButton: View {
    let title: String
    let symbol: String
    var on = false
    let action: () -> Void

    init(_ title: String, _ symbol: String, on: Bool = false, action: @escaping () -> Void) {
        self.title = title
        self.symbol = symbol
        self.on = on
        self.action = action
    }

    var body: some View {
        Button(action: action) { BarLabel(title, symbol, on: on) }
            .accessibilityAddTraits(on ? .isSelected : [])
    }
}

/// An icon with its word under it, a whole cell to tap. Its word grows with the reader's text size
/// only so far, as the system's tab bars' do (five fit in the bar); past that, a long press shows it
/// large (the large content viewer).
struct BarLabel<Icon: View>: View {
    let title: String
    var on = false
    /// Destructive: in the danger colour.
    var danger = false
    @ViewBuilder let icon: Icon

    init(_ title: String, on: Bool = false, danger: Bool = false, @ViewBuilder icon: () -> Icon) {
        self.title = title
        self.on = on
        self.danger = danger
        self.icon = icon()
    }

    var body: some View {
        VStack(spacing: 3) {
            icon.font(.system(size: 19)).frame(height: 24)
            Text(title)
                .font(.caption2)
                .lineLimit(1)
                .minimumScaleFactor(0.8)
        }
        .dynamicTypeSize(...DynamicTypeSize.xLarge)
        .foregroundStyle(danger ? AnyShapeStyle(.red) : AnyShapeStyle(.primary))
        .frame(maxWidth: .infinity, minHeight: 52)
        .background(on ? Color.primary.opacity(0.12) : .clear, in: .rect(cornerRadius: 14))
        .contentShape(.rect)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(title)
        .accessibilityShowsLargeContentViewer { Label { Text(title) } icon: { icon } }
    }
}

extension BarLabel where Icon == Image {
    init(_ title: String, _ symbol: String, on: Bool = false, danger: Bool = false) {
        self.init(title, on: on, danger: danger) { Image(systemName: symbol) }
    }
}

/// A note's or text box's text: typed, then added to the page (or changed). The sheet stays,
/// saying why under the field, when the text can't be set (a text box's non-Latin letters).
struct TextEntrySheet: View {
    @Bindable var entry: TextEntry
    let session: ReaderSession
    @FocusState private var focused: Bool

    private var adding: Bool {
        if case .change = entry.target { false } else { true }
    }

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 8) {
                TextField(entry.isTextBox ? Strings.text : Strings.note, text: $entry.text, axis: .vertical)
                    .lineLimit(3...8)
                    .focused($focused)
                    .padding(12)
                    .background(.fill.tertiary, in: .rect(cornerRadius: 12))
                    .overlay {
                        if entry.problem != nil { RoundedRectangle(cornerRadius: 12).strokeBorder(.red, lineWidth: 1) }
                    }
                if let problem = entry.problem {
                    Label(problem, systemImage: "exclamationmark.circle")
                        .font(.subheadline)
                        .foregroundStyle(.red)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
            }
            .padding(16)
            .navigationTitle(entry.isTextBox ? Strings.textBox : Strings.note)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(Strings.cancel) { session.textEntry = nil } }
                ToolbarItem(placement: .confirmationAction) {
                    Button { session.commit(entry) } label: {
                        // A try keeps the button's size, with a spinner for its label.
                        ZStack {
                            Text(adding ? Strings.add : Strings.done).opacity(entry.working ? 0 : 1)
                            if entry.working { ProgressView() }
                        }
                    }
                }
            }
        }
        .presentationDetents([.medium])
        .onAppear { focused = true }
    }
}