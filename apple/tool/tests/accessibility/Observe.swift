import XCTest

final class Observe: XCTestCase {
    func hiddenRow(_ flavor: String, seed: Bool = false) {
        let subject = XCUIApplication(bundleIdentifier: "org.exact.skeleton.hidden-row-access.\(flavor)")
        if seed { subject.launchArguments = ["--applier-seed", "hidden-reachable"] }
        subject.launch()
        let hide = subject.buttons["Hide row"], show = subject.buttons["Show row"]
        let leaves = ["First leaf", "Second leaf"]
        func reachableLeaves() -> [String] {
            leaves.filter { subject.buttons.matching(NSPredicate(format: "label == %@", $0)).firstMatch.exists }
        }
        guard hide.waitForExistence(timeout: 5) else { return XCTFail("the fixture did not present") }
        XCTAssertEqual(reachableLeaves(), leaves, "before hiding the row")
        hide.tap()
        guard show.waitForExistence(timeout: 5) else { return XCTFail("the hide action did not commit") }
        XCTAssertEqual(reachableLeaves(), seed ? leaves : [], "after hiding the viewless row")
        show.tap()
        guard hide.waitForExistence(timeout: 5) else { return XCTFail("the show action did not commit") }
        XCTAssertEqual(reachableLeaves(), leaves, "after showing the row")
    }

    func testDevelopmentHiddenRow() { hiddenRow("development") }
    func testReleaseHiddenRow() { hiddenRow("release") }
    func testHiddenRowSeed() { hiddenRow("development", seed: true) }
}
