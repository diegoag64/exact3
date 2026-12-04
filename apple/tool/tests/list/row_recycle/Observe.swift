import XCTest

final class ObserveRowRecycle: XCTestCase {
  private func runPress(_ bundleID: String, expectPass: Bool) {
    let app = XCUIApplication(bundleIdentifier: bundleID)
    app.launchArguments = ["--recycle-check", "press"]
    app.launch()
    defer { app.terminate() }

    let ready = app.staticTexts["ready"]
    XCTAssertTrue(ready.waitForExistence(timeout: 15), "\(bundleID): ready label missing")
    let readyPred = NSPredicate(format: "label == %@", "Ready for press")
    let expReady = XCTNSPredicateExpectation(predicate: readyPred, object: ready)
    XCTAssertEqual(
      XCTWaiter.wait(for: [expReady], timeout: 15), .completed,
      "\(bundleID): never reached Ready for press")

    let card = app.buttons["card-67"]
    XCTAssertTrue(card.waitForExistence(timeout: 10), "\(bundleID): card-67 missing")
    // Press and hold long enough for the app to detect tracking and scroll card-67's view to
    // an entering item, then lift so touch-up fires if tracking was not cancelled.
    let point = card.coordinate(withNormalizedOffset: CGVector(dx: 0.25, dy: 0.5))
    point.press(forDuration: 1.4)

    let donePred = NSPredicate(format: "label == %@", "Done")
    let expDone = XCTNSPredicateExpectation(predicate: donePred, object: ready)
    XCTAssertEqual(
      XCTWaiter.wait(for: [expDone], timeout: 15), .completed,
      "\(bundleID): press check did not finish")
    let picked = app.staticTexts["picked"].label
    if expectPass {
      XCTAssertEqual(
        picked, "Picked -1", "\(bundleID): cancelled press must not fire on recycled item")
    } else {
      // The app's report names the item the recycled control shows; the suite compares them.
      XCTAssertNotEqual(
        picked, "Picked -1", "\(bundleID): press seed must fire touch-up on the recycled item")
      XCTAssertNotEqual(
        picked, "Picked 66", "\(bundleID): press seed fired on the pressed item, not a recycled one"
      )
    }
  }

  private func runScroll(_ bundleID: String) {
    let app = XCUIApplication(bundleIdentifier: bundleID)
    app.launchArguments = ["--recycle-check", "scroll"]
    app.launch()
    defer { app.terminate() }

    let ready = app.staticTexts["ready"]
    XCTAssertTrue(ready.waitForExistence(timeout: 15), "\(bundleID): ready label missing")
    let readyPred = NSPredicate(format: "label == %@", "Ready for fling")
    let expReady = XCTNSPredicateExpectation(predicate: readyPred, object: ready)
    XCTAssertEqual(
      XCTWaiter.wait(for: [expReady], timeout: 15), .completed,
      "\(bundleID): never reached Ready for fling")

    let inner = app.descendants(matching: .any).matching(identifier: "inner-67").firstMatch
    XCTAssertTrue(inner.waitForExistence(timeout: 10), "\(bundleID): inner-67 missing")
    let start = inner.coordinate(withNormalizedOffset: CGVector(dx: 0.85, dy: 0.5))
    let end = start.withOffset(CGVector(dx: -260, dy: 0))
    start.press(forDuration: 0, thenDragTo: end, withVelocity: 4000, thenHoldForDuration: 0)

    let donePred = NSPredicate(format: "label == %@", "Done")
    let expDone = XCTNSPredicateExpectation(predicate: donePred, object: ready)
    XCTAssertEqual(
      XCTWaiter.wait(for: [expDone], timeout: 15), .completed,
      "\(bundleID): scroll check did not finish")
  }

  func testPressControlDevelopment() {
    runPress("org.exact.skeleton.row-recycle-press.development", expectPass: true)
  }

  func testPressSeedDevelopment() {
    runPress("org.exact.skeleton.row-recycle-press-seed.development", expectPass: false)
  }

  func testPressControlRelease() {
    runPress("org.exact.skeleton.row-recycle-press.release", expectPass: true)
  }

  func testPressSeedRelease() {
    runPress("org.exact.skeleton.row-recycle-press-seed.release", expectPass: false)
  }

  func testScrollControlDevelopment() {
    runScroll("org.exact.skeleton.row-recycle-scroll.development")
  }

  func testScrollSeedDevelopment() {
    runScroll("org.exact.skeleton.row-recycle-scroll-seed.development")
  }

  func testScrollControlRelease() {
    runScroll("org.exact.skeleton.row-recycle-scroll.release")
  }

  func testScrollSeedRelease() {
    runScroll("org.exact.skeleton.row-recycle-scroll-seed.release")
  }
}
