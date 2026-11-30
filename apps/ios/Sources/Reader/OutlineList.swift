import SwiftUI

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
