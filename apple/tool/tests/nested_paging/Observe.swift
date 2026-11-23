import XCTest

final class NestedPaging: XCTestCase {
    func testDevelopmentDrag() { walk("nested", "development") }
    func testReleaseDrag() { walk("nested", "release") }
    func testDirectDevelopmentDrag() { walk("direct", "development") }
    func testDirectReleaseDrag() { walk("direct", "release") }
    func testColumnsDevelopmentDrag() { walk("columns", "development") }
    func testColumnsReleaseDrag() { walk("columns", "release") }
    func testPushDevelopmentDrag() { walk("push", "development") }
    func testPushReleaseDrag() { walk("push", "release") }
    func testTabDevelopmentDrag() { walk("tab", "development") }
    func testTabReleaseDrag() { walk("tab", "release") }
    func testResizeDevelopmentDrag() { walk("resize", "development") }
    func testResizeReleaseDrag() { walk("resize", "release") }

    private func walk(_ scenario: String, _ flavor: String) {
        continueAfterFailure = false
        let product = switch scenario {
        case "nested": "nested-paging"
        case "direct": "nested-paging-direct"
        default: "nested-paging-placements"
        }
        let cold = scenario == "push" || scenario == "tab" ? "/" : "/records"
        let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.\(product).\(flavor)")
        app.launchArguments = ["--url", "exact3://\(cold)", "--tree", "paging.json",
                               "--paging", "drag", "--placement", scenario]
        app.launch()
        defer { app.terminate() }
        XCTAssertTrue(app.staticTexts["Records: 2"].waitForExistence(timeout: 8))
        if scenario == "resize" {
            XCTAssertTrue(app.buttons["Tall summary"].waitForExistence(timeout: 5))
        }
        let from = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.89))
        let to = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.18))
        for count in 3...5 {
            let status = app.staticTexts["Records: \(count)"]
            for _ in 0..<5 {
                if status.exists { break }
                from.press(forDuration: 0.05, thenDragTo: to)
            }
            XCTAssertTrue(status.waitForExistence(timeout: 5), "page \(count - 1) did not append in \(flavor)")
        }
        for _ in 0..<4 { from.press(forDuration: 0.05, thenDragTo: to) }
        let last = app.staticTexts["Record E"]
        XCTAssertTrue(last.waitForExistence(timeout: 5))
        XCTAssertTrue(last.frame.intersects(app.frame), "the appended row is outside the presented list")
    }
}
