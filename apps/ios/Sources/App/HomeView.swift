import SwiftUI
import UniformTypeIdentifiers

/// The documents opened before, and the way to open one.
struct HomeView: View {
    @Bindable var library: Library
    @State private var importing = false

    private static let appName = Bundle.main.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String ?? ""

    var body: some View {
        List {
            ForEach(library.entries) { e in
                Button { library.open(e) } label: { RecentRow(entry: e) }
            }
            .onDelete { library.remove($0.map { library.entries[$0].id }) }
        }
        .listStyle(.insetGrouped)
        .overlay {
            if library.entries.isEmpty {
                ContentUnavailableView {
                    Label("No documents yet", systemImage: "doc")
                } description: {
                    Text("PDFs you open appear here.")
                } actions: {
                    Button("Open a PDF") { importing = true }.buttonStyle(.glassProminent)
                }
            }
        }
        .overlay(alignment: .bottom) {
            if let name = library.opening {
                Label("Opening “\(name)”…", systemImage: "doc")
                    .font(.subheadline)
                    .padding(.horizontal, 16)
                    .frame(minHeight: 44)
                    .glassEffect(.regular, in: .capsule)
                    .padding(.bottom, 16)
            }
        }
        .navigationTitle(Self.appName)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button("Open a PDF", systemImage: "plus") { importing = true }
            }
        }
        .fileImporter(isPresented: $importing, allowedContentTypes: [.pdf]) { result in
            if case let .success(url) = result { library.open(url: url) }
        }
        .alert("Couldn’t open the document", isPresented: Binding(get: { library.failure != nil }, set: { if !$0 { library.failure = nil } })) {
            Button("OK") { library.failure = nil }
        } message: {
            Text(library.failure ?? "")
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
            VStack(alignment: .leading, spacing: 2) {
                Text(entry.name)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .foregroundStyle(.primary)
                Text("\(entry.pages) \(entry.pages == 1 ? "page" : "pages") · \(entry.opened, format: .relative(presentation: .named))")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
        }
        .frame(minHeight: 44)
    }
}
