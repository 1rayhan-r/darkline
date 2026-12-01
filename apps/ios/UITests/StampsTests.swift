import XCTest

/// Stamps on the phone and the iPad: Add ▸ Stamp's sheet lists the standard stamps; a tap puts one
/// on the page in view, picked, named for VoiceOver by its words (the date filled in), its menu
/// turning and deleting it; one of one's own, made of words, goes on the page and into the sheet,
/// and is deleted from there.
final class StampsTests: XCTestCase {
    private var app: XCUIApplication!

    override func setUp() {
        continueAfterFailure = false
        app = XCUIApplication()
    }

    private func any(_ id: String) -> XCUIElement { app.descendants(matching: .any)[id] }

    private func named(_ prefix: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", prefix)).firstMatch
    }

    /// Add ▸ Stamp: the phone's Add under the pages, the iPad's toolbar (or its ⋯).
    private func openStamps() {
        let pages = any("tool-pages")
        if pages.exists {
            app.buttons["Add"].firstMatch.tap()
        } else if !app.buttons["Stamp"].firstMatch.exists {
            app.buttons["More"].firstMatch.tap()
        }
        let item = app.buttons["Stamp"].firstMatch
        XCTAssertTrue(item.waitForExistence(timeout: 5), "Stamp in Add")
        item.tap()
    }

    @MainActor
    func testPlaceAStandardStampTurnItAndDeleteIt() {
        app.launchArguments = ["-ReaderSample"]
        app.launch()
        XCTAssertTrue(any("page-0").waitForExistence(timeout: 10))
        openStamps()
        let approved = any("stamp-approved")
        XCTAssertTrue(approved.waitForExistence(timeout: 5), "the standard stamps")
        // One's own come first: below them, if there are many.
        if !approved.isHittable { app.swipeUp() }
        approved.tap()

        // Placed in the middle of the page, picked: named by its words, the date filled in.
        let placed = named("Stamp: Approved")
        XCTAssertTrue(placed.waitForExistence(timeout: 5), "the stamp placed and picked")
        XCTAssertTrue(placed.label.contains("20"), placed.label)

        // Turned a quarter from its menu (which comes back), then deleted from it.
        let turn = app.menuItems["Turn 90°"].firstMatch
        XCTAssertTrue(turn.waitForExistence(timeout: 5), "Turn 90° in the stamp's menu")
        turn.tap()
        let delete = app.menuItems["Delete"].firstMatch
        XCTAssertTrue(delete.waitForExistence(timeout: 5), "the menu again, with Delete")
        XCTAssertTrue(named("Stamp: Approved").exists)
        delete.tap()
        XCTAssertTrue(named("Stamp: Approved").waitForNonExistence(timeout: 5))
    }

    @MainActor
    func testMakeAStampOfWords() {
        app.launchArguments = ["-ReaderSample"]
        app.launch()
        XCTAssertTrue(any("page-0").waitForExistence(timeout: 10))
        openStamps()
        let new = any("stamps-new")
        XCTAssertTrue(new.waitForExistence(timeout: 5))
        new.tap()
        let text = app.buttons["Text"].firstMatch
        XCTAssertTrue(text.waitForExistence(timeout: 5))
        text.tap()
        let words = any("stamp-words")
        XCTAssertTrue(words.waitForExistence(timeout: 5))
        words.typeText("Paid")
        app.buttons["stamp-save"].firstMatch.tap()
        let placed = named("Stamp: Paid")
        XCTAssertTrue(placed.waitForExistence(timeout: 5), "the new stamp placed and picked")

        // It's in the sheet now, under one's own; deleted from its menu, it's gone.
        openStamps()
        let paid = app.buttons.matching(NSPredicate(format: "label == %@", "Paid"))
        let kept = paid.firstMatch
        XCTAssertTrue(kept.waitForExistence(timeout: 5), "kept in the sheet")
        let before = paid.count
        kept.press(forDuration: 1.0)
        let delete = app.buttons["Delete stamp"].firstMatch
        XCTAssertTrue(delete.waitForExistence(timeout: 5), "Delete stamp in its menu")
        delete.tap()
        XCTAssertTrue(NSPredicate(format: "count == %d", before - 1).evaluate(with: paid) || XCTWaiter.wait(for: [XCTNSPredicateExpectation(predicate: NSPredicate(format: "count == %d", before - 1), object: paid)], timeout: 5) == .completed, "one fewer")
    }
}
