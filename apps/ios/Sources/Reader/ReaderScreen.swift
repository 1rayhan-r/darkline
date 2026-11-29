import SwiftUI

/// A document's screen: the pages, with the system's own bars and sheets around them. At regular
/// width (iPad) the thumbnails and outline sit in a sidebar beside the pages and the bars stay in
/// the top one; at compact width (iPhone, a narrow Split View) they're sheets from the bottom bar.
struct ReaderScreen: View {
    @Bindable var session: ReaderSession
    @Environment(\.horizontalSizeClass) private var sizeClass
    @SceneStorage("sidebar") private var sidebarShown = true
    /// The pages darkened (night reading), for every document.
    @AppStorage("dim-pages") private var dimmed = false
    @State private var pagesShown = false
    @State private var outlineShown = false

    private var regular: Bool { sizeClass == .regular }

    var body: some View {
        // The pages keep their place in the tree whether or not the sidebar shows, so a change of
        // width re-lays them out instead of making them again.
        HStack(spacing: 0) {
            if regular, sidebarShown {
                DocumentSidebar(session: session)
                    .frame(width: DocumentSidebar.width)
                Divider().ignoresSafeArea()
            }
            PageSurface(session: session, dimmed: dimmed)
                .ignoresSafeArea()
        }
        .background(Color(Palette.canvas).ignoresSafeArea())
        // The page number is read only by these two small views, so a page change while
        // scrolling re-evaluates them and not this whole screen.
        .background { if regular { PageSubtitle(session: session) } }
        .navigationTitle(session.title)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(session.chromeHidden ? .hidden : .visible, for: .navigationBar)
        .toolbar(session.chromeHidden || regular ? .hidden : .visible, for: .bottomBar)
        .statusBarHidden(session.chromeHidden)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) { moreMenu }
            if regular {
                ToolbarItem(placement: .topBarLeading) {
                    Button(sidebarShown ? Strings.hideSidebar : Strings.showSidebar, systemImage: "sidebar.leading") {
                        // Lands at once: animating it would lay the pages out on every frame.
                        var t = Transaction()
                        t.disablesAnimations = true
                        withTransaction(t) { sidebarShown.toggle() }
                    }
                }
                ToolbarItem(placement: .primaryAction) {
                    ShareLink(item: session.url) { Label(Strings.share, systemImage: "square.and.arrow.up") }
                }
            } else {
                ToolbarItemGroup(placement: .bottomBar) {
                    Button(Strings.pages, systemImage: "square.grid.2x2") { pagesShown = true }
                    if !session.outline.isEmpty {
                        Button(Strings.outline, systemImage: "list.bullet.indent") { outlineShown = true }
                    }
                    Spacer()
                    PageIndicator(session: session)
                    Spacer()
                    ShareLink(item: session.url) { Label(Strings.share, systemImage: "square.and.arrow.up") }
                }
            }
        }
        .searchable(text: $session.query, isPresented: $session.searchShown, placement: .toolbar, prompt: Strings.findInDocument)
        .searchToolbarBehavior(.minimize)
        .onSubmit(of: .search) { session.runSearch() }
        .safeAreaInset(edge: .bottom) {
            if session.searchShown, session.searched {
                SearchBar(session: session).padding(.bottom, 8)
            }
        }
        .sheet(isPresented: $pagesShown) { PagesSheet(session: session) }
        .sheet(isPresented: $outlineShown) { OutlineSheet(session: session) }
        .focusedSceneValue(\.reader, session)
        .onDisappear { session.close() }
    }

    /// What's done less often than reading: one menu, so the bars stay small.
    private var moreMenu: some View {
        Menu {
            Toggle(Strings.dimPages, systemImage: "moon", isOn: $dimmed)
        } label: {
            Label(Strings.more, systemImage: "ellipsis")
        }
    }
}

/// "12 / 340" in the bottom bar.
private struct PageIndicator: View {
    let session: ReaderSession

    var body: some View {
        Text(verbatim: Strings.pageOf(session.currentPage + 1, session.document.pageCount))
            .monospacedDigit()
            .font(.subheadline)
            .lineLimit(1)
            .fixedSize()
            .foregroundStyle(.secondary)
            .accessibilityLabel(Strings.pageOfCount(session.currentPage + 1, session.document.pageCount))
            .accessibilityIdentifier("page-indicator")
    }
}

/// "Page 12 of 340" under the title (regular width), set from below the screen's body.
private struct PageSubtitle: View {
    let session: ReaderSession

    var body: some View {
        Color.clear.navigationSubtitle(Strings.pageOfCount(session.currentPage + 1, session.document.pageCount))
    }
}

/// "3 of 27" with the previous and next hit, under the pages while a search shows.
private struct SearchBar: View {
    let session: ReaderSession

    var body: some View {
        HStack(spacing: 4) {
            Group {
                if let n = session.currentNumber {
                    Text(verbatim: Strings.matchCount(n, session.hitCount))
                } else if session.searching {
                    Text(verbatim: Strings.finding)
                } else {
                    Text(verbatim: Strings.noMatches)
                }
            }
            .monospacedDigit()
            .font(.subheadline)
            .padding(.leading, 16)
            .accessibilityIdentifier("search-count")
            if session.hitCount > 0 {
                StepButton(label: Strings.previousMatch, symbol: "chevron.up") { session.step(-1) }
                StepButton(label: Strings.nextMatch, symbol: "chevron.down") { session.step(1) }
            }
        }
        .frame(minHeight: 44)
        .padding(.trailing, session.hitCount > 0 ? 4 : 16)
        // Taps anywhere on the bar stay on it; none fall through to the page (which hides the bars).
        .contentShape(.capsule)
        .glassEffect(.regular, in: .capsule)
    }
}

/// A chevron with a whole 44-point square to tap, not just its glyph.
private struct StepButton: View {
    let label: String
    let symbol: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: symbol)
                .frame(width: 44, height: 44)
                .contentShape(.rect)
        }
        .accessibilityLabel(label)
    }
}
