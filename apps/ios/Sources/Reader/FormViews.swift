import SwiftUI

/// The bar over the keyboard while a text field is filled: the field's own input (a password
/// hidden, several lines where the field takes them, cut at its length), the previous and next
/// fields, and Done. Each field's text goes in as the bar moves on or closes.
struct FieldBar: View {
    @Bindable var entry: FieldEntry
    let session: ReaderSession
    @FocusState private var focused: Bool

    var body: some View {
        let previous = session.neighbour(-1), next = session.neighbour(1)
        HStack(spacing: 2) {
            step(Strings.previousField, "chevron.up", previous)
            step(Strings.nextField, "chevron.down", next)
            Group {
                if entry.field.password {
                    SecureField(entry.field.label, text: $entry.text)
                } else {
                    TextField(entry.field.label, text: $entry.text, axis: entry.field.multiline ? .vertical : .horizontal)
                        .lineLimit(1...4)
                }
            }
            .focused($focused)
            .submitLabel(next != nil && !entry.field.multiline ? .next : .done)
            .onSubmit {
                if let next { session.focus(next.field, page: next.page) } else { session.endTyping() }
            }
            .onChange(of: entry.text) { _, t in
                if entry.field.maxLength > 0, t.count > entry.field.maxLength { entry.text = String(t.prefix(entry.field.maxLength)) }
            }
            .padding(.horizontal, 12)
            .frame(minHeight: 44)
            .background(.fill.tertiary, in: .rect(cornerRadius: 18))
            Button(Strings.done) { session.endTyping() }
                .fontWeight(.semibold)
                .accessibilityIdentifier("field-done")
                .frame(minWidth: 44, minHeight: 44)
                .padding(.horizontal, 6)
        }
        .padding(6)
        .glassEffect(.regular, in: .rect(cornerRadius: 26))
        .padding(.horizontal, 8)
        // Focus with every field the bar moves to (a field of another kind is a new input).
        .task(id: ObjectIdentifier(entry)) { focused = true }
    }

    /// The previous or next field; hidden (not greyed) when there's none, keeping its place.
    private func step(_ label: String, _ symbol: String, _ to: (page: Int, field: DocumentEdit.Field)?) -> some View {
        Button { if let to { session.focus(to.field, page: to.page) } } label: {
            Image(systemName: symbol).frame(width: 44, height: 44).contentShape(.rect)
        }
        .foregroundStyle(.primary)
        .opacity(to == nil ? 0 : 1)
        .allowsHitTesting(to != nil)
        .accessibilityHidden(to == nil)
        .accessibilityLabel(label)
    }
}

/// A choice field's options: one chosen (the sheet closes) or several (Done); an editable combo
/// box takes text of its own too.
struct ChoiceSheet: View {
    let entry: FieldEntry
    let session: ReaderSession
    @State private var chosen: Set<Int>
    @State private var other: String

    init(entry: FieldEntry, session: ReaderSession) {
        self.entry = entry
        self.session = session
        let opts = entry.field.options
        _chosen = State(initialValue: Set(opts.indices.filter { opts[$0].selected }))
        _other = State(initialValue: opts.contains { $0.export == entry.field.value || $0.text == entry.field.value } ? "" : entry.field.value)
    }

    private var multiple: Bool { entry.field.multiSelect }

    var body: some View {
        NavigationStack {
            List {
                if entry.field.editable {
                    TextField(Strings.choiceOther, text: $other)
                        .submitLabel(.done)
                        .onSubmit {
                            session.chooseText(other)
                            session.choosing = nil
                        }
                        .frame(minHeight: 44)
                }
                ForEach(entry.field.options.indices, id: \.self) { i in
                    Button {
                        if multiple {
                            if chosen.contains(i) { chosen.remove(i) } else { chosen.insert(i) }
                        } else {
                            session.choose([i])
                            session.choosing = nil
                        }
                    } label: {
                        HStack {
                            Text(entry.field.options[i].text.isEmpty ? entry.field.options[i].export : entry.field.options[i].text)
                                .foregroundStyle(.primary)
                            Spacer()
                            if chosen.contains(i) { Image(systemName: "checkmark").foregroundStyle(.tint).accessibilityHidden(true) }
                        }
                        .frame(minHeight: 44)
                    }
                    .accessibilityAddTraits(chosen.contains(i) ? .isSelected : [])
                }
            }
            .navigationTitle(entry.field.label)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(Strings.cancel) { session.choosing = nil } }
                if multiple {
                    ToolbarItem(placement: .confirmationAction) {
                        Button(Strings.done) {
                            session.choose(chosen.sorted())
                            session.choosing = nil
                        }
                    }
                }
            }
        }
        .presentationDetents([.medium, .large])
    }
}

/// Says, once a field of a certified document is touched, what filling does to its certification
/// (the desktop's words: level 1 allows no change at all).
struct CertifiedPill: View {
    let level: Int

    var body: some View {
        Label(level == 1 ? Strings.formCertifiedLocked : Strings.formCertified, systemImage: "checkmark.seal")
            .font(.footnote)
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .frame(maxWidth: 520)
            .glassEffect(.regular, in: .rect(cornerRadius: 18))
    }
}
