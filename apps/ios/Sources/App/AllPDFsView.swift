import SwiftUI
import UniformTypeIdentifiers

/// Home's All PDFs: every PDF in the app's folder and the folders picked (PdfIndex), found by name as
/// one types (in memory), in the order chosen (remembered); a row opens it as a recent does. With no
/// folder picked, why (iOS shows an app only the folders one chooses) beside Add folder.
struct AllPDFsView: View {
    let pdfs: PdfIndex
    let window: WindowModel
    /// Add folder: Home's importer, in folder mode (one importer a view chain).
    let addFolder: () -> Void
    @State private var query = ""
    @State private var sorted: [PdfIndex.Item] = []
    @State private var foldersShown = false
    @FocusState private var searching: Bool
    @AppStorage("all-pdfs-sort") private var sort = Order.date
    @AppStorage("all-pdfs-ascending") private var ascending = false
    @Environment(\.scenePhase) private var phase

    enum Order: String, CaseIterable {
        case name, date, size, folder

        var title: String {
            switch self {
            case .name: Strings.sortName
            case .date: Strings.sortDate
            case .size: Strings.sortSize
            case .folder: Strings.sortFolder
            }
        }
    }

    private var shown: [PdfIndex.Item] {
        let q = query.trimmingCharacters(in: .whitespaces)
        return q.isEmpty ? sorted : sorted.filter { $0.name.localizedStandardContains(q) }
    }

    var body: some View {
        let shown = self.shown
        List {
            Section {
                if pdfs.folders.isEmpty, query.isEmpty {
                    VStack(alignment: .leading, spacing: 10) {
                        Text(Strings.allPdfsAboutIos)
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                        Button(Strings.allPdfsAddFolder, systemImage: "folder.badge.plus") { addFolder() }
                            .buttonStyle(.bordered)
                    }
                    .padding(.vertical, 6)
                }
                if shown.isEmpty {
                    Text(query.isEmpty ? Strings.allPdfsNone : Strings.allPdfsNoMatch(query))
                        .foregroundStyle(.secondary)
                }
                ForEach(shown) { i in
                    Button { if let url = pdfs.url(of: i) { window.open(url: url) } } label: { PdfRow(item: i, folder: pdfs.folderName(i)) }
                }
            } header: {
                searchField
            }
        }
        .listStyle(.plain)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) { sortMenu }
            ToolbarItem(placement: .topBarTrailing) {
                Menu(Strings.allPdfsFoldersTitle, systemImage: "folder") {
                    Button(Strings.allPdfsAddFolder, systemImage: "folder.badge.plus") { addFolder() }
                    Button(Strings.allPdfsFolders, systemImage: "list.bullet") { foldersShown = true }
                }
            }
        }
        // ⌘F: the search box.
        .background { Button("") { searching = true }.keyboardShortcut("f").hidden() }
        .sheet(isPresented: $foldersShown) { FoldersSheet(pdfs: pdfs, add: addFolder) }
        .onAppear {
            order()
            pdfs.refresh()
        }
        .onChange(of: phase) { _, p in if p == .active { pdfs.refresh() } }
        .onChange(of: pdfs.items) { order() }
        .onChange(of: sort) { order() }
        .onChange(of: ascending) { order() }
    }

    /// Search, the list's header (pinned under Home's title; iOS 26 puts the system's search at the
    /// phone's foot, over Home's Open and Scan): filters by name as one types; Return or Escape ends it.
    private var searchField: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary).accessibilityHidden(true)
            TextField(Strings.allPdfsSearch, text: $query)
                .focused($searching)
                .submitLabel(.search)
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
                .onKeyPress(.escape) {
                    searching = false
                    return .handled
                }
            if !query.isEmpty {
                Button(Strings.clear, systemImage: "xmark.circle.fill") { query = "" }
                    .labelStyle(.iconOnly)
                    .foregroundStyle(.secondary)
                    .buttonStyle(.plain)
                    .frame(minWidth: 44, minHeight: 44)
            }
        }
        .padding(.leading, 12)
        .frame(minHeight: 44)
        .background(.fill.tertiary, in: .capsule)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isSearchField)
        .padding(.vertical, 6)
        .textCase(nil)
    }

    /// Sort: by name, date, size or folder, either way; said to VoiceOver as it stands.
    private var sortMenu: some View {
        Menu {
            Picker(Strings.allPdfsSort, selection: $sort) {
                ForEach(Order.allCases, id: \.self) { Text($0.title).tag($0) }
            }
            Picker(Strings.allPdfsSort, selection: $ascending) {
                Text(Strings.sortAscending).tag(true)
                Text(Strings.sortDescending).tag(false)
            }
        } label: {
            Label(Strings.allPdfsSort, systemImage: "arrow.up.arrow.down")
        }
        .accessibilityValue("\(sort.title), \(ascending ? Strings.sortAscending : Strings.sortDescending)")
    }

    /// The list in the order chosen, made again only when the list or the order changes (a search
    /// filters it as it is).
    private func order() {
        let folder = { (i: PdfIndex.Item) in pdfs.folderName(i) }
        let up: (PdfIndex.Item, PdfIndex.Item) -> Bool
        switch sort {
        case .name: up = { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
        case .date: up = { $0.modified < $1.modified }
        case .size: up = { $0.size < $1.size }
        case .folder: up = { a, b in
            let c = folder(a).localizedStandardCompare(folder(b))
            return c == .orderedSame ? a.name.localizedStandardCompare(b.name) == .orderedAscending : c == .orderedAscending
        }
        }
        let asc = ascending
        sorted = pdfs.items.sorted { asc ? up($0, $1) : up($1, $0) }
    }
}

