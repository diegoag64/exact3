import XCTest

final class Observe: XCTestCase {
    func app(_ flavor: String, _ product: String = "dialog-access") -> XCUIApplication {
        XCUIApplication(bundleIdentifier: "org.exact.skeleton.\(product).\(flavor)")
    }

    func differences(_ app: XCUIApplication, opened: Bool) -> [String] {
        let sibling = app.staticTexts["Visible sibling"]
        let detail = app.staticTexts["Dialog content"]
        var failures: [String] = []
        if sibling.exists != !opened { failures.append("visible sibling reachability") }
        if detail.exists != opened { failures.append("dialog subtree reachability") }
        return failures
    }

    func walk(_ app: XCUIApplication) {
        app.launch()
        XCTAssertEqual(differences(app, opened: false), [], "at launch")
        let show = app.buttons["Open details"]
        guard show.exists else { return XCTFail("the closed dialog hides its invoker") }
        show.tap()
        let close = app.buttons["Close details"]
        guard close.waitForExistence(timeout: 5) else { return XCTFail("the opened dialog has no close action: \(app.debugDescription)") }
        XCTAssertEqual(differences(app, opened: true), [], "after presenting")
        close.tap()
        XCTAssertTrue(show.waitForExistence(timeout: 5), "the invoker returns on dismissal")
        XCTAssertEqual(differences(app, opened: false), [], "after dismissal")
    }

    func testDevelopmentDialog() { walk(app("development")) }
    func testReleaseDialog() { walk(app("release")) }
    func sheet(_ flavor: String, seed: String? = nil) {
        let subject = app(flavor, "sheet-access")
        subject.launchArguments = ["--dialog-access-witness", seed == nil ? "sheet" : "no-focus"]
        if let seed { subject.launchArguments += ["--applier-seed", seed] }
        walk(subject)
    }
    func testDevelopmentSheet() { sheet("development") }
    func testReleaseSheet() { sheet("release") }
    func testSheetFocusSeed() { sheet("development", seed: "skips-native-sheet-focus") }

    func nested(_ app: XCUIApplication, seed: Bool = false) {
        app.launchArguments = ["--dialog-access-witness", seed ? "nested-seed" : "nested"]
        if seed { app.launchArguments += ["--applier-seed", "unscoped-dialog-access"] }
        app.launch()
        let opener = app.buttons["Open outer"], outside = app.staticTexts["Visible sibling"]
        let outer = app.staticTexts["Outer content"], inner = app.staticTexts["Inner content"]
        XCTAssertTrue(opener.waitForExistence(timeout: 5))
        opener.tap()
        XCTAssertTrue(outer.waitForExistence(timeout: 5))
        XCTAssertFalse(outside.exists)
        app.buttons["Open inner"].tap()
        XCTAssertTrue(inner.waitForExistence(timeout: 5))
        if !seed { XCTAssertFalse(outer.exists, "the inner sheet covers the outer presenter") }
        app.buttons["Close inner"].tap()
        XCTAssertTrue(outer.waitForExistence(timeout: 5))
        XCTAssertFalse(inner.exists)
        app.buttons["Remove outer"].tap()
        XCTAssertTrue(outside.waitForExistence(timeout: 5), "a state change restores the background")
        XCTAssertFalse(opener.exists)
        XCTAssertFalse(outer.exists)
    }

    func testDevelopmentNestedSheet() { nested(app("development", "nested-sheet-access")) }
    func testReleaseNestedSheet() { nested(app("release", "nested-sheet-access")) }
    func testUnscopedNestedSeed() { nested(app("development", "nested-sheet-access"), seed: true) }

    func unrelated(_ flavor: String, seed: Bool = false) {
        let subject = app(flavor)
        subject.launchArguments = ["--dialog-access-witness", seed ? "unrelated-seed" : "unrelated"]
        if seed { subject.launchArguments += ["--applier-seed", "unscoped-dialog-access"] }
        subject.launch()
        XCTAssertTrue(subject.staticTexts["UIKit accessory"].waitForExistence(timeout: 5))
        XCTAssertEqual(subject.staticTexts["Visible sibling"].exists, !seed)
    }
    func testDevelopmentUnrelatedPresentation() { unrelated("development") }
    func testReleaseUnrelatedPresentation() { unrelated("release") }
    func testUnscopedUnrelatedSeed() { unrelated("development", seed: true) }

    func testClosedDialogSeed() {
        let subject = app("development")
        subject.launchArguments = ["--applier-seed", "closed-dialog-reachable"]
        subject.launch()
        XCTAssertEqual(differences(subject, opened: false), [
            "visible sibling reachability",
            "dialog subtree reachability",
        ])
    }
}
