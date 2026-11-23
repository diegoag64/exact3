import UIKit
import XCTest

private struct ControlCase: Decodable {
    struct Step: Decodable {
        let kind: String
        let target: String?
        let value: String?
        let host: [String: String]
        let read: String
    }
    let id: String
    let controls: [String]
    let keyboard: String?
    let steps: [Step]
}

final class ControlSession: XCTestCase {
    func testControlSession() throws {
        let cases = try JSONDecoder().decode([ControlCase].self, from: XCTUnwrap(Data(base64Encoded: controlCases)))
        continueAfterFailure = false
        let layouts = Set(cases.compactMap(\.keyboard)).sorted()
        if !layouts.isEmpty { installJapaneseKeyboards() }
        for flavor in ["release", "development"] {
            let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.native-controls.\(flavor)")
            app.launch()
            let next = app.buttons["Next case"]
            XCTAssertTrue(next.waitForExistence(timeout: 10), app.debugDescription)
            let setup = app.textFields["Blur field"]
            setup.tap()
            for layout in layouts + ["english"] {
                selectKeyboard(layout, in: app, field: setup)
            }
            for (number, sequence) in cases.enumerated() {
                if number > 0 { next.tap() }
                try observe(sequence, in: app, flavor: flavor)
            }
            app.terminate()
        }
        for (id, seed) in [
            ("own-refused", "field-keeps-rejected"),
            ("ime-cancel-heard", "field-repeats-composition-end"),
            ("end-unread-text", "field-ignores-policy"),
        ] {
            let index = try XCTUnwrap(cases.firstIndex { $0.id == id })
            let seeded = XCUIApplication(bundleIdentifier: "org.exact.skeleton.native-controls.development")
            seeded.launchArguments = ["--applier-seed", seed]
            seeded.launch()
            let next = seeded.buttons["Next case"]
            XCTAssertTrue(next.waitForExistence(timeout: 10), seeded.debugDescription)
            for _ in 0..<index { next.tap() }
            if let keyboard = cases[index].keyboard {
                let setup = seeded.textFields["Blur field"]
                setup.tap()
                selectKeyboard(keyboard, in: seeded, field: setup)
            }
            try observe(cases[index], in: seeded, flavor: seed)
            seeded.terminate()
        }
    }

    func testNativeReaders() throws {
        continueAfterFailure = false
        for flavor in ["release", "development"] {
            let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.native-controls.\(flavor)")
            app.launch()
            defer { app.terminate() }
            let page = app.buttons["Native readers"]
            XCTAssertTrue(page.waitForExistence(timeout: 10), app.debugDescription)
            page.tap()
            let field = app.textFields["Keyboard field"]
            XCTAssertTrue(field.waitForExistence(timeout: 5))
            field.tap()
            field.typeKey(XCUIKeyboardKey.downArrow, modifierFlags: [])
            XCTAssertTrue(app.staticTexts["Key 1 ArrowDown|ArrowDown|false"].waitForExistence(timeout: 5))
            field.typeKey(XCUIKeyboardKey.upArrow, modifierFlags: [])
            XCTAssertTrue(app.staticTexts["Key 2 ArrowUp|ArrowUp|false"].waitForExistence(timeout: 5))
            app.buttons["Open prompt"].tap()
            let alert = app.alerts["Prompt"]
            let prompt = alert.textFields["Prompt field"]
            XCTAssertTrue(prompt.waitForExistence(timeout: 5))
            prompt.tap()
            prompt.typeKey(XCUIKeyboardKey.leftArrow, modifierFlags: [])
            prompt.typeKey(XCUIKeyboardKey.rightArrow, modifierFlags: [])
            alert.buttons["Done"].tap()
            XCTAssertTrue(app.staticTexts["Key 4 ArrowRight|ArrowRight|false"].waitForExistence(timeout: 5))
            if XCUIDevice.shared.supportsPointerInteraction {
                let anchor = app.staticTexts["Pointer anchor"]
                anchor.coordinate(withNormalizedOffset: CGVector(dx: 1, dy: 0.5))
                    .withOffset(CGVector(dx: 60, dy: 0)).hover()
                XCTAssertTrue(app.staticTexts["Hover 1 true"].waitForExistence(timeout: 5))
                app.buttons["Below hover"].hover()
                XCTAssertTrue(app.staticTexts["Hover 2 false"].waitForExistence(timeout: 5))
                print("CONTROL-READERS \(flavor) keyboard prompt hover")
            } else {
                print("CONTROL-READERS \(flavor) keyboard prompt; platform pointer awaited")
            }
        }
    }

