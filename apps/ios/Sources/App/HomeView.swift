import SwiftUI
import UniformTypeIdentifiers

/// The documents opened before, and the way to open one.
struct HomeView: View {
    let library: Library
    @Bindable var window: WindowModel
    @State private var importing = false
    @Environment(\.openWindow) private var openWindow

    private static let appName = Bundle.main.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String ?? ""

    var body: some View {
        List {
            ForEach(library.entries) { e in
                Button { window.open(entry: e.id) } label: { RecentRow(entry: e) }
                    .contextMenu {
                        if UIApplication.shared.supportsMultipleScenes {
                            Button(Strings.openInNewWindow, systemImage: "macwindow.badge.plus") { openWindow(value: DocumentRef(entry: e.id)) }
                            Divider()
                        }
                        Button(Strings.removeRecent, systemImage: "minus.circle", role: .destructive) { library.remove([e.id]) }
                    }
            }
            .onDelete { library.remove($0.map { library.entries[$0].id }) }
        }
        .listStyle(.insetGrouped)
        .overlay {
            if library.entries.isEmpty {
                ContentUnavailableView {
                    Label(Strings.emptyTitle, systemImage: "doc")
                } description: {
                    Text(Strings.homeHint)
                } actions: {
                    Button { importing = true } label: {
                        // On the accent (near-black, near-white in dark): the background's colour.
                        Text(Strings.openAPdf).foregroundStyle(Color(.systemBackground))
                    }
                    .buttonStyle(.glassProminent)
                }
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
                    .glassEffect(.regular, in: .capsule)
                    .padding(.bottom, 16)
            }
        }
        .navigationTitle(Self.appName)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button(Strings.openAPdf, systemImage: "plus") { importing = true }
                    .keyboardShortcut("o")
            }
        }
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
    }
}

private struct RecentRow: View {
    let entry: Library.Entry

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: "doc.text")
                .font(.title3)
                .foregroundStyle(.secondary)
                .frame(width: 28)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(entry.name)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .foregroundStyle(.primary)
                Text("\(Strings.pageCount(entry.pages)) · \(entry.opened.formatted(.relative(presentation: .named)))")
                    .monospacedDigit()
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
        }
        .frame(minHeight: 44)
        .accessibilityElement(children: .combine)
    }
}
