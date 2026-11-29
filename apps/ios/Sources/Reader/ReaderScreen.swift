import SwiftUI

/// A document's screen: the pages, with the system's own bars and sheets around them.
struct ReaderScreen: View {
    @Bindable var session: ReaderSession
    @State private var searchShown = false
    @State private var pagesShown = false
    @State private var outlineShown = false

    var body: some View {
        PageSurface(session: session)
            .ignoresSafeArea()
            .navigationTitle(session.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar(session.chromeHidden ? .hidden : .visible, for: .navigationBar, .bottomBar)
            .statusBarHidden(session.chromeHidden)
            .toolbar {
                ToolbarItemGroup(placement: .bottomBar) {
                    Button(Strings.pages, systemImage: "square.grid.2x2") { pagesShown = true }
                    if !session.outline.isEmpty {
                        Button(Strings.contents, systemImage: "list.bullet.indent") { outlineShown = true }
                    }
                    Spacer()
                    Text(verbatim: "\(session.currentPage + 1) / \(session.document.pageCount)")
                        .monospacedDigit()
                        .font(.subheadline)
                        .lineLimit(1)
                        .fixedSize()
                        .foregroundStyle(.secondary)
                        .accessibilityLabel(Strings.pageOfCount(session.currentPage + 1, session.document.pageCount))
                        .accessibilityIdentifier("page-indicator")
                    Spacer()
                    ShareLink(item: session.url) { Label(Strings.share, systemImage: "square.and.arrow.up") }
                }
            }
            .searchable(text: $session.query, isPresented: $searchShown, placement: .toolbar, prompt: Strings.findInDocument)
            .searchToolbarBehavior(.minimize)
            .onSubmit(of: .search) { session.runSearch() }
            .onChange(of: searchShown) { _, shown in if !shown { session.clearSearch() } }
            .safeAreaInset(edge: .bottom) {
                if searchShown, session.searched {
                    SearchBar(session: session).padding(.bottom, 8)
                }
            }
            .sheet(isPresented: $pagesShown) { PagesSheet(session: session) }
            .sheet(isPresented: $outlineShown) { OutlineSheet(session: session) }
            .onDisappear { session.close() }
    }
}

/// "3 of 27" with the previous and next hit, under the pages while a search shows.
private struct SearchBar: View {
    let session: ReaderSession

    var body: some View {
        HStack(spacing: 4) {
            Group {
                if let n = session.currentNumber {
                    Text(verbatim: "\(n) of \(session.hitCount)")
                } else if session.searching {
                    Text(Strings.finding)
                } else {
                    Text(Strings.noMatches)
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
