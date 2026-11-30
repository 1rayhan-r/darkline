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
        let textBox = app.buttons.matching(NSPredicate(format: "label == 'Text box'")).firstMatch
        if !textBox.exists {
            let add = app.buttons.matching(NSPredicate(format: "label == 'Add'")).firstMatch
            XCTAssertTrue(add.waitForExistence(timeout: 5))
            add.tap()
        }
        textBox.tap()
        check(app, "hint pill", app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'Tap where'")).firstMatch, text: true)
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

    /// The top bar's title.
    @MainActor
    private func bars(_ app: XCUIApplication) {
        check(app, "title", app.navigationBars.staticTexts.firstMatch, text: true)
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
    /// frame, the words the pixel farthest from it.
    @MainActor
    private func check(_ app: XCUIApplication, _ name: String, _ element: XCUIElement, text: Bool, phoneOnly: Bool = false) {
        if phoneOnly && app.windows.firstMatch.horizontalSizeClass == .regular { return }
        guard element.waitForExistence(timeout: 5) else { return failures.append("\(name): not found") }
        // Its frame first: a hint goes on its own.
        let frame = element.frame
        let screen = XCUIScreen.main.screenshot()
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
