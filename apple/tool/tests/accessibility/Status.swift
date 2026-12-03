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
        try require((element.exists || element.waitForExistence(timeout: 4)) && !element.frame.isEmpty, code, message)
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
        for profile in profiles where profile.name.hasPrefix("status-") {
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

  /// Two statuses whose texts change in one revision. The upper one is mounted after the
  /// lower, so its id is the greater.
  @MainActor
  func testStatusOrder() throws {
    for profile in profiles where profile.name.hasPrefix("order-") {
      let app = XCUIApplication(bundleIdentifier: profile.identifier)
      let token = UUID().uuidString
      func phase(_ name: String) { NSLog("Exact status %@ phase %@", token, name) }
      app.launchArguments = ["--observe-status", token]
      phase("initial")
      app.launch()
      defer { app.terminate() }
      try visible(app.staticTexts["Lower first"], "order-initial", profile.name)
      phase("mount")
      try press(app, "Mount", "order-mount")
      try visible(app.staticTexts["Upper first"], "order-mount", profile.name)
      phase("change")
      try press(app, "Change", "order-change")
      try visible(app.staticTexts["Upper second"], "order-change", profile.name)
      try visible(app.staticTexts["Lower second"], "order-change", profile.name)
      print("STATUS ORDER \(profile.name) \(token)")
    }
  }

    @MainActor
    func testHeldAlertAction() throws {
        var control: CGVector?
        for profile in profiles where profile.name.hasPrefix("alert-") {
            let app = XCUIApplication(bundleIdentifier: profile.identifier)
            if let seed = profile.seed { app.launchArguments = ["--applier-seed", seed] }
            app.launch()
            defer { app.terminate() }
            let invoker = app.buttons["Open alert"]
            try visible(invoker, "alert-open", profile.name)
            invoker.tap()
            let title = app.staticTexts.matching(identifier: "Choose an item").firstMatch
            try visible(title, "alert-open", profile.name)
            let action = app.buttons.matching(identifier: "choose-item").firstMatch
            let exposed = action.exists
            let enabled = exposed && action.isEnabled
            let origin = app.frame.origin
            let frame = exposed ? action.frame : .zero
            let actionPoint = frame.isEmpty ? nil : CGVector(dx: frame.midX - origin.x, dy: frame.midY - origin.y)
            if profile.name == "alert-open-control" { control = try XCTUnwrap(actionPoint) }
            let point = app.coordinate(withNormalizedOffset: .zero).withOffset(try XCTUnwrap(actionPoint ?? control))
            point.tap()
            let dismissed = title.waitForNonExistence(timeout: 2)
            let chose = dismissed && app.staticTexts["Chose item"].waitForExistence(timeout: 2)
            print("STATUS ALERT \(profile.name) \(exposed) \(enabled) \(!dismissed) \(chose)")
        }
    }

    @MainActor
    func testClosedDialogStatus() throws {
        for profile in profiles where profile.name.hasPrefix("closed-status-") {
            let app = XCUIApplication(bundleIdentifier: profile.identifier)
            let token = UUID().uuidString
            app.launchArguments = ["--observe-status", token]
            if let seed = profile.seed { app.launchArguments += ["--applier-seed", seed] }
            NSLog("Exact status %@ phase initial", token)
            app.launch()
            defer { app.terminate() }
            try visible(app.staticTexts["Covered"], "closed-status-initial", profile.name)
            NSLog("Exact status %@ phase uncover", token)
            try press(app, "Uncover", "closed-status-uncover")
            try visible(app.staticTexts["Uncovered"], "closed-status-uncover", profile.name)
            print("STATUS CLOSED \(profile.name) \(token) \(app.staticTexts["Closed inventory ready"].exists)")
        }
    }

    @MainActor
    func testAuthoredInert() throws {
        let labels = [
            "Uncover": "uncover", "Cover": "cover", "Inventory ready": "status",
            "Count item": "child", "Covered": "held", "Uncovered": "open"
        ]
        let inert = profiles.filter { $0.name.hasPrefix("inert-") }
        var coldOffset: CGVector?
        for profile in inert.filter({ $0.name == "inert-cold-open" }) + inert.filter({ $0.name != "inert-cold-open" }) {
            let start = Date()
            let app = XCUIApplication(bundleIdentifier: profile.identifier)
            let token = UUID().uuidString
            func phase(_ name: String) { NSLog("Exact status %@ phase %@", token, name) }
            func order() -> String {
                // Automation also exposes the views behind the accessibility elements.
                var seen = Set<String>()
                return app.descendants(matching: .any).allElementsBoundByIndex
                    .compactMap { labels[$0.label] }.filter { seen.insert($0).inserted }
                    .joined(separator: ",")
            }
            app.launchArguments = ["--observe-status", token]
            if let seed = profile.seed { app.launchArguments += ["--applier-seed", seed] }
            phase("initial")
            app.launch()
            defer { app.terminate() }
            let child = app.buttons["Count item"]
            func offset() -> CGVector {
                let frame = child.frame, origin = app.frame.origin
                return CGVector(dx: frame.midX - origin.x, dy: frame.midY - origin.y)
            }
            if profile.name == "inert-cold-open" {
                try visible(app.staticTexts["Uncovered"], "inert-initial", profile.name)
                try visible(child, "inert-child", profile.name)
                coldOffset = offset()
                print("STATUS INERT \(profile.name) \(token) \(order()) - - - \(Int(Date().timeIntervalSince(start) * 1000))")
                continue
            }
            try visible(app.staticTexts["Covered"], "inert-initial", profile.name)
            let cold = order()
            phase("uncover")
            try press(app, "Uncover", "inert-uncover")
            if profile.name == "inert-uncover-seed" {
                try require(!app.staticTexts["Uncovered"].waitForExistence(timeout: 2), "inert-uncover-seed",
                            "The no-op Uncover reached the uncovered phase")
                try visible(app.staticTexts["Covered"], "inert-uncover-seed", profile.name)
                print("STATUS INERT uncover seed refused: the fixture stayed Covered")
                continue
            }
            try visible(app.staticTexts["Uncovered"], "inert-uncover", profile.name)
            let open = order()
            let position = child.exists && !child.frame.isEmpty ? offset() : try XCTUnwrap(coldOffset)
            let point = app.coordinate(withNormalizedOffset: .zero).withOffset(position)
            phase("cover")
            try press(app, "Cover", "inert-cover")
            try visible(app.staticTexts["Covered"], "inert-cover", profile.name)
            let held = order()
            point.tap()
            let activated = app.staticTexts["Count: 1"].waitForExistence(timeout: 1)
            phase("uncover-again")
            try press(app, "Uncover", "inert-uncover-again")
            try visible(app.staticTexts["Uncovered"], "inert-uncover-again", profile.name)
            let enabled = child.exists && child.isEnabled
            point.tap()
            let acted = app.staticTexts[activated ? "Count: 2" : "Count: 1"].waitForExistence(timeout: 2)
            phase("unrelated")
            try press(app, "Unrelated", "inert-unrelated")
            try visible(app.staticTexts["Edited"], "inert-unrelated", profile.name)
            let tap = "\(activated ? "acted" : "held"),\(acted && enabled ? "acted" : "blocked")"
            print("STATUS INERT \(profile.name) \(token) \(cold) \(open) \(held) \(tap) \(Int(Date().timeIntervalSince(start) * 1000))")
        }
    }
}
