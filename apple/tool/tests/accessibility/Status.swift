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

    @MainActor
    func testStatusRevisionChanges() async throws {
        for profile in profiles {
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

}
