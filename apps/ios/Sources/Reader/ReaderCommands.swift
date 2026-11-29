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
        CommandGroup(replacing: .undoRedo) {
            Button(Strings.undo) { session?.undo() }
                .keyboardShortcut("z")
                .disabled(!(session?.editState.canUndo ?? false))
            Button(Strings.redo) { session?.redo() }
                .keyboardShortcut("z", modifiers: [.command, .shift])
                .disabled(!(session?.editState.canRedo ?? false))
        }
        CommandGroup(after: .textEditing) {
            Section {
                Button(Strings.find) { session?.searchShown = true }
                    .keyboardShortcut("f")
                Button(Strings.findNext) { session?.step(1) }
                    .keyboardShortcut("g")
                Button(Strings.findPrevious) { session?.step(-1) }
                    .keyboardShortcut("g", modifiers: [.command, .shift])
            }
            .disabled(session == nil)
        }
        CommandGroup(before: .toolbar) {
            Section {
                Button(Strings.zoomIn) { session?.surface?.zoom(.zoomIn) }
                    .keyboardShortcut("+")
                Button(Strings.zoomOut) { session?.surface?.zoom(.zoomOut) }
                    .keyboardShortcut("-")
                Button(Strings.fitWidth) { session?.surface?.zoom(.fit) }
                    .keyboardShortcut("0")
            }
            .disabled(session == nil)
        }
    }
}
