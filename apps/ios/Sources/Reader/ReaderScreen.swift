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
    @Environment(\.scenePhase) private var phase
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
        .toolbar(session.chromeHidden || regular || session.markupShown ? .hidden : .visible, for: .bottomBar)
        .statusBarHidden(session.chromeHidden)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button(Strings.markup, systemImage: "pencil.tip.crop.circle") {
                    // At once: the bar takes the bottom bar's place.
                    var t = Transaction()
                    t.disablesAnimations = true
                    withTransaction(t) { session.markupShown.toggle() }
                }
                .symbolVariant(session.markupShown ? .fill : .none)
                .accessibilityAddTraits(session.markupShown ? .isSelected : [])
            }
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
            VStack(spacing: 8) {
                if session.typing != nil {
                    FieldBar(session: session)
                } else {
                    if session.searchShown, session.searched { SearchBar(session: session) }
                    if session.markupShown, !session.chromeHidden { MarkupBar(session: session) }
                }
            }
            .padding(.bottom, 8)
        }
        .overlay(alignment: .bottom) {
            if let n = session.added { AddedPill(count: n) { session.undo() }.padding(.bottom, 96) }
        }
        .sheet(item: $session.textEntry) { TextEntrySheet(entry: $0, session: session) }
        .sheet(item: $session.choosing) { ChoiceSheet(entry: $0, session: session) }
        .sheet(item: $session.signing) { _ in SignSheet(session: session) }
        .alert(Strings.goToPage, isPresented: $goToShown) {
            TextField(Strings.pageNumber(session.document.pageCount), text: $goToText)
                .keyboardType(.numberPad)
            Button(Strings.go) { goToTyped() }
            Button(Strings.cancel, role: .cancel) { goToText = "" }
        }
        .overlay(alignment: .top) {
            // Over the pages, under the bar: it moves nothing as it comes and goes.
            VStack(spacing: 8) {
                if session.recoverable > 0 { RecoveryBanner(session: session) }
                if session.certifiedNotice, session.certification > 0, !session.chromeHidden { CertifiedPill(level: session.certification) }
            }
            .padding(.horizontal, 12)
            .padding(.top, 8)
        }
        .alert(Strings.saveFailed(session.name), isPresented: Binding(get: { session.saveFailure != nil }, set: { if !$0 { session.saveFailure = nil } }), presenting: session.saveFailure) { f in
            Button(Strings.saveCopy) { session.saveCopy() }
            if !f.readOnly { Button(Strings.tryAgain) { session.saveNow() } }
            Button(Strings.cancel, role: .cancel) {}
        } message: { f in
            Text(f.readOnly ? Strings.saveReadOnly : Strings.saveFailedAbout)
        }
        .fileMover(isPresented: Binding(get: { session.copyToPlace != nil }, set: { if !$0 { session.copyToPlace = nil } }), file: session.copyToPlace) { result in
            if case let .success(placed) = result { session.onReopen?(placed) }
        }
        .onChange(of: phase) { _, p in if p == .background { session.saveNow() } }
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
            Button(Strings.scanPages, systemImage: "doc.viewfinder") { session.onScan?() }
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

/// Offers back the edits a session that ended without saving them left (a crash, the system
/// closing the app): restored unsaved, to review, undo or save; or dropped.
private struct RecoveryBanner: View {
    let session: ReaderSession

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(Strings.recoveryTitle).font(.headline)
            Text(Strings.recoveryAbout(session.recoverable))
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 8) {
                Spacer()
                Button(Strings.recoveryDiscard) { session.discardRecovered() }
                    .buttonStyle(.glass)
                Button { session.restoreRecovered() } label: {
                    Text(Strings.recoveryRestore).foregroundStyle(Color(Palette.onContrast))
                }
                .buttonStyle(.glassProminent)
                .tint(Color(Palette.contrast))
            }
        }
        .padding(16)
        .frame(maxWidth: 520)
        .glassEffect(.regular, in: .rect(cornerRadius: 24))
        .accessibilityElement(children: .contain)
    }
}
/// Over the reader after scanned pages went in: how many, and the way back (Undo takes them all out).
private struct AddedPill: View {
    let count: Int
    let undo: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            Text(Strings.pagesAdded(count)).monospacedDigit()
            Text("·").foregroundStyle(.secondary).accessibilityHidden(true)
            Button(Strings.undo, action: undo).fontWeight(.semibold).frame(minHeight: 44)
        }
        .font(.subheadline)
        .padding(.horizontal, 18)
        .frame(minHeight: 44)
        .glassEffect(.regular.interactive(), in: .capsule)
    }
}
