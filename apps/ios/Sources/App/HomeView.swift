import SwiftUI
import UniformTypeIdentifiers

/// Home (docs: first start, Home and Settings, direction A): the first time, three ways in (Open a
/// PDF, Scan a document, Try a sample); then the scans left unfinished, the documents opened before
/// (their first page, where they were left, a lock on a protected one), and Open and Scan in the
/// bottom bar (in the top bar on iPad, the list a readable column). Settings in the top bar.
struct HomeView: View {
    let library: Library
    @Bindable var window: WindowModel
    @State private var importing = false
    @State private var settings = false
    @Environment(\.openWindow) private var openWindow
    @Environment(\.horizontalSizeClass) private var sizeClass

    private var empty: Bool { library.entries.isEmpty && window.drafts.isEmpty }

    var body: some View {
        Group {
            if empty {
                FirstRun(wide: sizeClass == .regular, open: { importing = true }, scan: { window.scan(ScanTarget()) }, sample: { window.openSample() })
            } else {
                list
            }
        }
        .overlay(alignment: .bottom) {
            if let name = window.opening {
                Label(Strings.opening(name), systemImage: "doc")
                    .font(.subheadline)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .padding(.horizontal, 16)
                    .frame(minHeight: 44)
                    .surface(in: .capsule)
                    .padding(.bottom, 16)
            }
        }
        .navigationTitle(About.name)
        .onAppear {
            window.loadDrafts()
            library.readThumbnails()
        }
        .toolbar { toolbar }
        .sheet(isPresented: $settings) { SettingsView().presentationSizing(.page) }
        .fileImporter(isPresented: $importing, allowedContentTypes: [.pdf]) { result in
            if case let .success(url) = result { window.open(url: url) }
        }
        .alert(Strings.cantOpenDocument, isPresented: Binding(get: { window.failure != nil }, set: { if !$0 { window.failure = nil } }), presenting: window.failure) { f in
            if f.reopens {
                Button(Strings.openFromFiles) { importing = true }
                if let id = f.entry {
                    Button(Strings.removeRecent, role: .destructive) { library.remove([id]) }
                }
                Button(Strings.cancel, role: .cancel) {}
            } else {
                Button(Strings.ok) {}
            }
        } message: { f in
            Text(Strings.couldntOpen(f.name, f.reason))
        }
        // A document left whose edits couldn't be saved where it is: a copy, or later (restored then).
        .alert(Strings.saveFailed(window.leftUnsaved?.name ?? ""), isPresented: Binding(get: { window.leftUnsaved != nil && !window.copyingLeft }, set: { _ in })) {
            Button(Strings.saveCopy) { window.saveLeftCopy() }
            Button(Strings.cancel, role: .cancel) { window.keepLeftForLater() }
        } message: {
            Text(window.leftUnsaved?.editing?.readOnly == true ? Strings.saveReadOnly : Strings.saveFailedAbout)
        }
        .fileMover(isPresented: Binding(get: { window.leftUnsaved?.copyToPlace != nil }, set: { if !$0 { window.leftUnsaved?.copyToPlace = nil } }), file: window.leftUnsaved?.copyToPlace) { result in
            if case let .success(placed) = result { window.leftCopyPlaced(placed) } else { window.leftCopyPlaced(nil) }
        } onCancellation: {
            window.leftCopyPlaced(nil)
        }
    }

    private var list: some View {
        List {
            if !window.drafts.isEmpty {
                Section {
                    ForEach(window.drafts) { DraftRow(draft: $0, window: window) }
                }
            }
            if !library.entries.isEmpty {
                Section {
                    ForEach(library.entries) { e in
                        Button { window.open(entry: e.id) } label: { RecentRow(entry: e, thumb: library.thumbs[e.id]) }
                            .contextMenu {
                                if UIApplication.shared.supportsMultipleScenes {
                                    Button(Strings.openInNewWindow, systemImage: "macwindow.badge.plus") { openWindow(value: DocumentRef(entry: e.id)) }
                                    Divider()
                                }
                                Button(Strings.removeRecent, systemImage: "minus.circle", role: .destructive) { library.remove([e.id]) }
                            }
                    }
                    .onDelete { library.remove($0.map { library.entries[$0].id }) }
                } header: {
                    Text(Strings.recent)
                }
            }
        }
        .listStyle(.plain)
        .frame(maxWidth: sizeClass == .regular ? 680 : .infinity)
        .frame(maxWidth: .infinity)
    }

