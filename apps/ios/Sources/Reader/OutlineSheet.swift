import SwiftUI

/// The document's outline as a sheet (compact width); a tap goes to the entry.
struct OutlineSheet: View {
    let session: ReaderSession
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            OutlineList(session: session) {
                session.go(to: $0)
                dismiss()
            }
            .navigationTitle(Strings.outline)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button(Strings.done) { dismiss() } } }
        }
        .presentationDetents([.medium, .large])
    }
}

/// The outline's entries, nested; their page numbers on the trailing side.
struct OutlineList: View {
    let session: ReaderSession
    let pick: (Destination) -> Void

    var body: some View {
        List(session.outline, children: \.children) { item in
            Button {
                if let d = item.destination { pick(d) }
            } label: {
                HStack {
                    Text(item.title).foregroundStyle(.primary)
                    Spacer()
                    if case let .page(p, _) = item.destination {
                        Text(verbatim: "\(p + 1)").monospacedDigit().foregroundStyle(.secondary)
                            .accessibilityLabel(Strings.page(p + 1))
                    }
                }
                .frame(minHeight: 44)
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
    }
}
