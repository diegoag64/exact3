import XCTest

final class Observe: XCTestCase {
    func testTypingBurst() {
        var findings = [String]()
        for flavor in ["development", "release"] {
            let app = XCUIApplication(bundleIdentifier: "org.exact.skeleton.phase-field-echo.\(flavor)")
            app.launch()
            let field = app.textFields["editor"]
            let clear = app.buttons["Clear"]
            guard field.waitForExistence(timeout: 5), clear.exists else {
                XCTFail("The \(flavor) editor and clear action must be visible")
                app.terminate()
                continue
            }
            let model = app.staticTexts["model"]
            var exact = 0
            for trial in 1...50 {
                if trial > 1 { clear.tap() }
                field.tap()
                field.typeText("jacket")
                let settled = model.wait(for: \.label, toEqual: "Model: jacket", timeout: 1)
                if settled && field.value as? String == "jacket" {
                    exact += 1
                } else {
                    findings.append("\(flavor) trial \(trial): editor \(String(describing: field.value)), \(model.label)")
                }
            }
            print("UIKIT FIELD BURST \(flavor) \(exact)/50")
            app.terminate()
        }
        XCTAssertEqual(findings, [])
    }
}
