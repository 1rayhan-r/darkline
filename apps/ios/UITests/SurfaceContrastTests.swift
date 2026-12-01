import UIKit
import XCTest

/// What sits over the pages stays legible over the page least like it: dark mode over a white page,
/// light mode over a dark one (reading mode's Dark theme). Each surface's words against its own
/// ground, measured in a screenshot: 4.5:1 for text, 3:1 for an icon (WCAG). A guard for one bug that
/// came back in several places: a surface's ground and its words taken from different sources.
final class SurfaceContrastTests: XCTestCase {
    private var failures: [String] = []

    @MainActor
    func testDarkOverWhitePage() {
        let app = open(["-appearance", "<integer>2</integer>"], reading: false)
        // The page under the bars: scrolled a little from its top.
        let s = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.6))
        s.press(forDuration: 0.05, thenDragTo: s.withOffset(CGVector(dx: 0, dy: -160)))
        sleep(1)
        bars(app)
        check(app, "tool bar", app.buttons.matching(identifier: "tool-pages").firstMatch, text: true, phoneOnly: true)
        // A text box's hint: in the iPad's bar, or in the phone's Add.
        check(app, "hint pill", app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'Tap where'")).firstMatch, text: true) {
            let textBox = app.buttons.matching(NSPredicate(format: "label == 'Text box'")).firstMatch
            if !textBox.exists {
                let add = app.buttons.matching(NSPredicate(format: "label == 'Add'")).firstMatch
                XCTAssertTrue(add.waitForExistence(timeout: 5))
                add.tap()
            }
            textBox.tap()
        }
        search(app)
        assertNoFailures()
    }

    @MainActor
    func testLightOverDarkPage() {
        let app = open(["-appearance", "<integer>1</integer>", "-reading-theme", "dark"], reading: true)
        // The app remembers reading mode: off again for the tests after.
        addTeardownBlock { @MainActor in self.setReading(app, false) }
        bars(app)
        search(app)
        assertNoFailures()
    }

    @MainActor
    private func open(_ args: [String], reading: Bool) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-ReaderSample"] + args
        app.launch()
        XCTAssertTrue(app.descendants(matching: .any)["page-0"].waitForExistence(timeout: 10))
        setReading(app, reading)
        return app
    }

    /// Reading mode as asked (the app remembers it per document; Aa shows while it's on): the phone's
    /// toggle in the bar, the iPad's in ⋯.
    @MainActor
    private func setReading(_ app: XCUIApplication, _ reading: Bool) {
        let more = app.buttons.matching(NSPredicate(format: "label == 'More'")).firstMatch
        XCTAssertTrue(more.waitForExistence(timeout: 5))
        sleep(1)
        if app.buttons["reading-options"].exists != reading {
            let toggle = app.buttons["reading-toggle"].firstMatch
            if toggle.exists { toggle.tap() } else {
                more.tap()
                app.buttons.matching(NSPredicate(format: "label == 'Reading mode'")).firstMatch.tap()
            }
            sleep(3)
        }
    }

    /// The top bar's title (a button where it has a menu: Rename…; by its name, the bar's) and its page line.
    @MainActor
    private func bars(_ app: XCUIApplication) {
        let bar = app.navigationBars.firstMatch
        let button = bar.buttons[bar.identifier]
        check(app, "title", button.exists ? button : bar.staticTexts[bar.identifier], text: true)
        check(app, "page line", bar.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'Page '")).firstMatch, text: true)
    }

    /// The search field with words in it, then the count under the pages.
    @MainActor
    private func search(_ app: XCUIApplication) {
        app.buttons["search"].firstMatch.tap()
        let field = app.textFields["search-field"].firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.typeText("fox")
        check(app, "search field", field, text: true)
        field.typeText("\n")
        let count = app.staticTexts["search-count"].firstMatch
        if count.waitForExistence(timeout: 10) { check(app, "search count", count, text: true) }
    }

    /// The element's words (or icon) against its ground: the ground the most common luminance in its
    /// frame, the words the pixel farthest from it. `show`: what brings up an element that's there only
    /// for a moment (a hint, 2.4 s), which a busy machine's accessibility snapshots can miss altogether:
    /// done again, up to three times, until it's seen.
    @MainActor
    private func check(_ app: XCUIApplication, _ name: String, _ element: XCUIElement, text: Bool, phoneOnly: Bool = false, show: (() -> Void)? = nil) {
        if phoneOnly && app.windows.firstMatch.horizontalSizeClass == .regular { return }
        // Its frame (a snapshot, which throws rather than fails when it's just gone), the screen, and it
        // still there after: the screen has it, not the page it was over.
        var seen: (frame: CGRect, screen: XCUIScreenshot)?
        for _ in 0..<(show == nil ? 1 : 3) where seen == nil {
            show?()
            // What's there for a moment looked for at once and again (waitForExistence first looks a second
            // in, after the tap's own wait for the app to settle: past a hint's 2.4 s on a busy machine).
            let there = show == nil ? element.waitForExistence(timeout: 5) : (0..<8).contains { _ in element.exists }
            guard there, let snapshot = try? element.snapshot() else { continue }
            let screen = XCUIScreen.main.screenshot()
            if element.exists { seen = (snapshot.frame, screen) }
        }
        guard let (frame, screen) = seen else { return failures.append("\(name): not found") }
        let attachment = XCTAttachment(screenshot: screen)
        attachment.name = name
        // Kept only when a check fails, or with KEEP_SHOTS=1 (TEST_RUNNER_KEEP_SHOTS) to look at them.
        if ProcessInfo.processInfo.environment["KEEP_SHOTS"] == "1" { attachment.lifetime = .keepAlways }
        add(attachment)
        let shot = screen.image
        guard let cg = shot.cgImage, let data = cg.dataProvider?.data, let bytes = CFDataGetBytePtr(data) else { return failures.append("\(name): no screenshot") }
        let scale = CGFloat(cg.width) / shot.size.width
        let f = frame.intersection(CGRect(origin: .zero, size: shot.size))
        let bpp = cg.bitsPerPixel / 8, row = cg.bytesPerRow
        var lums: [Double] = []
        var y = f.minY + 1
        while y < f.maxY - 1 {
            var x = f.minX + 1
            while x < f.maxX - 1 {
                let i = Int(y * scale) * row + Int(x * scale) * bpp
                lums.append(Self.luminance(bytes[i], bytes[i + 1], bytes[i + 2], bgra: cg.bitmapInfo.contains(.byteOrder32Little)))
                x += 1
            }
            y += 1
        }
        guard !lums.isEmpty else { return failures.append("\(name): empty frame") }
        let ground = lums.sorted()[lums.count / 2]
        let words = lums.max { abs($0 - ground) < abs($1 - ground) }!
        let ratio = (max(ground, words) + 0.05) / (min(ground, words) + 0.05)
        let needed = text ? 4.5 : 3
        print("CONTRAST \(name): \(String(format: "%.1f", ratio)):1")
        if ratio < needed {
            failures.append("\(name): \(String(format: "%.1f", ratio)):1, under \(needed):1")
        }
    }

    private static func luminance(_ a: UInt8, _ b: UInt8, _ c: UInt8, bgra: Bool) -> Double {
        func ch(_ v: UInt8) -> Double {
            let s = Double(v) / 255
            return s <= 0.03928 ? s / 12.92 : pow((s + 0.055) / 1.055, 2.4)
        }
        let (r, g, bl) = bgra ? (c, b, a) : (a, b, c)
        return 0.2126 * ch(r) + 0.7152 * ch(g) + 0.0722 * ch(bl)
    }

    private func assertNoFailures() {
        XCTAssertTrue(failures.isEmpty, failures.joined(separator: "; "))
    }
}
