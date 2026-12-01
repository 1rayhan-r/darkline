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

    /// A picked text box dragged: its text goes with its frame; let go, it stays where it went.
    @MainActor
    func testDragCarriesItsText() {
        let app = XCUIApplication()
        app.launchArguments = ["-ReaderSample"]
        app.launch()
        let page = app.descendants(matching: .any)["page-0"]
        XCTAssertTrue(page.waitForExistence(timeout: 10))
        sleep(1)
        tool(app)
        let spot = page.coordinate(withNormalizedOffset: CGVector(dx: 0.25, dy: 0.32))
        spot.tap()
        sleep(1)
        app.typeText("Moves with its frame")
        sleep(1)
        // Red, from its bar (the page's text is black): text in it selected first.
        let from = spot.withOffset(CGVector(dx: 2, dy: 0))
        from.press(forDuration: 0.2, thenDragTo: from.withOffset(CGVector(dx: 45, dy: 0)))
        let red = app.buttons.matching(NSPredicate(format: "label == 'Red'")).firstMatch
        XCTAssertTrue(red.waitForExistence(timeout: 5))
        red.tap()
        sleep(1)
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.18)).tap()
        sleep(3)
        shot(app, "drag 1 kept, picked")
        let box = spot.withOffset(CGVector(dx: 40, dy: 6))
        box.press(forDuration: 0.3, thenDragTo: box.withOffset(CGVector(dx: 60, dy: 180)), withVelocity: .slow, thenHoldForDuration: 0.5)
        sleep(3)
        shot(app, "drag 2 let go")
    }

    /// A Japanese composition (the simulator's Romaji keyboard): drawn in place, underlined; a tap
    /// inside the box puts it in.
    @MainActor
    func testJapaneseComposition() {
        let app = XCUIApplication()
        app.launchArguments = ["-ReaderSample", "-AppleKeyboards", "(\"ja_JP-Romaji@sw=QWERTY-Japanese;hw=Automatic\", \"en_US@sw=QWERTY;hw=Automatic\")"]
        app.launch()
        let page = app.descendants(matching: .any)["page-0"]
        XCTAssertTrue(page.waitForExistence(timeout: 10))
        sleep(1)
        tool(app)
        let spot = page.coordinate(withNormalizedOffset: CGVector(dx: 0.25, dy: 0.32))
        spot.tap()
        sleep(2)
        // The Japanese (Romaji) keyboard is the first (the run adds it to the simulator and passes
        // it at launch); its keys pressed: typeText puts text in past the input method.
        press(app, "nihongo")
        sleep(2)
        shot(app, "ime 1 composing")
        let input = app.textViews["Text box"]
        XCTAssertEqual(input.value as? String, "にほんご", "composed, not typed letter by letter")
        // A tap inside the box: the composition is put in.
        spot.withOffset(CGVector(dx: 4, dy: 0)).tap()
        sleep(2)
        shot(app, "ime 2 committed by a tap inside")
        XCTAssertEqual(input.value as? String, "にほんご")
        press(app, "desu")
        sleep(2)
        shot(app, "ime 3 composing again")
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.18)).tap()
        sleep(3)
        shot(app, "ime 4 kept")
    }

    /// A picked text box made narrower by its corner: its text wraps as it's dragged, its frame
    /// follows its lines; let go, it stays as it was drawn.
    @MainActor
    func testCornerResize() {
        let app = XCUIApplication()
        app.launchArguments = ["-ReaderSample"]
        app.launch()
        let page = app.descendants(matching: .any)["page-0"]
        XCTAssertTrue(page.waitForExistence(timeout: 10))
        sleep(1)
        tool(app)
        let spot = page.coordinate(withNormalizedOffset: CGVector(dx: 0.25, dy: 0.32))
        spot.tap()
        sleep(1)
        app.typeText("Wraps as its corner moves")
        sleep(1)
        let from = spot.withOffset(CGVector(dx: 2, dy: 0))
        from.press(forDuration: 0.2, thenDragTo: from.withOffset(CGVector(dx: 45, dy: 0)))
        let red = app.buttons.matching(NSPredicate(format: "label == 'Red'")).firstMatch
        XCTAssertTrue(red.waitForExistence(timeout: 5))
        red.tap()
        sleep(1)
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.18)).tap()
        sleep(3)
        shot(app, "corner 1 kept, picked")
        // The frame's bottom-right knob, from where its blue is on screen.
        guard let f = blue(app) else { return XCTFail("no frame on screen") }
        print("frame on screen: \(f)")
        let knob = app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: f.maxX - 6, dy: f.maxY - 6))
        knob.press(forDuration: 0.3, thenDragTo: knob.withOffset(CGVector(dx: -(f.width * 0.55), dy: 0)), withVelocity: .slow, thenHoldForDuration: 0.6)
        sleep(3)
        shot(app, "corner 2 let go")
    }

    /// Where the picked frame's blue is on screen (points), or nil.
    @MainActor
    private func blue(_ app: XCUIApplication) -> CGRect? {
        let image = app.screenshot().image
        guard let cg = image.cgImage, let data = cg.dataProvider?.data, let p = CFDataGetBytePtr(data) else { return nil }
        let bpr = cg.bytesPerRow, bpp = cg.bitsPerPixel / 8, w = cg.width, h = cg.height
        let bgra = cg.bitmapInfo.contains(.byteOrder32Little)
        var x0 = w, y0 = h, x1 = -1, y1 = -1
        for y in stride(from: 0, to: h, by: 2) {
            for x in stride(from: 0, to: w, by: 2) {
                let o = y * bpr + x * bpp
                let r = Int(p[o + (bgra ? 2 : 0)]), g = Int(p[o + 1]), b = Int(p[o + (bgra ? 0 : 2)])
                if b > 200, r < 110, g < 150, g > 60 {
                    x0 = min(x0, x); y0 = min(y0, y); x1 = max(x1, x); y1 = max(y1, y)
                }
            }
        }
        guard x1 > x0, y1 > y0 else { return nil }
        let s = image.scale
        return CGRect(x: CGFloat(x0) / s, y: CGFloat(y0) / s, width: CGFloat(x1 - x0) / s, height: CGFloat(y1 - y0) / s)
    }

    /// `letters` typed by pressing the keyboard's keys, as a person types.
    @MainActor
    private func press(_ app: XCUIApplication, _ letters: String) {
        for c in letters {
            let key = app.keyboards.keys[String(c)]
            XCTAssertTrue(key.waitForExistence(timeout: 3), "the key \(c)")
            key.tap()
        }
    }

    @MainActor
    private func tool(_ app: XCUIApplication) {
        let textBox = app.buttons.matching(NSPredicate(format: "label == 'Text box'")).firstMatch
        if !textBox.exists {
            let add = app.buttons.matching(NSPredicate(format: "label == 'Add'")).firstMatch
            XCTAssertTrue(add.waitForExistence(timeout: 5))
            add.tap()
        }
        XCTAssertTrue(textBox.waitForExistence(timeout: 5))
        textBox.tap()
    }

    @MainActor
    private func shot(_ app: XCUIApplication, _ name: String) {
        let a = XCTAttachment(screenshot: app.screenshot())
        a.name = name
        a.lifetime = .keepAlways
        add(a)
    }
}
