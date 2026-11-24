import Foundation
import XCTest

final class Observe: XCTestCase {
    private func require(_ condition: @autoclosure () -> Bool, _ code: String, _ message: String,
                         file: StaticString = #filePath, line: UInt = #line) throws {
        if !condition() {
            XCTFail("\(code): \(message)", file: file, line: line)
            throw NSError(domain: code, code: 1)
        }
    }

    @MainActor
    private func visible(_ element: XCUIElement, _ code: String, _ message: String) throws {
        try require(element.waitForExistence(timeout: 4) && !element.frame.isEmpty, code, message)
    }

    @MainActor
    private func press(_ app: XCUIApplication, _ title: String, _ code: String) throws {
        let button = app.buttons[title]
        try visible(button, code, "Missing \(title) button")
        let frame = button.frame
        let origin = app.frame.origin
        app.coordinate(withNormalizedOffset: .zero)
            .withOffset(CGVector(dx: frame.midX - origin.x, dy: frame.midY - origin.y)).tap()
    }

    private struct MissingCoverageState: Error {
        let label: String
    }

    @MainActor
    private func waitForCoverage(_ app: XCUIApplication, _ label: String) throws {
        let marker = app.staticTexts[label]
        guard (marker.exists || marker.waitForExistence(timeout: 4)) && !marker.frame.isEmpty else {
            throw MissingCoverageState(label: label)
        }
    }

    @MainActor
    func testStatusRevisionChanges() async throws {
        for profile in profiles where !profile.name.hasPrefix("inert-") {
            let start = Date()
            let app = XCUIApplication(bundleIdentifier: profile.identifier)
            let token = UUID().uuidString
            func phase(_ name: String) { NSLog("Exact status %@ phase %@", token, name) }
            app.launchArguments = ["--observe-status", token]
            if let seed = profile.seed { app.launchArguments += ["--applier-seed", seed] }
            phase("initial")
            app.launch()
            defer { app.terminate() }
            let first = app.staticTexts["First status"]
            let second = app.staticTexts["Second status"]
            try require(!first.exists && !second.exists, "status-initial", profile.name)
            phase("mount")
            try press(app, "Mount", "status-mount")
            try visible(first, "status-mount", profile.name)
            phase("unrelated")
            try press(app, "Unrelated", "status-unrelated")
            try visible(app.staticTexts["Unrelated changed"], "status-unrelated", profile.name)
            try visible(first, "status-unrelated", profile.name)
            phase("change")
            try press(app, "Change", "status-change")
            try visible(second, "status-change", profile.name)
            try require(!first.exists, "status-change", profile.name)
            phase("remove")
            try press(app, "Remove", "status-removal")
            try require(second.waitForNonExistence(timeout: 4), "status-removal", profile.name)
            phase("conceal")
            try press(app, "Conceal", "status-conceal")
            try visible(app.staticTexts["Concealed empty"], "status-conceal", profile.name)
            phase("hidden-mount")
            try press(app, "Mount", "status-hidden-mount")
            try visible(app.staticTexts["Concealed first"], "status-hidden-mount", profile.name)
            try require(!first.exists, "status-hidden-mount", "Mounted status escaped its hidden ancestor")
            phase("hidden-change")
            try press(app, "Change", "status-hidden-change")
            try visible(app.staticTexts["Concealed second"], "status-hidden-change", profile.name)
            try require(!second.exists, "status-hidden-change", "Changed status escaped its hidden ancestor")
            phase("reveal")
            try press(app, "Reveal", "status-reveal")
            try visible(second, "status-reveal", "The same status was absent after revealing its ancestor")
            print("STATUS \(profile.name) \(token) \(Int(Date().timeIntervalSince(start) * 1000)) ms")
        }
    }

    @MainActor
    func testAuthoredInert() throws {
        for profile in profiles where profile.name.hasPrefix("inert-") {
            let app = XCUIApplication(bundleIdentifier: profile.identifier)
            let token = UUID().uuidString
            func phase(_ name: String) { NSLog("Exact status %@ phase %@", token, name) }
            app.launchArguments = ["--observe-status", token]
            phase("initial")
            app.launch()
            defer { app.terminate() }
            let status = app.staticTexts["Inventory ready"], child = app.buttons["Count item"]
            let seeded = profile.name == "inert-uncover-seed"
            func exposure() -> String {
                [status.exists, child.exists, child.isHittable].map { $0 ? "1" : "0" }.joined()
            }
            try waitForCoverage(app, "Covered")
            let cold = exposure()
            phase("uncover")
            try press(app, "Uncover", "inert-uncover")
            do {
                try waitForCoverage(app, "Uncovered")
            } catch let error as MissingCoverageState where seeded && error.label == "Uncovered" {
                try waitForCoverage(app, "Covered")
                print("STATUS INERT uncover seed refused: the fixture stayed Covered")
                continue
            }
            try require(!seeded, "inert-uncover-seed", "The no-op Uncover reached the uncovered phase")
            try visible(status, "inert-status", "Uncovered status is missing")
            try visible(child, "inert-child", "Uncovered child is missing")
            try require(child.isHittable, "inert-hittable", "Uncovered child cannot be tapped")
            let frame = child.frame, origin = app.frame.origin
            let point = app.coordinate(withNormalizedOffset: .zero)
                .withOffset(CGVector(dx: frame.midX - origin.x, dy: frame.midY - origin.y))
            phase("cover")
            try press(app, "Cover", "inert-cover")
            try waitForCoverage(app, "Covered")
            let live = exposure()
            point.tap()
            let activated = app.staticTexts["Count: 1"].waitForExistence(timeout: 1)
            phase("uncover-again")
            try press(app, "Uncover", "inert-uncover-again")
            try waitForCoverage(app, "Uncovered")
            try visible(status, "inert-status", "Status did not return")
            try press(app, "Count item", "inert-child-press")
            try visible(app.staticTexts[activated ? "Count: 2" : "Count: 1"], "inert-child-count", profile.name)
            print("STATUS INERT \(profile.name) \(token) \(cold) \(live) \(activated)")
        }
    }

}
