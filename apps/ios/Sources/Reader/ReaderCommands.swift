import SwiftUI

extension FocusedValues {
    /// The document in the focused window, for the menu bar's commands.
    @Entry var reader: ReaderSession?
}

/// The iPad's menu bar (and the list ⌘ shows): finding and zooming in the focused window's
/// document. Arrows turn pages from the pages themselves (`ReaderController.keyCommands`).
struct ReaderCommands: Commands {
    @FocusedValue(\.reader) private var session

    var body: some Commands {
        CommandGroup(after: .textEditing) {
            Section {
                Button(T.findMenu) { session?.searchShown = true }
                    .keyboardShortcut("f")
                Button(T.findNext) { session?.step(1) }
                    .keyboardShortcut("g")
                Button(T.findPrevious) { session?.step(-1) }
                    .keyboardShortcut("g", modifiers: [.command, .shift])
            }
            .disabled(session == nil)
        }
        CommandGroup(before: .toolbar) {
            Section {
                Button(T.zoomIn) { session?.surface?.zoom(.zoomIn) }
                    .keyboardShortcut("+")
                Button(T.zoomOut) { session?.surface?.zoom(.zoomOut) }
                    .keyboardShortcut("-")
                Button(T.fitWidth) { session?.surface?.zoom(.fit) }
                    .keyboardShortcut("0")
            }
            .disabled(session == nil)
        }
    }
}
