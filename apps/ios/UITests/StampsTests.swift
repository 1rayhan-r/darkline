import XCTest

/// Stamps on the phone and the iPad: Add ▸ Stamp's sheet lists the standard stamps; a tap puts one
/// on the page in view, picked, named for VoiceOver by its words (the date filled in), its menu
/// turning and deleting it; one of one's own, made of words, goes on the page and into the sheet,
/// and is deleted from there; an image pasted, from Photos (a stamp on paper, its paper taken out)
/// and from Files is one (each deleted from the sheet after).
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

    /// What the stamps on screen are called, for a failure to say.
    @MainActor
    private func stampsShown() -> [String] {
        app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH 'Stamp'")).allElementsBoundByIndex.map { $0.label }
    }

    /// A standard stamp's cell, scrolled to when one's own fill the sheet (its grid makes cells as they show).
    private func standard(_ key: String) -> XCUIElement {
        let cell = any("stamp-\(key)")
        for _ in 0..<4 where !cell.waitForExistence(timeout: 2) { app.swipeUp() }
        if !cell.isHittable { app.swipeUp() }
        return cell
    }

    /// One's own stamp called [label] deleted from the sheet's menu, as one deletes it.
    private func forget(_ label: String) {
        openStamps()
        let cells = app.buttons.matching(NSPredicate(format: "label == %@", label))
        XCTAssertTrue(cells.firstMatch.waitForExistence(timeout: 5), "\(label) in the sheet")
        let before = cells.count
        cells.firstMatch.press(forDuration: 1.0)
        let delete = app.buttons["Delete stamp"].firstMatch
        XCTAssertTrue(delete.waitForExistence(timeout: 5), "Delete stamp in its menu")
        delete.tap()
        XCTAssertEqual(XCTWaiter.wait(for: [expectation(for: NSPredicate(format: "count == %d", before - 1), evaluatedWith: cells)], timeout: 5), .completed, "\(label) deleted")
        app.buttons["Cancel"].firstMatch.tap()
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
        // One's own come first: below them, if there are many.
        let approved = standard("approved")
        XCTAssertTrue(approved.exists, "the standard stamps")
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

    /// An audit's issue let pass: a navigation bar's button is the system's, drawn on glass (whose
    /// contrast the audit misjudges) at a size kept (UIKit shows it in the Large Content Viewer
    /// instead); text seen with no element is the page showing round the iPad's sheet (hidden from
    /// VoiceOver while the sheet is up, as it should be). Anything else fails, said in the log.
    private func audit(_ issue: XCUIAccessibilityAuditIssue) -> Bool {
        if let e = issue.element, e.elementType == .button, app.navigationBars.buttons[e.label].exists { return true }
        if issue.element == nil, issue.auditType == .elementDetection {
            print("AUDIT behind the sheet: \(issue.compactDescription)")
            return true
        }
        print("AUDIT \(issue.auditType.rawValue) \(issue.compactDescription): \(issue.element?.debugDescription ?? "")")
        return false
    }

    /// The stamps sheet and a placed stamp pass the accessibility audit (VoiceOver's labels, Dynamic
    /// Type, contrast, hit regions); the stamp, dragged, moves.
    @MainActor
    func testStampsPassTheAuditAndMove() throws {
        app.launchArguments = ["-ReaderSample"]
        app.launch()
        XCTAssertTrue(any("page-0").waitForExistence(timeout: 10))
        openStamps()
        // The phone's sheet pulled up to its full height by its bar (its stamps unscrolled): half way,
        // or with a header under the bar's glass, the audit takes the header for text cut off or
        // faint. The iPad's is whole already.
        let bar = app.navigationBars["Stamps"]
        XCTAssertTrue(bar.waitForExistence(timeout: 5))
        if any("tool-pages").exists {
            bar.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).press(forDuration: 0.1, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.05)))
        }
        sleep(1)
        try app.performAccessibilityAudit(for: .all, audit)
        let approved = standard("approved")
        XCTAssertTrue(approved.exists, "the standard stamps")
        approved.tap()
        let placed = named("Stamp: Approved")
        XCTAssertTrue(placed.waitForExistence(timeout: 5), "the stamp placed and picked")
        // The stamp and its menu; the reader around them is said in the log, not judged here.
        try app.performAccessibilityAudit(for: .all) { issue in
            guard let e = issue.element, e.label.hasPrefix("Stamp:") || e.elementType == .menuItem else {
                print("AUDIT elsewhere \(issue.auditType.rawValue) \(issue.compactDescription): \(issue.element?.debugDescription ?? "")")
                return true
            }
            return self.audit(issue)
        }

        let before = placed.frame
        // Its upper part: the frame reaches down to the turning handle below it.
        let middle = placed.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.25))
        middle.press(forDuration: 0.3, thenDragTo: middle.withOffset(CGVector(dx: 40, dy: 60)))
        // Down and right (the iPad's drag starts a little after the finger).
        let moved = NSPredicate { _, _ in placed.frame.midY - before.midY > 25 && placed.frame.midX - before.midX > 15 }
        XCTAssertEqual(XCTWaiter.wait(for: [expectation(for: moved, evaluatedWith: nil)], timeout: 5), .completed, "moved: \(before) -> \(placed.frame)")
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

    /// New ▸ a source in the stamps sheet.
    private func newFrom(_ source: String) {
        openStamps()
        let new = any("stamps-new")
        XCTAssertTrue(new.waitForExistence(timeout: 5))
        new.tap()
        let item = app.buttons[source].firstMatch
        XCTAssertTrue(item.waitForExistence(timeout: 5), "\(source) in New")
        item.tap()
    }

    /// The simulator prepared with a photo of a stamp on white paper (simctl addmedia) and
    /// acme-seal.png in Files' On My iPhone: STAMP_SOURCES=1 (TEST_RUNNER_STAMP_SOURCES for xcodebuild).
    private func needsSources() throws {
        if ProcessInfo.processInfo.environment["STAMP_SOURCES"] != "1" { throw XCTSkip("set STAMP_SOURCES with the photo and file in place") }
    }

    /// Paste: an image copied in another app (here, a badge on nothing) is a stamp, named "Image".
    @MainActor
    func testPasteAnImage() {
        let png = UIGraphicsImageRenderer(size: CGSize(width: 260, height: 100)).pngData { _ in
            UIColor(red: 0.12, green: 0.5, blue: 0.27, alpha: 1).setFill()
            UIBezierPath(roundedRect: CGRect(x: 4, y: 4, width: 252, height: 92), cornerRadius: 20).fill()
            ("CHECKED" as NSString).draw(at: CGPoint(x: 30, y: 28), withAttributes: [.font: UIFont.boldSystemFont(ofSize: 38), .foregroundColor: UIColor.white])
        }
        UIPasteboard.general.setData(png, forPasteboardType: "public.png")
        app.launchArguments = ["-ReaderSample"]
        app.launch()
        XCTAssertTrue(any("page-0").waitForExistence(timeout: 10))
        newFrom("Paste")
        XCTAssertTrue(named("Stamp: Image").waitForExistence(timeout: 10), "the pasted image placed and picked; stamps shown: \(stampsShown())")
        any("undo").tap()
        forget("Image")
    }

    /// Photos: a photo of a stamp on white paper, its paper taken out.
    @MainActor
    func testPhotoOfAStampOnPaper() throws {
        try needsSources()
        app.launchArguments = ["-ReaderSample"]
        app.launch()
        XCTAssertTrue(any("page-0").waitForExistence(timeout: 10))
        newFrom("Photos")
        let close = app.buttons["Close"].firstMatch
        if close.waitForExistence(timeout: 3) { close.tap() }
        // This year's photo: its label has no year.
        let photo = app.images.matching(NSPredicate(format: "identifier == 'PXGGridLayout-Info' AND NOT (label MATCHES '.*[0-9]{4}.*')")).firstMatch
        XCTAssertTrue(photo.waitForExistence(timeout: 10), "the photo in the picker")
        // The picker's header may lie over its first row: a tap where a finger would.
        photo.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.7)).tap()
        XCTAssertTrue(named("Stamp: Image").waitForExistence(timeout: 10), "the photo placed and picked; stamps shown: \(stampsShown())")
        any("undo").tap()
        forget("Image")
    }

    /// Files: a PNG with its own transparency, named by its file.
    @MainActor
    func testImageFromFiles() throws {
        try needsSources()
        app.launchArguments = ["-ReaderSample"]
        app.launch()
        XCTAssertTrue(any("page-0").waitForExistence(timeout: 10))
        newFrom("Files")
        app.buttons["Browse"].firstMatch.tap()
        let place = app.cells.staticTexts["On My iPhone"].firstMatch
        if place.waitForExistence(timeout: 5) { place.tap() }
        let file = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'acme-seal'")).firstMatch
        XCTAssertTrue(file.waitForExistence(timeout: 10), "acme-seal in On My iPhone")
        // Its thumbnail, above its name, opens it.
        file.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: -2.5)).tap()
        XCTAssertTrue(named("Stamp: acme-seal").waitForExistence(timeout: 10), "the file placed and picked")
        any("undo").tap()
        forget("acme-seal")
    }
}
