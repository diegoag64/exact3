import XCTest

final class Observe: XCTestCase {
  private func driveGestures(_ flavor: String) {
    let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.apple-gestures.\(flavor)")
    app.launch()
    defer { app.terminate() }

    XCTAssertTrue(
      app.staticTexts["Swipes: 0 (none) · Detent: 0px"].waitForExistence(timeout: 8),
      "Initial gesture status did not render (\(flavor))"
    )

    // 1. Swipe card right past 64pt knee -> commits swiperight action!
    let swipeCard = app.descendants(matching: .any).matching(identifier: "swipe-card").firstMatch
    XCTAssertTrue(swipeCard.waitForExistence(timeout: 5), "swipe-card missing (\(flavor))")
    let swipeStart = swipeCard.coordinate(withNormalizedOffset: CGVector(dx: 0.2, dy: 0.5))
    let swipeRightEnd = swipeCard.coordinate(withNormalizedOffset: CGVector(dx: 0.85, dy: 0.5))
    swipeStart.press(forDuration: 0.05, thenDragTo: swipeRightEnd)
    XCTAssertTrue(
      app.staticTexts["Swipes: 1 (right) · Detent: 0px"].waitForExistence(timeout: 5),
      "swiperight commit action did not update state (\(flavor))"
    )

    // 2. Drag detent sheet upward -> commits detentrelease(-220, velocity) and moves sheet up!
    let sheet = app.descendants(matching: .any).matching(identifier: "detent-sheet").firstMatch
    XCTAssertTrue(sheet.waitForExistence(timeout: 5), "detent-sheet missing (\(flavor))")
    let initialSheetMinY = sheet.frame.minY
    let sheetGrab = sheet.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.15))
    let sheetUpEnd = sheetGrab.withOffset(CGVector(dx: 0, dy: -260))
    sheetGrab.press(forDuration: 0.05, thenDragTo: sheetUpEnd)
    XCTAssertTrue(
      app.staticTexts["Detent: -220px"].waitForExistence(timeout: 5),
      "detentrelease commit action did not update detent to -220px (\(flavor))"
    )
    Thread.sleep(forTimeInterval: 0.6)
    let expandedMinY = sheet.frame.minY
    XCTAssertLessThan(
      expandedMinY,
      initialSheetMinY - 140,
      "Detent sheet did not stay translated upward (initial=\(initialSheetMinY), expanded=\(expandedMinY), \(flavor))"
    )

    // 3. Tap "Close Sheet" -> updates detent = 0 and springs sheet back down via Table::Gesture -> observeStyle!
    let closeBtn = app.buttons["Close Sheet"]
    XCTAssertTrue(closeBtn.waitForExistence(timeout: 5), "Close Sheet button missing (\(flavor))")
    closeBtn.tap()
    XCTAssertTrue(
      app.staticTexts["Detent: 0px"].waitForExistence(timeout: 5),
      "Close Sheet press did not reset detent state to 0px (\(flavor))"
    )
    Thread.sleep(forTimeInterval: 0.9)
    let closedMinY = sheet.frame.minY
    XCTAssertLessThan(
      abs(closedMinY - initialSheetMinY),
      16,
      "Two-way state sync did not spring sheet back to Peek (initial=\(initialSheetMinY), closed=\(closedMinY), \(flavor))"
    )
  }

  func testDevelopment() { driveGestures("development") }
  func testRelease() { driveGestures("release") }
}
