import XCTest

final class EditInput: XCTestCase {
  private let releaseBundle = "NOTEBOOK_BUNDLE"
  private let countedBundle = "COUNTED_BUNDLE"

  private struct PresentedRows: Equatable {
    let identifiers: [String]
    let titles: [String]
  }

  func testAddFromNativeField() {
    continueAfterFailure = false
    let app = application(releaseBundle)
    app.launchArguments = ["--tree", "origin-edit.json", "--origin-edit"]
    app.launch()
    defer { app.terminate() }

    let draft = app.textFields["draft"]
    XCTAssertTrue(draft.waitForExistence(timeout: 10), "the new note field did not mount")
    // https://developer.apple.com/documentation/xctest/xcuielement/typetext(_:)
    draft.tap()
    draft.typeText("x")
    app.buttons["add"].tap()
    let row = app.descendants(matching: .any)["open-x"].firstMatch
    XCTAssertTrue(row.waitForExistence(timeout: 4), "the typed note did not appear after Add note")
    XCTAssertFalse(app.staticTexts["add-failed"].exists, "the author showed an add refusal")

    row.tap()
    let title = app.textFields["title"]
    XCTAssertTrue(title.waitForExistence(timeout: 4), "the row did not open its editor")
    XCTAssertEqual(title.value as? String, "x")
    title.tap()
    title.typeText(XCUIKeyboardKey.delete.rawValue + "saved")
    app.buttons["save"].tap()
    let saved = app.descendants(matching: .any)["open-saved"].firstMatch
    XCTAssertTrue(saved.waitForExistence(timeout: 4), "the list did not show the saved title")
    settle(app, "saving", failure: "save-failed")
    app.buttons["done"].tap()
    XCTAssertTrue(draft.waitForExistence(timeout: 4), "Done did not return to the list")
    app.terminate()
    app.launchArguments = ["--tree", "origin-edit-relaunch.json", "--origin-edit"]
    app.launch()
    XCTAssertTrue(saved.waitForExistence(timeout: 8), "the saved title did not survive relaunch")
    XCTAssertFalse(row.exists, "the saved row still shows the old title")
  }

