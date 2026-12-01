import XCTest

/// Notes as the desktop has them: Add note on a selection makes a highlight carrying the note, its
/// bubble open for the words; its marker, named for VoiceOver by its kind and words, opens the
/// bubble again; Show notes hides the markers and brings them back; the Notes tab lists it and
/// goes to it; Delete takes it away.
final class NotesTests: XCTestCase {
    private var app: XCUIApplication!

    override func setUp() {
        continueAfterFailure = false
        app = XCUIApplication()
    }

    private func any(_ id: String) -> XCUIElement { app.descendants(matching: .any)[id] }

    private func marker(_ prefix: String) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", prefix)).firstMatch
    }

    /// A tap where a finger would (the page's heading spans the page for VoiceOver's hit test).
    private func press(_ e: XCUIElement) {
        e.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
    }

    /// The Notes tab: in the pages sheet on the phone (Pages in the bar under the pages), in the
    /// sidebar on the iPad (shown first if it's hidden).
    private func openNotesTab() {
        let pages = any("tool-pages")
        if pages.exists {
            pages.tap()
        } else if !app.buttons["Notes"].firstMatch.exists {
            app.buttons["Show sidebar"].firstMatch.tap()
        }
        let tab = app.buttons["Notes"].firstMatch
        XCTAssertTrue(tab.waitForExistence(timeout: 5), "the Notes tab")
        tab.tap()
    }

    /// ⋯ ▸ Show notes.
    private func toggleShowNotes() {
        app.buttons["More"].firstMatch.tap()
        let item = app.buttons["Show notes"].firstMatch
        XCTAssertTrue(item.waitForExistence(timeout: 5))
        item.tap()
    }

    @MainActor
    func testAddNoteOnASelectionAndFindItAgain() {
        app.launchArguments = ["-ReaderSample"]
        app.launch()
        let page = any("page-0")
        XCTAssertTrue(page.waitForExistence(timeout: 10))
        // A word of the first page's text, selected, then Add note.
        page.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.2)).press(forDuration: 1.0)
        let add = app.menuItems["Add note"].firstMatch
        XCTAssertTrue(add.waitForExistence(timeout: 5), "Add note in the selection's menu")
        add.tap()
        let words = any("note-words")
        XCTAssertTrue(words.waitForExistence(timeout: 5), "the bubble opens for the words")
        words.typeText("Check this")
        any("note-done").tap()

        // Its marker: a button named by its kind, the words it covers and its words.
        let m = marker("Comment on")
        XCTAssertTrue(m.waitForExistence(timeout: 5))
        XCTAssertTrue(m.label.hasSuffix("Check this"), m.label)
        press(m)
        XCTAssertTrue(words.waitForExistence(timeout: 5))
        XCTAssertEqual(words.value as? String, "Check this")
        any("note-done").tap()

        // Show notes off: no marker; on again: back.
        toggleShowNotes()
        XCTAssertTrue(m.waitForNonExistence(timeout: 5))
        toggleShowNotes()
        XCTAssertTrue(m.waitForExistence(timeout: 5))

        // The Notes tab lists it; a tap goes there and opens it.
        openNotesTab()
        // The list's row, not the marker (whose name has the words too).
        let row = app.buttons.matching(NSPredicate(format: "label CONTAINS %@ AND NOT (label BEGINSWITH %@)", "Check this", "Comment on")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 5))
        row.tap()
        XCTAssertTrue(words.waitForExistence(timeout: 5), "picked in the list, its bubble opens")

        // Delete: gone from the page.
        any("note-delete").tap()
        XCTAssertTrue(marker("Comment on").waitForNonExistence(timeout: 5))
    }

    /// The notes artifact's recordings: a document given in NOTES_DOC (absolute), the steps paced
    /// for a screen recording. Skipped without it.
    @MainActor
    func testTourForTheRecordings() throws {
        guard let doc = ProcessInfo.processInfo.environment["NOTES_DOC"] else {
            throw XCTSkip("NOTES_DOC isn't set: the recordings' tour runs only when asked")
        }
        app.launchArguments = ["-ReaderOpen", doc, "-theme-color", "harbor", "-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
        XCTAssertTrue(any("page-0").waitForExistence(timeout: 10))
        sleep(2)
        let comment = marker("Comment on")
        XCTAssertTrue(comment.waitForExistence(timeout: 5))
        press(comment)
        let words = any("note-words")
        XCTAssertTrue(words.waitForExistence(timeout: 5))
        sleep(1)
        words.typeText(" Yes.")
        sleep(1)
        any("note-done").tap()
        sleep(2)
        // The title's sticky note, dragged.
        let from = marker("Note:").coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        from.press(forDuration: 0.6, thenDragTo: any("page-0").coordinate(withNormalizedOffset: CGVector(dx: 0.86, dy: 0.1)))
        sleep(2)
        toggleShowNotes()
        sleep(2)
        toggleShowNotes()
        sleep(2)
        openNotesTab()
        sleep(2)
        let search = app.textFields["Search notes"].firstMatch
        search.tap()
        search.typeText("Figure")
        sleep(2)
        app.buttons.matching(NSPredicate(format: "label CONTAINS %@ AND NOT (label BEGINSWITH %@)", "Figure 1", "Note:")).firstMatch.tap()
        sleep(3)
        any("note-done").tap()
        sleep(2)
        // Add note on a selection: a word of page 2, a highlight carrying the note.
        any("page-1").coordinate(withNormalizedOffset: CGVector(dx: 0.45, dy: 0.32)).press(forDuration: 1.0)
        let add = app.menuItems["Add note"].firstMatch
        XCTAssertTrue(add.waitForExistence(timeout: 5))
        sleep(1)
        add.tap()
        XCTAssertTrue(words.waitForExistence(timeout: 5))
        sleep(1)
        words.typeText("Key claim")
        sleep(1)
        any("note-done").tap()
        sleep(3)
    }
}