/// A PDF in All PDFs, as a recent's row: an icon where the recent's page is (no page drawn), its name,
/// and its folder, date and size.
private struct PdfRow: View {
    let item: PdfIndex.Item
    let folder: String

    var body: some View {
        HStack(spacing: 12) {
            Rectangle().fill(Color(.layer01))
                .aspectRatio(1 / 1.414, contentMode: .fit)
                .overlay(Rectangle().strokeBorder(Color(.border), lineWidth: 0.5))
                .overlay { Image(systemName: "doc.text").font(.system(size: 13)).foregroundStyle(Color(.icon)) }
                .frame(width: Library.thumbWidth, height: 44)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(item.name)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .foregroundStyle(.primary)
                Text("\(folder) · \(item.modified.formatted(.dateTime.day().month().year().locale(Strings.locale))) · \(item.size.formatted(.byteCount(style: .file).locale(Strings.locale)))")
                    .monospacedDigit()
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
        }
        .frame(minHeight: 56)
        .accessibilityElement(children: .combine)
    }
}

/// The folders whose PDFs are listed: the app's own, and each one picked with Remove (its files stay);
/// Add folder.
private struct FoldersSheet: View {
    let pdfs: PdfIndex
    let add: () -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            List {
                Section {
                    Label(About.name, systemImage: "folder")
                    ForEach(pdfs.folders) { f in
                        HStack {
                            Label(f.name, systemImage: "folder")
                            Spacer()
                            Button(Strings.remove, role: .destructive) { pdfs.remove(f) }
                                .buttonStyle(.borderless)
                        }
                    }
                } footer: {
                    Text(Strings.allPdfsFoldersAbout)
                }
            }
            .navigationTitle(Strings.allPdfsFoldersTitle)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(Strings.done) { dismiss() } }
                ToolbarItem(placement: .primaryAction) {
                    Button(Strings.allPdfsAddFolder, systemImage: "folder.badge.plus") {
                        dismiss()
                        add()
                    }
                }
            }
        }
        .presentationDetents([.medium, .large])
    }
}