  func testWaitedAdds() {
    continueAfterFailure = false
    let app = application(countedBundle)
    app.launchArguments = [
      "--tree", "origin-adds.json", "--origin-edit", "--origin-hold-first-add",
    ]
    app.launch()
    defer { app.terminate() }
    let draft = app.textFields["draft"]
    let add = app.buttons["add"]
    XCTAssertTrue(draft.waitForExistence(timeout: 10), "the counted draft did not mount")
    for index in 1...70 {
      if index <= 20 {
        draft.tap()
        draft.typeText("x")
      }
      add.tap()
      waitForValue(add, "\(index)/0/0/covered")
      XCTAssertFalse(app.staticTexts["add-failed"].exists, "Add \(index) showed a refusal")
      if index == 1 {
        let row = app.descendants(matching: .any)["open-x"].firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 4), "the first counted row did not appear")
      }
    }
    let list = app.descendants(matching: .any)["notes"].firstMatch
    XCTAssertTrue(list.exists, "the notes list did not mount for scrolling")
    let start = list.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.55))
    let end = list.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.10))
    start.press(forDuration: 0.08, thenDragTo: end)
  }

  func testTwentyVisibleAdds() {
    continueAfterFailure = false
    for group in 1...4 {
      let app = addOne(
        countedBundle, record: "origin-timing-\(group).json",
        arguments: ["--origin-sample", "\(group)"])
      defer { app.terminate() }
      settle(app, "adding", failure: "add-failed")
      XCTAssertTrue(row(app, "x").waitForExistence(timeout: 4))
      let draft = app.textFields["draft"]
      for size in 2...5 {
        draft.tap()
        draft.typeText("x")
        app.buttons["add"].tap()
        settle(app, "adding", failure: "add-failed", at: size)
        XCTAssertTrue(row(app, String(repeating: "x", count: size)).waitForExistence(timeout: 4))
      }
    }
  }

  func testDropsLastCharacter() {
    continueAfterFailure = false
    let app = addOne("DROP_LAST_BUNDLE", record: "origin-drop-last.json")
    defer { app.terminate() }
    settle(app, "adding", failure: "add-failed")
    XCTAssertTrue(
      row(app, "").waitForExistence(timeout: 4), "the shortened title was not committed")
    XCTAssertFalse(row(app, "x").exists, "the text seed kept the last character")
    print(
      "Edit check refused shortened text: the committed row did not contain the typed character")
  }

  func testStoreOnMain() {
    continueAfterFailure = false
    let app = addOne("STORE_ON_MAIN_BUNDLE", record: "origin-store-on-main.json")
    defer { app.terminate() }
    settle(app, "adding", failure: "add-failed")
    XCTAssertTrue(row(app, "x").waitForExistence(timeout: 4))
  }

  func testWithheldCoveringReads() {
    continueAfterFailure = false
    let app = addOne(
      "WITHHELD_COVERING_READS_BUNDLE", record: "origin-withheld-covering-reads.json",
      arguments: ["--origin-covering-read"])
    defer { app.terminate() }
    let add = app.buttons["add"]
    for index in 1...64 {
      waitForValue(add, "\(index)/0/", startsWith: true)
      XCTAssertFalse(app.staticTexts["add-failed"].exists, "Add \(index) showed a refusal")
      if index < 64 { add.tap() }
    }
    waitForValue(add, "64/0/64/uncovered")
    let draft = app.textFields["draft"]
    draft.tap()
    draft.typeText("z")
    let before = presentedRows(app)
    XCTAssertFalse(before.identifiers.isEmpty, "the check did not see any existing rows")
    XCTAssertEqual(before.titles, Array(repeating: "x", count: before.identifiers.count))
    add.tap()
    let refusal = app.staticTexts["add-failed"]
    XCTAssertTrue(refusal.waitForExistence(timeout: 4), "the sixty-fifth edit was not refused")
    XCTAssertEqual(
      refusal.label,
      "The note couldn't be added: 64 committed edits wait for a window to hold them: wait for it, then submit again"
    )
    XCTAssertEqual(presentedRows(app), before, "the refused edit changed presented rows")
    print(
      "Edit check refused the sixty-fifth Add with \(before.identifiers.count) presented rows unchanged"
    )
    sendToBackground(app)
    app.activate()
    waitForValue(add, "64/0/0/covered")
    add.tap()
    waitForValue(add, "65/0/0/covered")
    XCTAssertFalse(app.staticTexts["add-failed"].exists, "Add 65 showed another refusal")
    print("Edit check admitted the next Add after the covering reads returned")
  }

  func testUsesAnotherDirectory() {
    continueAfterFailure = false
    let app = addOne(
      "OTHER_DIRECTORY_BUNDLE", record: "origin-other-directory.json", text: "survivor")
    defer { app.terminate() }
    settle(app, "adding", failure: "add-failed")
    XCTAssertTrue(row(app, "survivor").waitForExistence(timeout: 4))
  }

  func testBackgroundDuringSave() {
    continueAfterFailure = false
    let release = addOne(releaseBundle, record: "origin-background-release.json")
    defer { release.terminate() }
    settle(release, "adding", failure: "add-failed")
    save(release, from: "x", to: "released")
    sendToBackground(release)
    release.activate()
    settle(release, "saving", failure: "save-failed")
    release.terminate()
    release.launch()
    XCTAssertTrue(row(release, "released").waitForExistence(timeout: 8))
    release.terminate()

    let counted = addOne(
      "BACKGROUND_BUNDLE", record: "origin-background-ack.json",
      arguments: ["--origin-background-ack"])
    defer { counted.terminate() }
    settle(counted, "adding", failure: "add-failed")
    save(counted, from: "x", to: "ack")
    XCTAssertTrue(counted.staticTexts["saving"].exists, "the counted save was not held")
    sendToBackground(counted)
    counted.activate()
    settle(counted, "saving", failure: "save-failed")
    waitForValue(counted.buttons["save"], "save recorded")
    counted.buttons["done"].tap()
    XCTAssertTrue(counted.textFields["draft"].waitForExistence(timeout: 4))
    waitForValue(counted.buttons["add"], "done recorded")
    counted.terminate()
    counted.launchArguments = [
      "--tree", "origin-background-abort.json", "--origin-edit", "--origin-background-abort",
    ]
    counted.launch()
    XCTAssertTrue(row(counted, "ack").waitForExistence(timeout: 8))
    save(counted, from: "ack", to: "never answered")
    XCTAssertTrue(counted.staticTexts["saving"].exists, "the interrupted save was not held")
    sendToBackground(counted)
    counted.terminate()
    counted.launchArguments = ["--tree", "origin-background-relaunch.json", "--origin-edit"]
    counted.launch()
    XCTAssertTrue(row(counted, "ack").waitForExistence(timeout: 8))
    XCTAssertFalse(row(counted, "never answered").exists)
  }

  private func sendToBackground(_ app: XCUIApplication) {
    // https://developer.apple.com/documentation/xctest/xcuidevice/press(_:)
    XCUIDevice.shared.press(.home)
    let background = XCTNSPredicateExpectation(
      predicate: NSPredicate { _, _ in
        let state = app.state
        return state == .runningBackground || state == .runningBackgroundSuspended
      }, object: nil)
    XCTAssertTrue(
      XCTWaiter.wait(for: [background], timeout: 5) == .completed,
      "Home did not background the app")
  }

  private func save(_ app: XCUIApplication, from previous: String, to replacement: String) {
    let opened = row(app, previous)
    XCTAssertTrue(opened.waitForExistence(timeout: 4))
    opened.tap()
    let title = app.textFields["title"]
    XCTAssertTrue(title.waitForExistence(timeout: 4))
    XCTAssertEqual(title.value as? String, previous)
    title.tap()
    title.typeText(
      String(repeating: XCUIKeyboardKey.delete.rawValue, count: previous.count) + replacement)
    app.buttons["save"].tap()
  }

  private func addOne(
    _ bundle: String, record: String, arguments: [String] = [], text: String = "x"
  ) -> XCUIApplication {
    let app = application(bundle)
    app.launchArguments = ["--tree", record, "--origin-edit"] + arguments
    app.launch()
    let draft = app.textFields["draft"]
    XCTAssertTrue(draft.waitForExistence(timeout: 10), "the new note field did not mount")
    draft.tap()
    draft.typeText(text)
    app.buttons["add"].tap()
    return app
  }

  private func application(_ bundle: String) -> XCUIApplication {
    let app = XCUIApplication(bundleIdentifier: bundle)
    addTeardownBlock { app.terminate() }
    return app
  }

  private func row(_ app: XCUIApplication, _ title: String) -> XCUIElement {
    app.descendants(matching: .any)["open-\(title)"].firstMatch
  }

  private func presentedRows(_ app: XCUIApplication) -> PresentedRows {
    func elements(_ prefix: String) -> [XCUIElement] {
      app.descendants(matching: .any).matching(
        NSPredicate(format: "identifier BEGINSWITH %@", prefix)
      ).allElementsBoundByIndex
    }
    // These fixture rows all start with the same title. The row and its button can be siblings.
    return PresentedRows(
      identifiers: elements("row-").map(\.identifier).sorted(),
      titles: elements("open-").map(\.label).sorted())
  }

  private func waitForValue(_ element: XCUIElement, _ value: String, startsWith: Bool = false) {
    let expected = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: startsWith ? "value BEGINSWITH %@" : "value == %@", value),
      object: element)
    XCTAssertTrue(
      XCTWaiter.wait(for: [expected], timeout: 8) == .completed,
      "expected \(value), saw \(String(describing: element.value))")
  }

  private func hasOutcome(_ app: XCUIApplication, _ pending: String) -> Bool {
    let element = app.staticTexts[pending]
    let cleared = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: "exists == false"),
      object: element)
    return XCTWaiter.wait(for: [cleared], timeout: 4) == .completed
  }

  private func settle(
    _ app: XCUIApplication, _ pending: String, failure: String, at index: Int = 1
  ) {
    XCTAssertTrue(hasOutcome(app, pending), "edit \(index) never got its outcome")
    XCTAssertFalse(app.staticTexts[failure].exists, "edit \(index) showed an author refusal")
  }
}
