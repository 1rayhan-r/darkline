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
    /// Fit page (a whole page in view) rather than fit width, for every document.
    @AppStorage("fit-page") private var fitPage = false
    @State private var goToShown = false
    @State private var goToText = ""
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
            PageSurface(session: session, dimmed: dimmed, fitPage: fitPage)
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
                    PageIndicator(session: session) { goToShown = true }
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
        .alert(Strings.goToPage, isPresented: $goToShown) {
            TextField(Strings.pageNumber(session.document.pageCount), text: $goToText)
                .keyboardType(.numberPad)
            Button(Strings.go) { goToTyped() }
            Button(Strings.cancel, role: .cancel) { goToText = "" }
        }
        .sheet(isPresented: $session.resultsShown) { ResultsSheet(session: session) }
        .sheet(isPresented: $pagesShown) { PagesSheet(session: session) }
        .sheet(isPresented: $outlineShown) { OutlineSheet(session: session) }
        .focusedSceneValue(\.reader, session)
        .onDisappear { session.close() }
    }

    /// The page typed (in the app's language's digits too), within the document.
    private func goToTyped() {
        let f = NumberFormatter()
        f.locale = Locale(identifier: Bundle.main.preferredLocalizations.first ?? "en")
        defer { goToText = "" }
        guard let n = f.number(from: goToText.trimmingCharacters(in: .whitespaces))?.intValue ?? Int(goToText) else { return }
        session.go(to: .page(min(max(n, 1), session.document.pageCount) - 1, nil))
    }

    /// What's done less often than reading: one menu, so the bars stay small. Its contents are
    /// made once the first page is in (building a menu costs the first page time): until then the
    /// same button, looking the same.
    @ViewBuilder
    private var moreMenu: some View {
        if session.firstPageIn { moreMenuReady } else { Button(Strings.more, systemImage: "ellipsis") {} }
    }

    private var moreMenuReady: some View {
        Menu {
            if let folder = session.folderName {
                Section(Strings.inFolder(folder)) {
                    if session.revealable {
                        Button(Strings.showInFiles, systemImage: "folder") { session.revealInFiles() }
                    }
                }
            }
            Button(Strings.goToPage, systemImage: "arrow.turn.down.right") { goToShown = true }
            Button(Strings.copyPageText, systemImage: "doc.on.doc") { session.copyPageText() }
            Picker(selection: $fitPage) {
                Label(Strings.fitWidth, systemImage: "arrow.left.and.right").tag(false)
                Label(Strings.fitPage, systemImage: "doc").tag(true)
            } label: { EmptyView() }
                .pickerStyle(.inline)
            Toggle(Strings.dimPages, systemImage: "moon", isOn: $dimmed)
            Button(Strings.printDialog, systemImage: "printer") { session.print() }
        } label: {
            Label(Strings.more, systemImage: "ellipsis")
        }
    }
}

/// "12 / 340" in the bottom bar; a tap asks which page to go to.
private struct PageIndicator: View {
    let session: ReaderSession
    let goTo: () -> Void

    var body: some View {
        Button(action: goTo) {
            Text(verbatim: Strings.pageOf(session.currentPage + 1, session.document.pageCount))
                .monospacedDigit()
                .font(.subheadline)
                .lineLimit(1)
                .fixedSize()
                .foregroundStyle(.secondary)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(.rect)
        }
        .accessibilityLabel(Strings.pageOfCount(session.currentPage + 1, session.document.pageCount))
        .accessibilityHint(Strings.goToPage)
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
            .accessibilityAddTraits(.updatesFrequently)
            if session.hitCount > 0 {
                StepButton(label: Strings.previousMatch, symbol: "chevron.up") { session.step(-1) }
                StepButton(label: Strings.nextMatch, symbol: "chevron.down") { session.step(1) }
                StepButton(label: Strings.matches, symbol: "list.bullet") { session.resultsShown = true }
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
        // The count's colour, which the glass keeps legible over the page in both appearances (the
        // accent is near-white in dark, faint on a light pill over white paper).
        .foregroundStyle(.primary)
        .accessibilityLabel(label)
    }
}
