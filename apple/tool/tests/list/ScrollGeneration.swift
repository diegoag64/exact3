import XCTest

final class Observe: XCTestCase {
  private func scrollToEnd(_ flavor: String) {
    let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.list-dialog-scroll.\(flavor)")
    app.launch()
    defer { app.terminate() }
    XCTAssertTrue(app.staticTexts["Ends: 0"].waitForExistence(timeout: 5))
    let list = app.descendants(matching: .any).matching(identifier: "list").firstMatch
    guard list.waitForExistence(timeout: 5) else {
      XCTFail("The published list was not visible")
      return
    }
    let end = app.staticTexts["Ends: 1"]
    for _ in 0..<6 {
      if end.exists { break }
      list.swipeUp(velocity: .slow)
    }
    XCTAssertTrue(end.waitForExistence(timeout: 5), "The list's end action did not fire")
  }

  func testDevelopment() { scrollToEnd("development") }
  func testRelease() { scrollToEnd("release") }
}
