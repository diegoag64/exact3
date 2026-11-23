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

    func hiddenRegions(_ flavor: String, seed: Bool = false) {
        let subject = XCUIApplication(bundleIdentifier: "org.exact.skeleton.hidden-region-access.\(flavor)")
        if seed { subject.launchArguments = ["--applier-seed", "hidden-reachable"] }
        subject.launch()
        defer { subject.terminate() }
        let hide = subject.buttons["Hide regions"], show = subject.buttons["Show regions"]
        let conditional = subject.buttons.matching(NSPredicate(format: "label == %@", "Conditional leaf"))
        let repeated = subject.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Repeated leaf "))
        for (step, button) in [show, hide, show].enumerated() {
            guard button.waitForExistence(timeout: 5) else { return XCTFail("the region state did not commit") }
            let visible = step == 1
            XCTAssertEqual(conditional.count, visible || seed ? 1 : 0, "conditional region at \(button.label)")
            XCTAssertEqual(repeated.count, visible || seed ? 2 : 0, "repeated region at \(button.label)")
            if step < 2 { button.tap() }
        }
    }

    func testDevelopmentHiddenRegions() { hiddenRegions("development") }
    func testReleaseHiddenRegions() { hiddenRegions("release") }
    func testHiddenRegionsSeed() { hiddenRegions("development", seed: true) }

    func hiddenPrompt(_ flavor: String, fixture: String = "hidden-prompt-access", seed: Bool = false) {
        let subject = XCUIApplication(bundleIdentifier: "org.exact.skeleton.\(fixture).\(flavor)")
        if seed { subject.launchArguments = ["--applier-seed", "prompt-loses-hidden"] }
        subject.launch()
        defer { subject.terminate() }
        let open = subject.buttons["Open prompt"]
        let alert = subject.alerts["Field visibility"]
        let cancel = alert.buttons["Cancel"]
        let field = alert.textFields["prompt-field"]
        guard open.waitForExistence(timeout: 5) else { return XCTFail("the prompt invoker is missing") }
        open.tap()
        guard cancel.waitForExistence(timeout: 5) else { return XCTFail("the hidden prompt did not open") }
        XCTAssertEqual(alert.textFields.count, seed ? 1 : 0, "adopted field retains its hidden state")
        cancel.tap()
        let reveal = subject.buttons["Reveal prompt field"]
        guard reveal.waitForExistence(timeout: 5) else { return XCTFail("the prompt did not close") }
        reveal.tap()
        open.tap()
        guard cancel.waitForExistence(timeout: 5) else { return XCTFail("the visible prompt did not open") }
        XCTAssertTrue(field.exists, "adopted field becomes accessible once revealed")
    }

    func testDevelopmentHiddenPrompt() { hiddenPrompt("development") }
    func testReleaseHiddenPrompt() { hiddenPrompt("release") }
    func testHiddenPromptSeed() { hiddenPrompt("development", seed: true) }

    func testDevelopmentSelfHiddenPrompt() { hiddenPrompt("development", fixture: "self-hidden-prompt-access") }
    func testReleaseSelfHiddenPrompt() { hiddenPrompt("release", fixture: "self-hidden-prompt-access") }
    func testSelfHiddenPromptSeed() { hiddenPrompt("development", fixture: "self-hidden-prompt-access", seed: true) }
}
