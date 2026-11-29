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
        XCTAssertTrue(app.descendants(matching: .any)["page-indicator"].waitForExistence(timeout: 5))
        for _ in 0..<3 { app.swipeUp() }
        XCTAssertTrue(app.descendants(matching: .any)["page-2"].waitForExistence(timeout: 5))
    }
}
