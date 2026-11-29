import SwiftUI

/// The iPad's sidebar: the pages as thumbnails or the outline, beside the pages. A tap goes there.
struct DocumentSidebar: View {
    static let width: CGFloat = 300
    let session: ReaderSession
    @SceneStorage("sidebar-outline") private var outlineShown = false

    var body: some View {
        VStack(spacing: 0) {
            if !session.outline.isEmpty {
                Picker(selection: $outlineShown) {
                    Text(Strings.pages).tag(false)
                    Text(Strings.outline).tag(true)
                } label: { EmptyView() }
                    .pickerStyle(.segmented)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 8)
            }
            if outlineShown, !session.outline.isEmpty {
                OutlineList(session: session) { session.go(to: $0) }
            } else {
                ThumbnailGrid(session: session, current: session.currentPage) { session.go(to: .page($0, nil)) }
                    .ignoresSafeArea(edges: .bottom)
            }
        }
        .background(Color(.secondarySystemBackground).ignoresSafeArea())
    }
}
