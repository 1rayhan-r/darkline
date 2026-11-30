import XCTest

/// The critical path, once: a document opens, its first page is drawn, and the pages scroll.
final class SmokeTests: XCTestCase {
    @MainActor
    func testOpenAndScroll() {
        let app = XCUIApplication()
        app.launchArguments = ["-ReaderSample"]
        app.launch()
        let first = app.descendants(matching: .any)["page-0"]
        XCTAssertTrue(first.waitForExistence(timeout: 10))
        // The tools: the phone's bar under the pages, the iPad's group in the top bar.
        let tools = app.windows.firstMatch.horizontalSizeClass == .regular ? "tool-highlight" : "tool-pages"
        XCTAssertTrue(app.descendants(matching: .any)[tools].waitForExistence(timeout: 5), tools)
        for _ in 0..<3 { app.swipeUp() }
        XCTAssertTrue(app.descendants(matching: .any)["page-2"].waitForExistence(timeout: 5))
    }
}
