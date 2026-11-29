import SwiftUI

/// The document's outline; a tap goes to the entry.
struct OutlineSheet: View {
    let session: ReaderSession
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            List(session.outline, children: \.children) { item in
                Button {
                    if let d = item.destination {
                        session.go(to: d)
                        dismiss()
                    }
                } label: {
                    HStack {
                        Text(item.title).foregroundStyle(.primary)
                        Spacer()
                        if case let .page(p, _) = item.destination {
                            Text("\(p + 1)").monospacedDigit().foregroundStyle(.secondary)
                        }
                    }
                }
            }
            .listStyle(.plain)
            .navigationTitle(Strings.contents)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button(Strings.done) { dismiss() } } }
        }
        .presentationDetents([.medium, .large])
    }
}
