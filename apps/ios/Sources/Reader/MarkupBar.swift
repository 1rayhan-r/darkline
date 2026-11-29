import SwiftUI

/// The markup tools, a compact bar under the pages: ink, note, rectangle, arrow and text box,
/// Sign, the colour, undo and redo. Undo and redo keep their places when there's nothing to undo or
/// redo (hidden, not greyed), so the bar doesn't move. Where 44-point cells don't fit across (most
/// iPhones upright), they're 40 wide, touching, still 44 tall.
struct MarkupBar: View {
    @Bindable var session: ReaderSession

    var body: some View {
        ViewThatFits(in: .horizontal) {
            row(44, gap: 2)
            row(40, gap: 0)
        }
    }

    private func row(_ cell: CGFloat, gap: CGFloat) -> some View {
        HStack(spacing: 0) {
            ForEach(MarkupTool.allCases, id: \.self) { t in
                let on = session.tool == t
                Button { session.tool = t } label: {
                    Image(systemName: t.symbol)
                        .frame(width: cell, height: 44)
                        .background(on ? Color.primary.opacity(0.14) : .clear, in: .circle)
                        .contentShape(.rect)
                }
                .foregroundStyle(.primary)
                .accessibilityLabel(t.name)
                .accessibilityAddTraits(on ? .isSelected : [])
            }
            Button { session.signing = SignTarget(page: session.currentPage, rect: nil) } label: {
                Image(systemName: "signature").frame(width: cell, height: 44).contentShape(.rect)
            }
            .foregroundStyle(.primary)
            .accessibilityLabel(Strings.sign)
            Divider().frame(height: 24).padding(.horizontal, gap)
            Menu {
                ForEach(Palette.Markup.allCases) { c in
                    Button { session.toolColour = c } label: {
                        Label { Text(c.name) } icon: { Image(uiImage: Self.swatch(c.color)) }
                    }
                }
            } label: {
                Circle()
                    .fill(Color(session.toolColour.color))
                    .overlay(Circle().strokeBorder(.primary.opacity(0.25), lineWidth: 1))
                    .frame(width: 22, height: 22)
                    .frame(width: cell, height: 44)
                    .contentShape(.rect)
            }
            .accessibilityLabel(Strings.colour)
            .accessibilityValue(session.toolColour.name)
            Divider().frame(height: 24).padding(.horizontal, gap)
            step(cell, Strings.undo, "arrow.uturn.backward", session.editState.canUndo) { session.undo() }
            step(cell, Strings.redo, "arrow.uturn.forward", session.editState.canRedo) { session.redo() }
        }
        .padding(.horizontal, 3 + gap * 1.5)
        .contentShape(.capsule)
        .glassEffect(.regular, in: .capsule)
        .fixedSize()
    }

    private func step(_ cell: CGFloat, _ label: String, _ symbol: String, _ available: Bool, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol).frame(width: cell, height: 44).contentShape(.rect)
        }
        .foregroundStyle(.primary)
        .opacity(available ? 1 : 0)
        .allowsHitTesting(available)
        .accessibilityHidden(!available)
        .accessibilityLabel(label)
    }

    private static func swatch(_ c: UIColor) -> UIImage {
        UIGraphicsImageRenderer(size: CGSize(width: 20, height: 20)).image { ctx in
            c.setFill()
            ctx.cgContext.fillEllipse(in: CGRect(x: 1, y: 1, width: 18, height: 18))
        }.withRenderingMode(.alwaysOriginal)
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
