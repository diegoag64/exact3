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
        if cases.contains(where: { $0.keyboard != nil }) { installJapaneseKeyboards() }
        for flavor in ["release", "development"] {
            let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.native-controls.\(flavor)")
            app.launch()
            let next = app.buttons["Next case"]
            XCTAssertTrue(next.waitForExistence(timeout: 10), app.debugDescription)
            for (number, sequence) in cases.enumerated() {
                if number > 0 { next.tap() }
                try observe(sequence, in: app, flavor: flavor)
            }
            app.terminate()
        }
        for (id, seed) in [
            ("own-refused", "field-keeps-rejected"),
            ("ime-cancel-heard", "field-repeats-composition-end"),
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

    private func installJapaneseKeyboards() {
        let settings = XCUIApplication(bundleIdentifier: "com.apple.Preferences")
        settings.launch()
        for name in ["General", "Keyboard", "Keyboards"] {
            let item = settings.cells.containing(.staticText, identifier: name).firstMatch
            XCTAssertTrue(item.waitForExistence(timeout: 8), settings.debugDescription)
            item.tap()
            let general = settings.navigationBars["General"]
            if name == "General" && !general.waitForExistence(timeout: 3) {
                settings.navigationBars.firstMatch.buttons["BackButton"].tap()
                item.tap()
                XCTAssertTrue(general.waitForExistence(timeout: 3), settings.debugDescription)
            }
        }
        settings.cells["AddNewKeyboard"].tap()
        let search = settings.searchFields.firstMatch
        search.tap()
        search.typeText("Japanese")
        let japanese = settings.cells["Japanese"]
        XCTAssertTrue(japanese.waitForExistence(timeout: 5), settings.debugDescription)
        japanese.tap()
        if !settings.cells["Kana"].waitForExistence(timeout: 3) {
            japanese.tap()
        }
        for name in ["Kana", "Romaji"] {
            let layout = settings.cells[name]
            if !layout.isSelected { layout.tap() }
        }
        settings.buttons["Done"].tap()
        settings.terminate()
    }

    private func selectKeyboard(_ mode: String, in app: XCUIApplication, field: XCUIElement) {
        let board = app.keyboards.firstMatch
        for _ in 0..<5 {
            let current =
                board.keys["か"].exists
                ? "kana"
                : board.buttons["改行"].exists
                    ? "romaji"
                    : board.buttons["return"].exists
                        ? "english"
                        : ""
            if current == mode { return }
            field.typeKey(XCUIKeyboardKey.space, modifierFlags: .control)
        }
        XCTFail("UIKit did not offer the \(mode) keyboard")
    }

}