    func testUnreadEditorPolicy() {
        continueAfterFailure = false
        for flavor in ["release", "development", "field-ignores-policy"] {
            let seeded = flavor == "field-ignores-policy"
            let publication = seeded ? "development" : flavor
            let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.native-controls.\(publication)")
            if seeded { app.launchArguments = ["--applier-seed", flavor] }
            app.launch()
            defer { app.terminate() }
            let page = app.buttons["Native readers"]
            XCTAssertTrue(page.waitForExistence(timeout: 10), app.debugDescription)
            page.tap()
            for (label, expected, seedValue) in [
                ("Unread literal", "Initial", "InitialX"),
                ("Unread unbound", "", "X"),
                ("Authored editable", "InitialX", "InitialX"),
            ] {
                let field = app.textFields[label]
                XCTAssertTrue(field.waitForExistence(timeout: 5))
                field.tap()
                field.typeText("X")
                XCTAssertEqual(field.value as? String ?? "", seeded ? seedValue : expected, "\(flavor) \(label)")
            }
        }
    }

    private func observe(_ sequence: ControlCase, in app: XCUIApplication, flavor: String) throws {
        var steps: [[String: Any]] = []
        var mark: String?
        for (index, step) in sequence.steps.enumerated() {
            let field = app.textFields["Field " + (step.target ?? "")]
            switch step.kind {
            case "activate": break
            case "focus": if field.isEnabled { field.tap() }
            case "blur": app.textFields["Blur field"].tap()
            case "type":
                if field.exists && field.isEnabled {
                    let value = try XCTUnwrap(step.value)
                    selectKeyboard("english", in: app, field: field)
                    field.typeKey("a", modifierFlags: .command)
                    if value.isEmpty {
                        field.typeKey(XCUIKeyboardKey.delete, modifierFlags: [])
                    } else if value.utf8.count == 1 {
                        field.typeKey(value, modifierFlags: [])
                    } else {
                        UIPasteboard.general.string = value
                        field.typeKey("v", modifierFlags: .command)
                    }
                }
            case "compose":
                let value = try XCTUnwrap(step.value)
                let mode = try XCTUnwrap(sequence.keyboard)
                if mark == nil { selectKeyboard(mode, in: app, field: field) }
                if mode == "romaji" {
                    field.typeKey(value == "k" ? "k" : "a", modifierFlags: [])
                } else {
                    app.keyboards.firstMatch.keys[value].tap()
                }
                XCTAssertTrue(app.staticTexts[value].exists, "the input method did not offer \(value)")
                mark = value
            case "commit":
                let candidate = app.staticTexts[try XCTUnwrap(mark)]
                candidate.tap()
                XCTAssertFalse(candidate.exists, "the input method still holds its marked text")
                mark = nil
            case "abandon":
                let candidate = app.staticTexts[try XCTUnwrap(mark)]
                app.keyboards.firstMatch.keys["delete"].tap()
                XCTAssertFalse(candidate.exists, "the input method still holds its marked text")
                mark = nil
            case "turn", "mount", "remove", "disable", "enable":
                app.buttons["Step \(index)"].tap()
            default:
                XCTFail("No UIKit driver for \(step.kind)")
            }
            let read = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", "Read")).firstMatch
            let actualRead = read.label
            var host: [String: String] = [:]
            for name in sequence.controls {
                let editor = app.textFields["Field " + name]
                if editor.exists { host[name] = editor.value as? String ?? "" }
            }
            steps.append([
                "kind": step.kind, "host": host, "app": actualRead,
                "expectedHost": step.host, "expectedApp": step.read,
                "agrees": actualRead == step.read && host == step.host,
            ])
        }
        let row: [String: Any] = ["flavor": flavor, "id": sequence.id, "steps": steps]
        let data = try JSONSerialization.data(withJSONObject: row, options: [.sortedKeys])
        print("CONTROL-CENSUS " + String(decoding: data, as: UTF8.self))
    }

