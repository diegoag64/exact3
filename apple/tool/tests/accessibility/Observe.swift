import XCTest

final class Observe: XCTestCase {
    func hiddenRows(_ flavor: String, seed: Bool = false) {
        let subject = XCUIApplication(bundleIdentifier: "org.exact.skeleton.hidden-row-access.\(flavor)")
        if seed { subject.launchArguments = ["--applier-seed", "hidden-reachable"] }
        subject.launch()
        defer { subject.terminate() }
        let hide = subject.buttons["Hide rows"], show = subject.buttons["Show rows"]
        let leaves = [
            ("Identified leaf", "identified-leaf"), ("Group leaf", "group-leaf"),
            ("Unnamed scroll leaf", "unnamed-scroll-leaf"), ("Root leaf", "root-leaf"),
            ("Explicitly visible leaf", "explicit-leaf"),
        ]
        func expectLeaves(concealed: Bool, step: String) {
            for (name, identifier) in leaves + [("Cold leaf", "cold-leaf")] {
                let reachable = seed || (identifier == "cold-leaf" ? concealed : !concealed)
                let button = subject.buttons.matching(NSPredicate(format: "label == %@", name)).firstMatch
                XCTAssertEqual(button.exists, reachable, "\(step): \(name)")
                XCTAssertEqual(subject.descendants(matching: .any)[identifier].firstMatch.exists, reachable,
                               "\(step): \(identifier)")
            }
            for (container, leaf) in [("leaf-scroll", "identified-leaf"), ("group-scroll", "group-leaf")] {
                let scroll = subject.descendants(matching: .any)[container].firstMatch
                XCTAssertTrue(scroll.exists, "\(step): \(container)")
                let nested = scroll.descendants(matching: .any)[leaf].firstMatch
                XCTAssertEqual(nested.exists, seed || !concealed, "\(step): \(leaf) in \(container)")
            }
        }
        guard hide.waitForExistence(timeout: 5) else { return XCTFail("the fixture did not present") }
        expectLeaves(concealed: false, step: "cold launch")
        for cycle in 1...2 {
            hide.tap()
            guard show.waitForExistence(timeout: 5) else { return XCTFail("the hide action did not commit") }
            expectLeaves(concealed: true, step: "hide \(cycle)")
            if cycle == 1 {
                show.tap()
                guard hide.waitForExistence(timeout: 5) else { return XCTFail("the show action did not commit") }
                expectLeaves(concealed: false, step: "show")
            }
        }
    }

    func testDevelopmentHiddenRows() { hiddenRows("development") }
    func testReleaseHiddenRows() { hiddenRows("release") }
    func testHiddenRowsSeed() { hiddenRows("development", seed: true) }
}