    @ToolbarContentBuilder private var toolbar: some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) {
            Button(Strings.settings, systemImage: "gearshape") { settings = true }
        }
        if !empty {
            if sizeClass == .regular {
                ToolbarItem(placement: .topBarTrailing) {
                    Button(Strings.scanDocument, systemImage: "doc.viewfinder") { window.scan(ScanTarget()) }
                }
                ToolbarItem(placement: .topBarTrailing) { openButton }
            } else {
                ToolbarItem(placement: .bottomBar) { openButton }
                ToolbarSpacer(.fixed, placement: .bottomBar)
                ToolbarItem(placement: .bottomBar) {
                    Button(Strings.scanDocument) { window.scan(ScanTarget()) }
                }
                ToolbarSpacer(.flexible, placement: .bottomBar)
            }
        }
    }

    private var openButton: some View {
        Button { importing = true } label: {
            Text(Strings.openAPdf).onPrimaryInk()
        }
        .buttonStyle(.glassProminent)
        .primaryTint()
        .keyboardShortcut("o")
    }
}

/// Home the first time: what it's for, Open a PDF in the contrast colour, Scan a document and Try a
/// sample beside it; in the upper middle, left-aligned like the title (centred, in a row, on iPad).
private struct FirstRun: View {
    let wide: Bool
    let open: () -> Void
    let scan: () -> Void
    let sample: () -> Void

    var body: some View {
        ScrollView {
            VStack(alignment: wide ? .center : .leading, spacing: 0) {
                Text(Strings.nothingToRead)
                    .font(.title2.weight(.semibold))
                    .padding(.bottom, 8)
                Text(Strings.nothingToReadBodyScan)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(wide ? .center : .leading)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.bottom, 28)
                // In a row while every name fits on one line; else one under another.
                if wide {
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 12) { openButton; scanButton; sampleButton }.environment(\.homeButtonsOneLine, true).fixedSize()
                        VStack(spacing: 12) { openButton; scanButton; sampleButton }.frame(maxWidth: 360)
                    }
                } else {
                    VStack(spacing: 12) {
                        openButton
                        ViewThatFits(in: .horizontal) {
                            HStack(spacing: 12) { scanButton; sampleButton }.environment(\.homeButtonsOneLine, true)
                            VStack(spacing: 12) { scanButton; sampleButton }
                        }
                    }
                }
            }
            .frame(maxWidth: wide ? 600 : .infinity, alignment: wide ? .center : .leading)
            .padding(.horizontal, 20)
            .padding(.top, wide ? 140 : 56)
            .padding(.bottom, 20)
            .frame(maxWidth: .infinity)
        }
    }

    private var openButton: some View { Button(Strings.openAPdf, action: open).buttonStyle(HomeButton(primary: true)).keyboardShortcut("o") }
    private var scanButton: some View { Button(Strings.scanDocument, action: scan).buttonStyle(HomeButton(primary: false)) }
    private var sampleButton: some View { Button(Strings.trySample, action: sample).buttonStyle(HomeButton(primary: false)) }
}

