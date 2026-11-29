import SwiftUI

@main
struct ReaderApp: App {
    @State private var library = Library()

    init() {
        Perf.appInit()
    }

    var body: some Scene {
        WindowGroup {
            NavigationStack {
                HomeView(library: library)
                    .navigationDestination(item: $library.current) { ReaderScreen(session: $0) }
            }
            // Files, the share sheet's "Open in", and other apps hand documents over here.
            .onOpenURL { library.open(url: $0, animated: false) }
        }
    }
}