    func testSettingsTitleCannotStandInForARow() {
        continueAfterFailure = false
        let settings = openSettings()
        defer { settings.terminate() }
        settingsRow("General", in: settings).tap()
        settingsRow("Keyboard", in: settings).tap()
        _ = settingsRow("Keyboards", in: settings)
        let bar = settings.navigationBars.firstMatch
        let title = bar.staticTexts.firstMatch
        let missing = title.exists ? title.label : "Missing keyboard row"
        let prefix = "Settings step \"\(missing)\" on iOS \(UIDevice.current.systemVersion)"
        let options = XCTExpectedFailure.Options()
        options.issueMatcher = { issue in
            let header = issue.compactDescription.split(separator: "\n").first ?? ""
            return header.contains(prefix)
                && (header.contains("title: Keyboard") || header.contains("back: General"))
        }
        XCTExpectFailure("Navigation without the row reports the step and current navigation.", options: options) {
            _ = settingsRow(missing, in: settings, scope: bar, timeout: 1)
        }
    }

    private func openSettings() -> XCUIApplication {
        let settings = XCUIApplication(bundleIdentifier: "com.apple.Preferences")
        settings.terminate()
        settings.launch()
        waitInSettings(settings.navigationBars["Settings"], step: "Settings root", in: settings)
        return settings
    }

    private func settingsRow(
        _ name: String, identifier: String? = nil, in settings: XCUIApplication,
        scope: XCUIElement? = nil, timeout: TimeInterval = 60
    ) -> XCUIElement {
        let labels = [name, name + "…", name + "..."]
        let types = [XCUIElement.ElementType.cell.rawValue, XCUIElement.ElementType.button.rawValue]
        let rows = (scope ?? settings).descendants(matching: .any).matching(NSPredicate(
            format: "elementType IN %@ AND identifier != %@", types, "BackButton"
        ))
        let named = rows.matching(NSPredicate(
            format: "label IN[c] %@ OR identifier == %@", labels, identifier ?? name
        )).firstMatch
        let containingLabel = rows.containing(NSPredicate(
            format: "elementType == %@ AND label IN[c] %@",
            NSNumber(value: XCUIElement.ElementType.staticText.rawValue), labels
        )).firstMatch
        var row: XCUIElement?
        let appears = XCTNSPredicateExpectation(predicate: NSPredicate { _, _ in
            row = [named, containingLabel].first { $0.exists }
            return row != nil
        }, object: nil)
        if XCTWaiter.wait(for: [appears], timeout: timeout) == .completed, let row {
            return row
        }
        failSettingsStep(name, in: settings)
        return named
    }

    private func waitInSettings(_ element: XCUIElement, step: String, in settings: XCUIApplication) {
        if !element.waitForExistence(timeout: 60) {
            failSettingsStep(step, in: settings)
        }
    }

    private func failSettingsStep(_ step: String, in settings: XCUIApplication) {
        let bar = settings.navigationBars.firstMatch
        var navigation = "unavailable"
        if bar.exists {
            let title = [bar.label, bar.identifier].first { !$0.isEmpty } ?? "unavailable"
            let back = bar.buttons["BackButton"].firstMatch
            navigation = "title: \(title), back: \(back.exists ? back.label : "unavailable")"
        }
        XCTFail("Settings step \"\(step)\" on iOS \(UIDevice.current.systemVersion), \(navigation)\n\(settings.debugDescription)")
    }

    private func installJapaneseKeyboards() {
        let settings = openSettings()
        defer { settings.terminate() }
        for name in ["General", "Keyboard", "Keyboards"] {
            settingsRow(name, in: settings).tap()
        }
        settingsRow("Add New Keyboard", identifier: "AddNewKeyboard", in: settings).tap()
        let search = settings.searchFields.firstMatch
        waitInSettings(search, step: "Search for Japanese", in: settings)
        search.tap()
        search.typeText("Japanese")
        settingsRow("Japanese", in: settings).tap()
        for name in ["Kana", "Romaji"] {
            let layout = settingsRow(name, in: settings)
            if !layout.isSelected { layout.tap() }
        }
        settingsRow("Done", in: settings).tap()
    }

    private func selectKeyboard(_ mode: String, in app: XCUIApplication, field: XCUIElement) {
        let board = app.keyboards.firstMatch
        for _ in 0..<5 {
            let current =
                board.keys["か"].exists
                ? "kana"
                : board.keys["ー"].exists || board.buttons["改行"].exists
                    ? "romaji"
                    : board.keys["q"].exists || board.keys["Q"].exists
                        ? "english"
                        : ""
            if current == mode { return }
            field.typeKey(XCUIKeyboardKey.space, modifierFlags: .control)
        }
        XCTFail("UIKit did not offer the \(mode) keyboard on iOS \(UIDevice.current.systemVersion). \(board.debugDescription)")
    }

}
