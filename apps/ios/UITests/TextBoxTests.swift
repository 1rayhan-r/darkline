import XCTest

/// Text boxes typed where they sit (TextBoxEditor), on the sample: the tool's tap puts a caret there
/// and the box is typed in place; text selected in it brings its bar, whose size it takes; a tap
/// elsewhere keeps it; picked and tapped again, it's typed in again. Screenshots kept for review.
final class TextBoxTests: XCTestCase {
    @MainActor
    func testTypedWhereItSits() {
        let app = XCUIApplication()
        app.launchArguments = ["-ReaderSample"]
        app.launch()
        let page = app.descendants(matching: .any)["page-0"]
        XCTAssertTrue(page.waitForExistence(timeout: 10))
        sleep(1)
        let textBox = app.buttons.matching(NSPredicate(format: "label == 'Text box'")).firstMatch
        if !textBox.exists {
            let add = app.buttons.matching(NSPredicate(format: "label == 'Add'")).firstMatch
            XCTAssertTrue(add.waitForExistence(timeout: 5))
            add.tap()
        }
        XCTAssertTrue(textBox.waitForExistence(timeout: 5))
        textBox.tap()
        let spot = page.coordinate(withNormalizedOffset: CGVector(dx: 0.25, dy: 0.32))
        spot.tap()
        sleep(1)
        app.typeText("Typed where it sits")
        sleep(1)
        shot(app, "1 typed in place")
        // Text in it selected (pressed at its start, dragged over a word): its bar.
        let from = spot.withOffset(CGVector(dx: 2, dy: 0))
        from.press(forDuration: 0.2, thenDragTo: from.withOffset(CGVector(dx: 45, dy: 0)))
        sleep(1)
        shot(app, "2 selected, its bar")
        let size = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Text size'")).firstMatch
        XCTAssertTrue(size.waitForExistence(timeout: 5), "the box's bar while text in it is selected")
        size.tap()
        let eighteen = app.buttons.matching(NSPredicate(format: "label == '18'")).firstMatch
        XCTAssertTrue(eighteen.waitForExistence(timeout: 5))
        eighteen.tap()
        sleep(1)
        shot(app, "3 its size from the bar")
        app.typeText("Set")
        sleep(1)
        // A tap elsewhere (above the keyboard) keeps it, picked.
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.18)).tap()
        sleep(3)
        shot(app, "4 kept")
        // Picked, then tapped again: typed in again, the caret where it's tapped.
        let box = spot.withOffset(CGVector(dx: 30, dy: 4))
        box.tap()
        sleep(1)
        shot(app, "5 picked")
        box.tap()
        sleep(1)
        app.typeText("!")
        sleep(1)
        shot(app, "6 typed in again")
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.18)).tap()
        sleep(3)
        shot(app, "7 kept again")
    }

    @MainActor
    private func shot(_ app: XCUIApplication, _ name: String) {
        let a = XCTAttachment(screenshot: app.screenshot())
        a.name = name
        a.lifetime = .keepAlways
        add(a)
    }
}
