import SwiftUI

/// The iPad's sidebar: the pages as thumbnails or the outline, beside the pages. A tap goes there.
/// Select picks pages (or the pointer's Shift- and Command-click, or a two-finger drag) for Rotate,
/// Extract and Delete, in a bar at its foot, and a long press drags one to reorder; the keyboard
/// deletes and turns them too.
struct DocumentSidebar: View {
    static let width: CGFloat = 300
    @Bindable var session: ReaderSession
    @SceneStorage("sidebar-outline") private var outlineShown = false

    private var thumbnails: Bool { !outlineShown || session.outline.isEmpty || session.selectingPages }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                if session.selectingPages {
                    Text(session.selectedPages.isEmpty ? Strings.selectPages : Strings.pagesSelected(session.selectedPages.count))
                        .font(.headline)
                        .monospacedDigit()
                        .frame(maxWidth: .infinity, alignment: .leading)
                } else if !session.outline.isEmpty {
                    Picker(selection: $outlineShown) {
                        Text(Strings.pages).tag(false)
                        Text(Strings.outline).tag(true)
                    } label: { EmptyView() }
                        .pickerStyle(.segmented)
                } else {
                    Spacer()
                }
                if thumbnails { SelectButton(session: session).frame(minHeight: 44) }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 4)
            .frame(minHeight: 52)
            if thumbnails {
                ThumbnailGrid(session: session, current: session.currentPage, selecting: session.selectingPages) { session.go(to: .page($0, nil)) }
                    .ignoresSafeArea(edges: .bottom)
                    .safeAreaInset(edge: .bottom) {
                        if session.selectingPages, !session.selectedPages.isEmpty { PageActions(session: session).padding(.bottom, 8) }
                    }
            } else {
                OutlineList(session: session) { session.go(to: $0) }
            }
        }
        .background(Color(.secondarySystemBackground).ignoresSafeArea())
        .modifier(ExtractedMover(session: session))
    }
}