/// Home's buttons, Rune's: the contrast fill for the main one, the neutral raised button (a fill,
/// a fine ring, a soft shadow) for the others; at least 50 points tall, filling their share of the
/// row; the text's size follows the reader's, its name on more lines where it must.
private struct HomeButton: ButtonStyle {
    let primary: Bool
    @Environment(\.homeButtonsOneLine) private var oneLine
    @Environment(\.themeColor) private var themeColor

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            // In a row each name keeps its whole width (the row is used only while all fit), never cut.
            .fixedSize(horizontal: oneLine, vertical: false)
            .font(.headline)
            .multilineTextAlignment(.center)
            .foregroundStyle(primary ? Palette.onPrimary(themeColor) : Color(.accent))
            .padding(.horizontal, 18)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity, minHeight: 50)
            .background(primary ? Palette.primary(themeColor) : Color(.buttonNeutral), in: .rect(cornerRadius: 12))
            .overlay { if !primary { RoundedRectangle(cornerRadius: 12).strokeBorder(Color(.buttonNeutralRing), lineWidth: 0.5) } }
            .shadow(color: primary ? .clear : Color(.buttonNeutralShadow), radius: 1.5, y: 1)
            .opacity(configuration.isPressed ? 0.8 : 1)
            .contentShape(.rect(cornerRadius: 12))
    }
}

/// A scan left unfinished: its first page, how many and for what, Resume scan; Discard in its menu
/// (nothing else lets a draft go).
private struct DraftRow: View {
    let draft: ScanDraftInfo
    let window: WindowModel
    @State private var thumb: UIImage?
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        // At the largest text sizes Resume scan goes under the words, which wrap as they need.
        let layout = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 10)) : AnyLayout(HStackLayout(spacing: 12))
        layout {
            HStack(spacing: 12) {
                Group {
                    if let thumb { Image(uiImage: thumb).resizable().aspectRatio(contentMode: .fit) } else { Color.white }
                }
                .frame(width: 28, height: 40)
                .background(.white)
                .overlay(Rectangle().stroke(Color(.separator), lineWidth: 0.5))
                .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(Strings.unfinishedScan).foregroundStyle(.primary)
                    Text(Strings.scanFor(draft.pages, draft.target.name ?? Strings.scanNewPdf))
                        .monospacedDigit()
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }
                .fixedSize(horizontal: false, vertical: true)
            }
            if !typeSize.isAccessibilitySize { Spacer(minLength: 8) }
            Button(Strings.resumeScan) { window.resume(draft) }
                .buttonStyle(.glass)
                .font(.subheadline.weight(.semibold))
                .lineLimit(1)
                .fixedSize()
        }
        .frame(minHeight: 44)
        .contextMenu {
            Button(Strings.discard, systemImage: "trash", role: .destructive) { window.discard(draft) }
        }
        .task {
            let dir = draft.dir
            thumb = await Task.detached(priority: .utility) { ScanDraft.thumbnail(dir) }.value
        }
    }
}

extension EnvironmentValues {
    /// Home's buttons stand in a row, each name on one line.
    @Entry var homeButtonsOneLine = false
}

/// A document opened before: its first page (a lock over it if it needs a password), its name,
/// the page it was left on and when.
private struct RecentRow: View {
    let entry: Library.Entry
    let thumb: UIImage?

    var body: some View {
        HStack(spacing: 12) {
            ZStack {
                if let thumb, entry.locked != true {
                    Image(uiImage: thumb).resizable().aspectRatio(contentMode: .fit)
                        .overlay(Rectangle().strokeBorder(Color(.border), lineWidth: 0.5))
                } else {
                    Rectangle().fill(Color(.layer01))
                        .aspectRatio(1 / 1.414, contentMode: .fit)
                        .overlay(Rectangle().strokeBorder(Color(.border), lineWidth: 0.5))
                }
                if entry.locked == true {
                    Image(systemName: "lock.fill").font(.system(size: 13, weight: .semibold)).foregroundStyle(Color(.icon))
                }
            }
            .frame(width: Library.thumbWidth, height: 44)
            .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(entry.name)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .foregroundStyle(.primary)
                Text("\(Strings.recentMeta(entry.page + 1, entry.pages)) · \(entry.opened.formatted(.relative(presentation: .named).locale(Strings.locale)))")
                    .monospacedDigit()
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
        }
        .frame(minHeight: 56)
        .accessibilityElement(children: .combine)
        .accessibilityValue(entry.locked == true ? Strings.passwordProtected : "")
    }
}