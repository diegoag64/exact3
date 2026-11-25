import Foundation
import XCTest

private struct Profile: Decodable {
    let name: String
    let identifier: String
    var resident: Bool { name.hasSuffix("development") }
    var seeded: Bool { name.hasPrefix("seed-") }
}

private struct Settings: Decodable {
    let profiles: [Profile]
    let awaited: [String: [String: String]]
}

private struct Patch: Codable, Equatable {
    struct Body: Codable, Equatable {
        let id: String
        let title: String
        let quantity: Int
    }
    let path: String
    let body: Body
}

private struct Requests: Decodable {
    struct StoredItem: Decodable, Equatable {
        let id: Int
        let title: String
        let quantity: Int
    }
    let reads: [String]
    let patches: [Patch]
    let items: [StoredItem]
    let failure: String?
    let inFlight: Int
    let quietMs: Double
}

private struct Finding: Error, CustomStringConvertible {
    let code: String
    let description: String
}

private func require(_ condition: @autoclosure () -> Bool, _ code: String, _ text: @autoclosure () -> String) throws {
    if !condition() { throw Finding(code: code, description: text()) }
}

final class Observe: XCTestCase {
    private func control<T: Decodable>(_ path: String, _ items: [URLQueryItem] = []) async throws -> T {
        var url = URLComponents(string: "http://127.0.0.1:43189/__forms/\(path)")!
        url.queryItems = items
        var request = URLRequest(url: url.url!)
        request.timeoutInterval = 8
        let (data, response) = try await URLSession.shared.data(for: request)
        try require((response as? HTTPURLResponse)?.statusCode == 200, "fixture", String(decoding: data, as: UTF8.self))
        return try JSONDecoder().decode(T.self, from: data)
    }

    private func requests() async throws -> Requests {
        let receipt: Requests = try await control("requests")
        try require(receipt.failure == nil, "resident-relay", receipt.failure ?? "")
        return receipt
    }

    @MainActor
    private func run(_ leg: String, _ body: (Profile) async throws -> Void) async throws {
        let settings: Settings = try await control("config")
        try require(!settings.profiles.isEmpty, "fixture", "No products available")
        for profile in settings.profiles where profile.name == "development" || profile.name == "release" {
            let awaited = settings.awaited[profile.name]?[leg]
            do {
                try await body(profile)
                if let awaited {
                    print("NAVIGATION FORMS \(profile.name) \(leg) failed awaited \(awaited) now passes")
                    XCTFail("\(profile.name) \(leg): remove awaited \(awaited)")
                } else {
                    print("NAVIGATION FORMS \(profile.name) \(leg) passed")
                }
            } catch {
                let code = (error as? Finding)?.code ?? "fixture"
                let status = (code == awaited) ? "awaited" : "failed"
                print("NAVIGATION FORMS \(profile.name) \(leg) \(status) \(code): \(error)")
                if status == "failed" { XCTFail("\(profile.name) \(leg): \(error)") }
            }
        }
    }

    @MainActor
    private func open(_ profile: Profile, _ route: String, failingSave: Bool = false, holdDetail: Bool = false,
                      seed: String? = nil, retained: Int? = nil) async throws -> XCUIApplication {
        var options = [URLQueryItem]()
        if failingSave { options.append(URLQueryItem(name: "fail", value: "yes")) }
        if holdDetail { options.append(URLQueryItem(name: "hold-detail", value: "yes")) }
        if let retained { options.append(URLQueryItem(name: "retained", value: String(retained))) }
        let _: Requests = try await control("reset", options)
        let app = XCUIApplication(bundleIdentifier: profile.identifier)
        if profile.resident {
            let socket = "/tmp/exact-forms-\(UUID().uuidString).sock"
            let witness = socket + ".witness"
            app.launchArguments = ["--host-socket", socket, "--host-witness", witness]
            if let seed { app.launchArguments += ["--applier-seed", seed] }
            if profile.name.hasPrefix("unselected-") {
                app.launchArguments += ["--dialog-command-witness", profile.name]
                if profile.name.contains("-seed-") {
                    app.launchArguments += ["--applier-seed", "runs-unselected-dialog-features"]
                }
            }
            addTeardownBlock {
                try? FileManager.default.removeItem(atPath: socket)
                try? FileManager.default.removeItem(atPath: witness)
            }
            app.launch()
            do {
                struct Opened: Decodable {
                    let opened: [String: String]?
                    let frameRefusal: String?
                }
                let answer: Opened = try await control("open", [
                    URLQueryItem(name: "socket", value: socket),
                    URLQueryItem(name: "route", value: route),
                ])
                if let refusal = answer.frameRefusal {
                    let code = refusal.contains("uikit does not present status") ? "status-role" : "open-frame"
                    throw Finding(code: code, description: refusal)
                }
                try require(answer.opened?["Ok"] == route, "open", "Resident did not open \(route)")
            } catch {
                app.terminate()
                throw error
            }
        } else {
            app.launchArguments = ["--url", "exact3://\(route)"]
            app.launch()
        }
        return app
    }

    @MainActor
    private func visible(_ element: XCUIElement, _ code: String, _ text: String) throws {
        try require(element.exists || element.waitForExistence(timeout: 4), code, text)
        let frame = element.frame
        try require(!frame.isEmpty, code, "\(text) (empty accessibility frame \(frame))")
    }

    @MainActor
    private func tap(_ element: XCUIElement, in app: XCUIApplication) throws {
        let frame = element.frame
        let screen = app.frame
        let center = CGPoint(x: frame.midX, y: frame.midY)
        try require(screen.contains(center), "touch-frame", "\(element.label) frame \(frame) is outside \(screen)")
        let origin = app.coordinate(withNormalizedOffset: .zero)
        origin.withOffset(CGVector(dx: center.x - screen.minX, dy: center.y - screen.minY)).tap()
    }

    @MainActor
    private func button(_ app: XCUIApplication, _ label: String) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label == %@", label)).firstMatch
    }

    @MainActor
    private func field(_ app: XCUIApplication, _ label: String) -> XCUIElement {
        app.textFields.matching(NSPredicate(format: "label == %@", label)).firstMatch
    }

    @MainActor
    private func value(_ element: XCUIElement, _ expected: String, _ code: String) throws {
        try require(element.exists || element.waitForExistence(timeout: 4), code, "Missing field for \(expected)")
        let predicate = expected.isEmpty ? NSPredicate(format: "value == '' OR value == nil")
            : NSPredicate(format: "value == %@", expected)
        if predicate.evaluate(with: element) { return }
        let witness = XCTNSPredicateExpectation(predicate: predicate, object: element)
        try require(XCTWaiter.wait(for: [witness], timeout: 4) == .completed, "\(code)-value",
                    "\(element.label): expected \(expected), found \(String(describing: element.value))")
    }

    @MainActor
    private func editor(_ profile: Profile, failingSave: Bool = false, capture: Bool = false,
                        seed: String? = nil, retained: Int? = nil) async throws -> XCUIApplication {
        let app = try await open(profile, "/", failingSave: failingSave, seed: seed, retained: retained)
        do {
            let item = button(app, "Pencils")
            try visible(item, "items-row", "Pencils button did not load")
            if let retained, retained > 2 {
                let last = app.buttons["item-\(retained)"]
                try require(last.waitForExistence(timeout: 4), "retained-rows", "The last of \(retained) rows did not reach the outside tree")
            }
            try tap(item, in: app)
            try values(app, "Pencils", "3")
            return app
        } catch {
            defer { app.terminate() }
            if capture { snapshot(app, profile, "EditorAttempt") }
            if let finding = error as? Finding, finding.code == "items-row" {
                let receipt = try await requests()
                throw Finding(code: finding.code, description: "\(finding) after reads \(receipt.reads)")
            }
            if let finding = error as? Finding, finding.code == "editor-title" {
                let receipt = try await requests()
                try require(receipt.reads == ["/api/items", "/api/items/1"], "editor-read",
                    "Missing editor after observed reads \(receipt.reads)")
            }
            throw error
        }
    }

    @MainActor
    private func values(_ app: XCUIApplication, _ title: String, _ quantity: String) throws {
        try value(field(app, "Title"), title, "editor-title")
        try value(field(app, "Quantity"), quantity, "editor-quantity")
    }

    @MainActor
    private func replace(_ app: XCUIApplication, _ label: String, _ replacement: String) throws {
        let editor = field(app, label)
        try visible(editor, "typing", "\(label) field is outside the hittable editor")
        let previous = (editor.value as? String) ?? ""
        try tap(editor, in: app)
        try require(app.keyboards.firstMatch.waitForExistence(timeout: 4), "software-keyboard", "\(label) did not open the software keyboard")
        editor.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: previous.count) + replacement)
        try value(editor, replacement, "typed-value")
    }

    @MainActor
    private func press(_ app: XCUIApplication, _ label: String, _ code: String) throws {
        let control = button(app, label)
        try visible(control, code, "\(label) button is outside the hittable screen")
        try tap(control, in: app)
    }

    @MainActor
    private func snapshot(_ app: XCUIApplication, _ profile: Profile, _ screen: String) {
        let elements = app.descendants(matching: .any).count
        let controls = app.buttons.count + app.textFields.count + app.switches.count + app.links.count
        print("NAVIGATION FORMS AX \(profile.name) \(screen) elements=\(elements) controls=\(controls)")
    }

    private func writes(_ count: Int, title: String, quantity: Int, reads: Int) async throws {
        let expected = Patch(path: "/api/items/1", body: .init(id: "1", title: title, quantity: quantity))
        let clock = ContinuousClock()
        let deadline = clock.now.advanced(by: .seconds(6))
        let quietMs = 350.0
        var receipt = try await requests()
        func settled() -> Bool { receipt.inFlight == 0 && receipt.quietMs >= quietMs }
        while (!settled() || receipt.patches.count < count || receipt.reads.count < reads) && clock.now < deadline {
            try await Task.sleep(for: .milliseconds(40))
            receipt = try await requests()
        }
        try require(settled(), "network-settle",
            "Expected \(quietMs) ms quiet, saw \(receipt.inFlight) in flight and \(receipt.quietMs) ms since activity")
        try require(receipt.patches.count == count, "patch-count", "Expected \(count) PATCH requests, saw \(receipt.patches.count)")
        try require(receipt.patches == Array(repeating: expected, count: count), "patch-body", "Unexpected PATCH bodies \(receipt.patches)")
        try require(receipt.reads.count >= reads, "refresh", "Expected \(reads) reads after settlement, saw \(receipt.reads)")
    }

    @MainActor
    private func tapNativeBack(_ app: XCUIApplication) throws {
        let back = app.navigationBars.buttons.firstMatch
        try visible(back, "native-back", "No native navigation-bar Back button")
        try require(back.isHittable, "native-back", "UIKit Back is covered")
        back.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.82)).tap()
    }

    @MainActor
    private func swipeNativeBack(_ app: XCUIApplication) {
        let edge = app.coordinate(withNormalizedOffset: CGVector(dx: 0.005, dy: 0.48))
        let far = app.coordinate(withNormalizedOffset: CGVector(dx: 0.85, dy: 0.48))
        edge.press(forDuration: 0.05, thenDragTo: far)
    }

    @MainActor
    private func discard(_ app: XCUIApplication, native: Bool, keep: Bool) async throws {
        try replace(app, "Title", "Draft")
        if native {
            try tapNativeBack(app)
        } else {
            try press(app, "Cancel", "cancel")
        }
        let previous = native ? button(app, "Pencils") : nil
        let presented = try await waitForPresentation(app, previous: previous)
        if !presented {
            try await writes(0, title: "Draft", quantity: 3, reads: 2)
            let title = field(app, "Title")
            try require(title.exists && !title.frame.isEmpty && title.value as? String == "Draft",
                "draft-lost", "Departure lost the displayed dirty Title before any discard choice")
            try visible(field(app, "Quantity"), "draft-lost", "Departure hid the editor before any discard choice")
            throw Finding(code: "discard-dialog", description: "No native discard dialog. The dirty editor remains and no PATCH was sent.")
        }
        let presentation = try chooseDiscard(app, keep: keep)
        print("NAVIGATION FORMS PRESENTATION \(native ? "j" : "i"): \(presentation)")
        if keep {
            try values(app, "Draft", "3")
        } else {
            try require(field(app, "Title").waitForNonExistence(timeout: 4),
                "discard-destination", "Discard left the editor on screen")
            try press(app, "Pencils", "discard-destination")
            try values(app, "Pencils", "3")
        }
        try await writes(0, title: "Pencils", quantity: 3, reads: 2)
        try require(app.alerts.count + app.sheets.count == 0, "discard-count", "A second dialog appeared after the choice")
        let stored = try await requests().items.first { $0.id == 1 }
        try require(stored == Requests.StoredItem(id: 1, title: "Pencils", quantity: 3),
            "discard-storage", "Expected stored Pencils and quantity 3 after the choice, saw \(String(describing: stored))")
    }

    @MainActor
    private func presentation(_ app: XCUIApplication) -> (element: XCUIElement, sheet: Bool)? {
        let sheet = app.sheets.firstMatch
        if sheet.exists { return (sheet, true) }
        let alert = app.alerts.firstMatch
        return alert.exists ? (alert, false) : nil
    }

    @MainActor
    private func waitForPresentation(_ app: XCUIApplication, previous: XCUIElement?) async throws -> Bool {
        let deadline = ContinuousClock.now.advanced(by: .seconds(4))
        while presentation(app) == nil && ContinuousClock.now < deadline {
            if let previous {
                try require(!previous.isHittable, "premature-pop",
                            "The previous visit became hittable before the discard sheet")
            }
            try await Task.sleep(for: .milliseconds(20))
        }
        return presentation(app) != nil
    }

    @MainActor
    private func chooseDiscard(_ app: XCUIApplication, keep: Bool, named name: String = "Discard changes?") throws -> String {
        guard let (presented, isSheet) = presentation(app) else {
            throw Finding(code: "discard-presentation", description: "UIKit showed no discard presentation")
        }
        try require(app.alerts.count + app.sheets.count == 1, "discard-count", "Expected one UIKit discard presentation")
        let title = presented.staticTexts[name]
        try visible(title, "discard-title", "UIKit did not expose the authored discard title")
        let choices = presented.buttons.allElementsBoundByIndex.filter(\.isHittable)
        let labels = Set(choices.map(\.label))
        let cancel = labels.first { $0 == "Keep editing" || $0 == "Cancel" }
        try require(labels.contains("Discard changes") && labels.count == (cancel == nil ? 1 : 2)
            && (isSheet || cancel == "Keep editing"), "discard-choice", "Unexpected discard buttons \(labels.sorted())")
        let requested = keep ? "Keep editing" : "Discard changes"
        if keep, cancel == nil {
            let top = CGPoint(x: app.frame.midX, y: app.frame.minY + app.frame.height * 0.20)
            let content = choices.reduce(title.frame) { $0.union($1.frame) }
            try require(!content.contains(top), "discard-choice", "The outside dismissal point is inside the sheet")
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.20)).tap()
        } else if let choice = choices.first(where: { $0.label == (keep ? cancel : requested) }) {
            try tap(choice, in: app)
        } else {
            throw Finding(code: "discard-choice", description: "UIKit did not expose \(requested)")
        }
        try require(presented.waitForNonExistence(timeout: 4), "discard-dismissal", "A UIKit dialog remained after the choice")
        let cancellation = cancel.map { "\($0) button" } ?? "outside dismissal"
        return isSheet ? "action sheet, \(cancellation)" : "alert"
    }

    @MainActor
    private func discardChoices(_ profile: Profile, native: Bool) async throws {
        for keep in [true, false] {
            let app = try await editor(profile)
            defer { app.terminate() }
            try await discard(app, native: native, keep: keep)
        }
    }

    @MainActor
    func testAColdList() async throws {
        try await run("a") { profile in
            let app = try await open(profile, "/")
            defer { app.terminate() }
            defer { snapshot(app, profile, "Items") }
            try visible(button(app, "Pencils"), "items-row", "Pencils button did not load")
            try visible(button(app, "Folders"), "items-row", "Folders button did not load")
            let receipt = try await requests()
            try require(receipt.reads == ["/api/items"], "items-read", "Unexpected read sequence \(receipt.reads)")
        }
    }

    @MainActor
    func testBTabsAndPreference() async throws {
        try await run("b") { profile in
            let app = try await open(profile, "/")
            defer { app.terminate() }
            try visible(button(app, "Pencils"), "items-row", "Items did not load before the tab switch")
            try press(app, "Settings", "settings-tab")
            let preference = button(app, "Show item counts")
            let pressed: Finding?
            do {
                try visible(preference, "settings-preference", "Preference button is missing")
                let wasPressed = preference.isSelected
                try tap(preference, in: app)
                let isPressed = preference.wait(for: \.isSelected, toEqual: true, timeout: 3)
                try require(!wasPressed && isPressed, "pressed-state", "Outside pressed state did not change from false to true")
                print("NAVIGATION FORMS PREFERENCE \(profile.name) \(wasPressed) → \(isPressed)")
                pressed = nil
            } catch let error as Finding { pressed = error }
            snapshot(app, profile, "Settings")
            try press(app, "Items", "items-tab")
            let item = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Pencils")).firstMatch
            try visible(item, "items-row", "Items did not return after Settings")
            if let pressed { throw pressed }
            try tap(item, in: app)
            do {
                try values(app, "Pencils", "3")
            } catch {
                let receipt = try await requests()
                try require(receipt.reads.contains("/api/items/1"), "editor-read",
                    "No item read after returning to Items and tapping Pencils")
                throw error
            }
            try replace(app, "Title", "Kept draft")
            try press(app, "Settings", "settings-tab")
            try visible(preference, "settings-preference", "Preference button is missing on the second visit")
            try require(preference.isSelected, "pressed-state", "Preference lost its pressed state")
            try press(app, "Items", "items-tab")
            try values(app, "Kept draft", "3")
        }
    }

    @MainActor
    func testCPushedEditor() async throws {
        try await run("c") { profile in
            let app = try await editor(profile, capture: true)
            defer { app.terminate() }
            snapshot(app, profile, "Editor")
            try visible(button(app, "Save"), "editor-save", "Save button is missing")
            try visible(button(app, "Cancel"), "cancel", "Cancel button is missing")
        }
    }

    @MainActor
    func testDKeyboardBurst() async throws {
        try await run("d") { profile in
            let app = try await editor(profile)
            defer { app.terminate() }
            try replace(app, "Title", "Markers and paper")
            try press(app, "Save", "editor-save")
            try await writes(1, title: "Markers and paper", quantity: 3, reads: 4)
        }
    }

    @MainActor
    func testEQuantityValidation() async throws {
        try await run("e") { profile in
            let app = try await editor(profile)
            defer { app.terminate() }
            try replace(app, "Quantity", "")
            let message = app.staticTexts["Enter a whole quantity of zero or more."]
            try require(message.waitForExistence(timeout: 4), "validation-text", "Quantity validation is missing")
            let save = button(app, "Save")
            try require(save.exists && !save.isEnabled, "validation-save", "Invalid quantity did not disable Save")
            try await writes(0, title: "Pencils", quantity: 3, reads: 2)
            try replace(app, "Quantity", "4")
            try require(save.wait(for: \.isEnabled, toEqual: true, timeout: 4), "validation-save", "Valid quantity did not enable Save")
            try require(message.waitForNonExistence(timeout: 4), "validation-text", "Quantity validation did not clear")
        }
    }

    @MainActor
    func testFReturnSubmitsOnce() async throws {
        try await run("f") { profile in
            for retained in [2, 16] {
                let app = try await editor(profile, retained: retained)
                defer { app.terminate() }
                let start = ContinuousClock.now
                try await submitQuantity(in: app)
                print("NAVIGATION FORMS RETURN \(profile.name) retained=\(retained) taps=2 invocations=2 writes=1 elapsed=\(start.duration(to: .now))")
            }
        }
    }

    @MainActor
    private func submitQuantity(in app: XCUIApplication) async throws {
        try replace(app, "Quantity", "4")
        let keyboard = app.keyboards.firstMatch
        let accessories = returnMatches(app.toolbars.buttons)
        let done = accessories.firstMatch
        try visible(done, "return-unreachable", "The submit action exposes no tappable frame")
        try require(app.toolbars.count == 1 && accessories.count == 1, "return-toolbar",
                    "Expected one accessory toolbar with one submit action on the numeric pad")
        let _: Requests = try await control("hold-detail")
        let _: Requests = try await control("hold-patch")
        done.tap()
        try await waitForHeldPatch()
        try checkSubmitInvocations(app, 1)
        try require(keyboard.exists, "return-dismissed", "Submitting dismissed the keyboard before the save settled")
        done.tap()
        try checkSubmitInvocations(app, 2)
        let receipt = try await requests()
        try require(receipt.patches.count == 1 && receipt.inFlight > 0, "patch-count",
                    "Expected one held PATCH after two taps, saw \(receipt.patches.count)")
        let _: Requests = try await control("release-patch")
        try visible(app.staticTexts["Loading item…"], "save-refresh", "The held refresh did not reach the editor")
        let _: Requests = try await control("release-detail")
        try await writes(1, title: "Pencils", quantity: 4, reads: 4)
        try values(app, "Pencils", "4")
        try checkSubmitInvocations(app, 2)
    }

    @MainActor
    private func checkSubmitInvocations(_ app: XCUIApplication, _ expected: Int) throws {
        let counter = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", "Submits: ")).firstMatch
        let label = "Submits: \(expected)"
        try require(counter.wait(for: \.label, toEqual: label, timeout: 4), "submit-invocations",
                    "Expected \(label), saw \(counter.exists ? counter.label : "no counter")")
    }

    @MainActor
    func testFDoubledSubmitDispatch() async throws {
        let settings: Settings = try await control("config")
        for profile in settings.profiles where profile.name == "development" {
            let app = try await editor(profile, seed: "field-repeats-submit")
            defer { app.terminate() }
            do {
                try await submitQuantity(in: app)
                XCTFail("The invocation check accepted two dispatches from one tap")
            } catch let error as Finding where error.code == "submit-invocations" {
                let receipt = try await requests()
                try require(receipt.patches.count == 1 && receipt.inFlight > 0, "dispatch-seed",
                            "The doubled dispatch should still have one held PATCH")
                try checkSubmitInvocations(app, 2)
                print("NAVIGATION FORMS SEED doubled dispatch refused: \(error)")
            }
        }
    }

    @MainActor
    private func returnMatches(_ query: XCUIElementQuery) -> XCUIElementQuery {
        let names = ["Done", "Return"]
        return query.matching(NSPredicate(format: "label IN[c] %@ OR identifier IN[c] %@", names, names))
    }

    @MainActor
    func testFFocusedAccessoryFollowsKeyboardTraits() async throws {
        let settings: Settings = try await control("config")
        for profile in settings.profiles where profile.seeded {
            let (removed, restored) = try await focusedAccessoryTransitions(profile)
            XCTAssertTrue(removed, "\(profile.name): the focused text keyboard kept the accessory")
            XCTAssertTrue(restored, "\(profile.name): the focused decimal pad did not regain the accessory")
            print("NAVIGATION FORMS TRAITS \(profile.name) removed=\(removed) restored=\(restored)")
            if profile.resident {
                let (removed, restored) = try await focusedAccessoryTransitions(profile, seed: "field-keeps-focused-accessory")
                try require(!removed && !restored, "traits-seed", "The stale accessory seed escaped a focused trait check")
                print("NAVIGATION FORMS SEED stale focused accessory refused: removed=\(removed) restored=\(restored)")
            }
        }
    }

    @MainActor
    private func focusedAccessoryTransitions(_ profile: Profile, seed: String? = nil) async throws -> (Bool, Bool) {
        let app = try await editor(profile, seed: seed)
        defer { app.terminate() }
        let quantity = field(app, "Quantity")
        try tap(quantity, in: app)
        let keyboard = app.keyboards.firstMatch
        let done = returnMatches(app.toolbars.buttons).firstMatch
        try visible(keyboard.keys["0"], "traits-pad", "Quantity starts on a decimal pad")
        try visible(done, "traits-accessory", "The decimal pad starts with an accessory")
        quantity.typeText("7")
        try value(quantity, "37", "traits-text-value")
        let native = returnMatches(keyboard.descendants(matching: .any)).firstMatch
        try visible(native, "traits-return", "The focused field did not switch to a text keyboard")
        let removed = done.waitForNonExistence(timeout: 4)
        try tap(field(app, "Title"), in: app)
        try tap(quantity, in: app)
        try visible(native, "traits-return", "Quantity did not refocus with a text keyboard")
        try require(!done.exists, "traits-accessory", "Refocusing the text keyboard installed an accessory")
        quantity.typeText(XCUIKeyboardKey.delete.rawValue)
        try value(quantity, "3", "traits-pad-value")
        try visible(keyboard.keys["0"], "traits-pad", "The focused field did not switch back to the decimal pad")
        return (removed, done.waitForExistence(timeout: 4))
    }

    @MainActor
    func testFSubmitAccessorySelection() async throws {
        let settings: Settings = try await control("config")
        for profile in settings.profiles where profile.seeded || profile.name.hasPrefix("without-submit-") {
            let label = profile.seeded ? "Title" : "Quantity"
            let seed = profile.seeded ? "field-accessory-on-text" : "field-accessory-without-submit"
            func check(_ injected: String?) async throws {
                let app = try await editor(profile, seed: injected)
                defer { app.terminate() }
                let editor = field(app, label)
                try visible(editor, "typing", "\(label) is missing")
                try tap(editor, in: app)
                let keyboard = app.keyboards.firstMatch
                try visible(keyboard, "software-keyboard", "\(label) has no keyboard")
                if profile.seeded {
                    let native = returnMatches(keyboard.descendants(matching: .any)).firstMatch
                    try visible(native, "keyboard-return", "Title has no Return key: \(keyboard.debugDescription)")
                } else {
                    try visible(keyboard.keys["0"], "keyboard-number", "Quantity has no number pad")
                }
                let toolbar = app.toolbars.firstMatch
                if injected != nil {
                    try visible(toolbar.buttons["Cancel"], "accessory-seed", "\(label) did not acquire the Cancel toolbar")
                }
                try require(!toolbar.exists, "unwanted-accessory", "\(label) displays an accessory toolbar")
            }
            try await check(nil)
            print("NAVIGATION FORMS ACCESSORY \(profile.name) \(label) has no toolbar")
            if profile.resident {
                do {
                    try await check(seed)
                    XCTFail("Accessory selection accepted \(seed)")
                } catch let error as Finding where error.code == "unwanted-accessory" {
                    print("NAVIGATION FORMS SEED \(seed) refused: \(error)")
                }
            }
        }
    }

    @MainActor
    func testFSubmitDispatchSeed() async throws {
        let settings: Settings = try await control("config")
        for profile in settings.profiles where profile.name == "development" || profile.seeded {
            let seed = profile.seeded ? nil : "field-drops-submit"
            let app = try await editor(profile, seed: seed)
            defer { app.terminate() }
            do {
                try await submitQuantity(in: app)
                XCTFail("The submit check accepted \(seed ?? "a duplicate PATCH")")
            } catch let error as Finding where error.code == (profile.seeded ? "patch-count" : "held-patch") {
                if profile.seeded {
                    let receipt = try await requests()
                    try require(receipt.patches.map(\.body.quantity) == [4, 0], "seed-body",
                                "Expected a settled duplicate from the submit, saw \(receipt.patches)")
                } else {
                    try await checkDroppedSubmitReceipt()
                }
                print("NAVIGATION FORMS SEED \(seed ?? profile.name) Return refused: \(error)")
            }
        }
    }

    private func checkDroppedSubmitReceipt() async throws {
        let receipt = try await requests()
        try require(receipt.patches.isEmpty, "dropped-submit-writes",
                    "Expected zero PATCH requests from the dropped submit, saw \(receipt.patches.count)")
    }

    private func waitForHeldPatch() async throws {
        let clock = ContinuousClock()
        let deadline = clock.now.advanced(by: .seconds(4))
        var receipt = try await requests()
        while receipt.patches.isEmpty && clock.now < deadline {
            try await Task.sleep(for: .milliseconds(40))
            receipt = try await requests()
        }
        try require(receipt.patches.count == 1 && receipt.inFlight > 0, "held-patch",
                    "Expected one held PATCH, saw \(receipt.patches.count) writes and \(receipt.inFlight) in flight")
    }

    @MainActor
    private func finishRefresh(_ app: XCUIApplication, title: String, quantity: String,
                               pressBackEarly: Bool = false) async throws {
        try visible(app.staticTexts["Loading item…"], "save-refresh", "The held refresh did not reach the editor")
        if pressBackEarly {
            try tapNativeBack(app)
            let shown = try await waitForPresentation(app, previous: nil)
            try require(shown, "discard-dialog", "Back during the held refresh did not ask before leaving")
        }
        let _: Requests = try await control("release-detail")
        if pressBackEarly {
            try await writes(1, title: title, quantity: Int(quantity)!, reads: 4)
            _ = try chooseDiscard(app, keep: true)
        }
        try values(app, title, quantity)
    }

    @MainActor
    private func saveAndBack(_ app: XCUIApplication, earlyBack: Bool = false) async throws {
        try replace(app, "Title", "Pens")
        let _: Requests = try await control("hold-detail")
        try press(app, "Save", "editor-save")
        try await finishRefresh(app, title: "Pens", quantity: "3", pressBackEarly: earlyBack)
        try await writes(1, title: "Pens", quantity: 3, reads: 4)
        if !earlyBack { try press(app, "Back", "authored-back") }
        try visible(button(app, "Pens"), "saved-list", "The list did not show the saved title after Back")
        try await writes(1, title: "Pens", quantity: 3, reads: 4)
    }

    @MainActor
    func testGSaveAndBack() async throws {
        try await run("g") { profile in
            let app = try await editor(profile)
            defer { app.terminate() }
            try await saveAndBack(app)
        }
    }

    @MainActor
    func testGReplyAndBackSeeds() async throws {
        let settings: Settings = try await control("config")
        for profile in settings.profiles where profile.seeded || ["development", "release"].contains(profile.name) {
            let app = try await editor(profile)
            defer { app.terminate() }
            do {
                try await saveAndBack(app, earlyBack: !profile.seeded)
                XCTFail("Save and Back accepted the seed for \(profile.name)")
            } catch let error as Finding where (profile.seeded && error.code == "patch-count") ||
                                                (!profile.seeded && error.code == "saved-list") {
                if profile.seeded {
                    let receipt = try await requests()
                    try require(receipt.patches.map(\.body.title) == ["Pens", "Duplicate"], "seed-body",
                        "Expected the original PATCH and its reply-triggered duplicate, saw \(receipt.patches)")
                }
                print("NAVIGATION FORMS SEED \(profile.name) \(error.code): \(error)")
            }
        }
    }

    @MainActor
    func testHFailedSaveAndRetry() async throws {
        try await run("h") { profile in
            let app = try await editor(profile, failingSave: true)
            defer { app.terminate() }
            try replace(app, "Title", "Pens")
            try press(app, "Save", "editor-save")
            let message = app.staticTexts["Could not save. Try again."]
            try require(message.waitForExistence(timeout: 4), "save-error", "Failed save did not announce its error")
            try await writes(1, title: "Pens", quantity: 3, reads: 2)
            try values(app, "Pens", "3")
            let _: Requests = try await control("hold-detail")
            try press(app, "Save", "retry")
            try require(message.waitForNonExistence(timeout: 4), "save-error", "Retry did not clear its error")
            try await finishRefresh(app, title: "Pens", quantity: "3")
            try await writes(2, title: "Pens", quantity: 3, reads: 4)
        }
    }

    @MainActor
    func testICancelConfirmsDiscard() async throws {
        try await run("i") { profile in
            try await discardChoices(profile, native: false)
        }
    }

    @MainActor
    func testJNativeBackConfirmsDiscard() async throws {
        try await run("j") { profile in
            try await discardChoices(profile, native: true)
        }
    }

    @MainActor
    func testJGuardedSwipeAndCleanBack() async throws {
        let settings: Settings = try await control("config")
        for profile in settings.profiles where ["development", "release"].contains(profile.name) {
            let app = try await editor(profile)
            defer { app.terminate() }
            try press(app, "Edit Folders", "second-visit")
            try values(app, "Folders", "5")
            try requireGuardedSwipe(app)
            try tapNativeBack(app)
            try values(app, "Pencils", "3")
            try require(!button(app, "Pencils").isHittable && !app.sheets.firstMatch.exists,
                        "guarded-clean-pop", "One clean Back must pop exactly one visit")
            try await writes(0, title: "Pencils", quantity: 3, reads: 3)
            print("NAVIGATION FORMS GUARDED BACK \(profile.name) swipe stayed and clean Back popped once")
        }
    }

    @MainActor
    private func requireGuardedSwipe(_ app: XCUIApplication) throws {
        swipeNativeBack(app)
        let title = field(app, "Title")
        try require(title.exists && title.value as? String == "Folders"
                    && !app.sheets.firstMatch.exists, "guarded-swipe", "The guarded edge swipe ran Back")
    }

    @MainActor
    func testJBackInterceptionSeeds() async throws {
        let settings: Settings = try await control("config")
        guard let profile = settings.profiles.first(where: { $0.name == "development" }) else { return }
        let swipe = try await editor(profile, seed: "allows-guarded-swipe")
        defer { swipe.terminate() }
        try press(swipe, "Edit Folders", "second-visit")
        try values(swipe, "Folders", "5")
        do {
            try requireGuardedSwipe(swipe)
            XCTFail("The guarded swipe check accepted a native pop")
        } catch let error as Finding where error.code == "guarded-swipe" {
            print("NAVIGATION FORMS SEED guarded swipe refused: \(error)")
        }
    }

    @MainActor
    func testJMountedGuardClears() async throws {
        let settings: Settings = try await control("config")
        for profile in settings.profiles where profile.name.hasPrefix("without-submit-") {
            for seed in profile.resident ? [nil, "keeps-back-action"] : [nil] {
                let app = try await editor(profile, seed: seed)
                defer { app.terminate() }
                try replace(app, "Title", "No guard")
                swipeNativeBack(app)
                let popped = field(app, "Title").waitForNonExistence(timeout: 4)
                if seed != nil {
                    try require(!popped, "stale-guard-seed", "The stale interception seed allowed the swipe")
                    try values(app, "No guard", "3")
                    print("NAVIGATION FORMS SEED stale Back interception refused")
                } else {
                    try require(popped, "stale-guard", "UIKit did not regain its swipe after the guard cleared")
                    try visible(button(app, "Pencils"), "unguarded-destination", "Back did not restore Items")
                    try await writes(0, title: "Pencils", quantity: 3, reads: 2)
                }
            }
        }
    }

    @MainActor
    func testJItemsResetsTheGuardedStack() async throws {
        let settings: Settings = try await control("config")
        for profile in settings.profiles where ["development", "release"].contains(profile.name) {
            for keep in [true, false] {
                let app = try await editor(profile)
                defer { app.terminate() }
                try replace(app, "Title", "Draft")
                try press(app, "Edit Folders", "second-visit")
                try values(app, "Folders", "5")
                try press(app, "Items", "items-reset")
                let shown = try await waitForPresentation(app, previous: nil)
                try require(shown, "discard-stack", "UIKit did not present the Items discard choices")
                _ = try chooseDiscard(app, keep: keep, named: "Discard changes in Items?")
                if keep {
                    try values(app, "Folders", "5")
                    try tapNativeBack(app)
                    try values(app, "Draft", "3")
                } else {
                    try require(field(app, "Title").waitForNonExistence(timeout: 4),
                                "discard-stack", "Discard did not reset the Items stack")
                    try press(app, "Pencils", "items-reset")
                    try values(app, "Pencils", "3")
                }
                try await writes(0, title: "Pencils", quantity: 3, reads: 3)
                let stored = try await requests().items.first { $0.id == 1 }
                try require(stored == Requests.StoredItem(id: 1, title: "Pencils", quantity: 3),
                            "discard-stack-storage", "Reset changed the stored item")
                print("NAVIGATION FORMS ITEMS RESET \(profile.name) \(keep ? "kept" : "discarded")")
            }
        }
    }

    @MainActor
    private func recordBack(_ tap: () throws -> Void) async throws -> [[Double]] {
        let started: Bool = try await control("record-back")
        try require(started, "recording", "The display recorder must start before the tap")
        do {
            try tap()
            try await Task.sleep(for: .milliseconds(450))
        } catch {
            let _: [[Double]]? = try? await control("read-back")
            throw error
        }
        return try await control("read-back")
    }

    private func popMotion(_ frames: [[Double]], covered: Bool = false) throws -> (milliseconds: Double, travel: Double) {
        try require(frames.first.map { covered ? $0[2] < 0.03 : $0[1] > 0.85 } == true,
                    "pop-start", "Expected the leaving visit before the tap")
        guard let mixed = frames.firstIndex(where: { $0[1] > 0.03 && $0[2] > 0.03 }),
              let finished = frames[mixed...].firstIndex(where: { $0[1] < 0.03 && $0[2] > 0.80 }),
              finished >= mixed + 2 else {
            throw Finding(code: "pop-animation", description: "The pop exposed no sliding transition")
        }
        let markers = frames[mixed...finished].map { $0[3] }.filter { $0 >= 0 }
        guard let first = markers.first, let last = markers.last, last - first >= 0.08 else {
            throw Finding(code: "pop-animation", description: "The underlying page did not move right under the leaving page")
        }
        return (frames[finished][0] - frames[mixed][0], last - first)
    }

    @MainActor
    func testCleanBackMatchesStockUIKitFrames() async throws {
        enum Departure: String {
            case stock
            case clean = "clean Back"
            case discard = "Discard"
        }
        let settings: Settings = try await control("config")
        let seeds = [
            "back-8-skips-guarded-pop-animation": ("skips-guarded-pop-animation", "pop-animation"),
            "pop-photo-seed": ("clears-departing-image", "pop-photo"),
            "pop-backing-seed": ("keeps-outgoing-backing", "pop-backing"),
        ]
        let controls = ["back-8-guard-control", "back-8-release", "frames-development", "frames-release"]
        for profile in settings.profiles where controls.contains(profile.name) || seeds[profile.name] != nil {
            do {
                let (seed, expected) = seeds[profile.name] ?? ("", "")
                let app = XCUIApplication(bundleIdentifier: profile.identifier)
                app.launchArguments = ["--applier-seed", seed]
                func pop(_ departure: Departure) async throws -> [[Double]] {
                    app.launch()
                    defer { app.terminate() }
                    try press(app, "Retain visits", "pop-setup")
                    try visible(app.staticTexts["Visit 7"], "pop-setup", "The top visit was not presented")
                    if departure != .discard {
                        try press(app, "Unrelated", "pop-setup")
                        try visible(app.staticTexts["Quiet 1"], "pop-setup", "The guard did not become clean")
                    }
                    if departure == .stock {
                        try press(app, "Clear guard", "pop-setup")
                        try visible(app.staticTexts["Guard cleared"], "pop-setup", "UIKit did not regain its Back action")
                    }
                    if departure == .discard {
                        try tapNativeBack(app)
                        let shown = try await waitForPresentation(app, previous: app.staticTexts["Visit 6"].firstMatch)
                        try require(shown, "guarded-sheet", "Dirty Back did not present its choices")
                        try visible(app.sheets.staticTexts["Stay on this visit?"], "guarded-sheet", "UIKit did not show the discard sheet")
                    }
                    let frames = try await recordBack {
                        if departure == .discard { try press(app, "Discard changes", "discard-choice") }
                        else { try tapNativeBack(app) }
                    }
                    try visible(app.staticTexts["Visit 6"], "pop-destination", "Back did not show the previous visit")
                    return frames
                }
                func photoWidth(_ frames: [[Double]]) throws -> Double {
                    let exposed = frames.filter { $0[1] > 0.32 && $0[2] > 0.08 }
                    try require(!exposed.isEmpty, "pop-photo", "No frames expose both the outgoing photo and destination")
                    return exposed.map { $0[4] }.min()!
                }
                app.launchArguments += ["--url", "exact3:///visit/6"]
                app.launch()
                let cold: Double
                do {
                    defer { app.terminate() }
                    try visible(app.staticTexts["Visit 6"], "pop-backing", "The cold destination did not mount")
                    let frames = try await recordBack {}
                    cold = frames.last![5]
                }
                app.launchArguments.removeLast(2)
                XCTAssertGreaterThan(cold, 0.85, "The cold destination does not show the authored backing")
                let stockFrames = try await pop(.stock)
                print("NAVIGATION FORMS POP START \(profile.name): \(stockFrames.first!)")
                let stock = try popMotion(stockFrames)
                let loaded = stockFrames.first![4], stockPhoto = try photoWidth(stockFrames)
                try require(loaded > 0.20 && stockPhoto > 0.16, "pop-photo",
                            "Stock Back did not expose the loaded photo: before \(loaded), sliding \(stockPhoto)")
                print("NAVIGATION FORMS STOCK POP \(profile.name): \(stock)")
                for departure in [Departure.clean, .discard] {
                    do {
                        let frames = try await pop(departure)
                        let guarded = try popMotion(frames, covered: departure == .discard)
                        let photo = try photoWidth(frames)
                        print("NAVIGATION FORMS POP PHOTO \(profile.name) \(departure.rawValue): stock before \(loaded), stock sliding \(stockPhoto), guarded sliding \(photo)")
                        let exposed = frames.filter { $0[1] > 0.10 && $0[2] > 0.18 }
                        let sliding = exposed.map { $0[5] }.min() ?? 0
                        let settled = frames.last![5]
                        print("NAVIGATION FORMS POP BACKING \(profile.name) \(departure.rawValue): cold \(cold), sliding \(sliding), settled \(settled)")
                        try require(photo >= stockPhoto - 0.08, "pop-photo", "The outgoing photo disappeared during \(departure.rawValue)")
                        try require(sliding > 0.8 && abs(settled - cold) < 0.10, "pop-backing",
                                    "The authored backing differs from the cold destination during or after the pop")
                        let tolerance = max(80, stock.milliseconds * 0.25)
                        try require(abs(guarded.milliseconds - stock.milliseconds) <= tolerance
                            && abs(guarded.travel - stock.travel) <= 0.10,
                            "pop-animation", "Guarded pop \(guarded) differs from stock pop \(stock)")
                        try require(seed.isEmpty, "escaped-seed", "\(seed) passed the outside comparison")
                        print("NAVIGATION FORMS POP FRAMES \(profile.name) \(departure.rawValue): stock \(stock), guarded \(guarded), tolerance \(tolerance) ms")
                    } catch let finding as Finding where finding.code == expected {
                        print("NAVIGATION FORMS SEED \(seed) \(departure.rawValue) refused: \(finding)")
                    } catch {
                        XCTFail("\(profile.name) \(departure.rawValue): \(error)")
                    }
                }
            } catch {
                XCTFail("\(profile.name): \(error)")
            }
        }
    }

    @MainActor
    func testDirtyBackStartsOutsideObservationBeforeTheTap() async throws {
        let settings: Settings = try await control("config")
        for profile in settings.profiles where ["back-8-guard-control", "back-8-release", "back-8-pops-before-back-guard"].contains(profile.name) {
            let seeded = profile.name.hasSuffix("pops-before-back-guard")
            let app = XCUIApplication(bundleIdentifier: profile.identifier)
            app.launchArguments = ["--applier-seed", seeded ? "pops-before-back-guard" : ""]
            app.launch()
            defer { app.terminate() }
            try press(app, "Retain visits", "pop-setup")
            try visible(app.staticTexts["Visit 7"], "pop-setup", "The dirty visit was not presented")
            let frames = try await recordBack { try tapNativeBack(app) }
            try require(frames.first.map { $0[1] > 0.85 } == true, "pop-start", "No red source frame before the dirty Back")
            let exposed = frames.filter { $0[2] > 0.10 }.count
            if seeded {
                try require(exposed > 0, "escaped-seed", "Premature native pop exposed no frame of the previous visit")
                print("NAVIGATION FORMS SEED premature pop refused at \(exposed) frames")
            } else {
                try require(exposed == 0, "premature-pop", "Dirty Back exposed \(exposed) frames of the previous visit")
                let shown = try await waitForPresentation(app, previous: nil)
                try require(shown, "guarded-sheet", "Dirty Back did not present its choices")
                print("NAVIGATION FORMS DIRTY FRAMES \(profile.name): \(frames.count) frames, none of the previous visit")
            }
        }
    }

    @MainActor
    func testBackOnARetainedVisitUsesItsNewOutlet() async throws {
        let settings: Settings = try await control("config")
        for profile in settings.profiles where ["development", "release"].contains(profile.name) {
            let app = try await editor(profile)
            defer { app.terminate() }
            try replace(app, "Title", "Retained draft")
            try press(app, "Settings", "replace-outlet")
            try visible(button(app, "Show item counts"), "replace-outlet", "Settings did not replace the Items outlet")
            try press(app, "Items", "replace-outlet")
            try values(app, "Retained draft", "3")
            try tapNativeBack(app)
            let shown = try await waitForPresentation(app, previous: button(app, "Pencils"))
            try require(shown, "replaced-outlet-back", "Back did not reach the retained visit's guard")
            _ = try chooseDiscard(app, keep: true)
            try values(app, "Retained draft", "3")
            print("NAVIGATION FORMS REPLACED OUTLET \(profile.name) the retained Back action ran")
        }
    }

    @MainActor
    func testGuardedVisitMovesBetweenOutlets() async throws {
        let settings: Settings = try await control("config")
        for profile in settings.profiles where profile.name.hasPrefix("moved-") {
            let app = XCUIApplication(bundleIdentifier: profile.identifier)
            app.launchArguments = ["--dialog-command-witness", profile.name]
            if profile.name == "moved-seed" { app.launchArguments += ["--applier-seed", "stages-retained-pop"] }
            app.launch()
            defer { app.terminate() }
            do {
                try press(app, "Show visit", "move-visit")
                let moving = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH %@", "Moving visit ")).firstMatch
                try visible(moving, "move-visit", "The guarded visit did not appear in the first outlet")
                let visit = String(moving.label.dropFirst("Moving visit ".count))
                try require(UInt64(visit) != nil, "move-visit", "The detail must expose its visit identity")
                try press(app, "Move visit", "move-visit")
                let moved = app.staticTexts["Moved visit " + visit]
                let root = app.staticTexts["First outlet root"]
                try visible(root, "move-visit", "The first outlet did not settle on its root")
                try visible(moved, "move-visit", "The same visit did not appear in the second outlet")
                try press(app, "Check visit", "move-visit")
                try visible(app.staticTexts["Visit settled"], "move-visit", "The moved visit did not handle input")
                print("NAVIGATION FORMS MOVED VISIT \(profile.name): visit \(visit) responds from the second outlet")
            } catch let finding as Finding where profile.name == "moved-seed" && finding.code == "move-visit"
                && finding.description == "The first outlet did not settle on its root" {
                print("NAVIGATION FORMS SEED stages-retained-pop refused: \(finding)")
            } catch {
                XCTFail("\(profile.name): \(error)")
            }
        }
    }

    @MainActor
    func testCompletedBackIsDeliveredOnce() async throws {
        let settings: Settings = try await control("config")
        for profile in settings.profiles where ["back-8-guard-control", "back-8-replays-completed-back"].contains(profile.name) {
            let app = XCUIApplication(bundleIdentifier: profile.identifier)
            let seed = profile.name.hasSuffix("replays-completed-back") ? "replays-completed-back" : ""
            app.launchArguments = ["--dialog-command-witness", "deliveries-" + profile.name, "--applier-seed", seed]
            app.launch()
            defer { app.terminate() }
            try press(app, "Retain visits", "back-delivery")
            try visible(app.staticTexts["Visit 7"], "back-delivery", "The top visit did not mount")
            try tapNativeBack(app)
            let shown = try await waitForPresentation(app, previous: nil)
            try require(shown, "back-delivery", "A completed Back did not show its dialog")
        }
    }

    @MainActor
    func testBackGuardPublications() async throws {
        let settings: Settings = try await control("config")
        for profile in settings.profiles where profile.name.hasPrefix("back-") && !profile.name.hasSuffix("pops-before-back-guard") && !profile.name.hasSuffix("replays-completed-back") {
            let parts = profile.name.split(separator: "-")
            let retained = Int(parts[1])!
            let mode = parts.dropFirst(2).joined(separator: "-")
            let app = XCUIApplication(bundleIdentifier: profile.identifier)
            app.launchArguments = ["--dialog-command-witness", profile.name, "--applier-seed", mode]
            app.launch()
            defer { app.terminate() }
            try press(app, "Retain visits", "retain-visits")
            let destination = "Visit \(retained - 1)"
            try visible(app.staticTexts[destination].firstMatch, "top-visit", "The retained stack did not reach \(destination)")
            let previousVisit = "Visit \(retained - 2)"
            try tapNativeBack(app)
            let shown = try await waitForPresentation(app, previous: app.staticTexts[previousVisit].firstMatch)
            try require(shown, "guarded-sheet", "Guarded Back did not produce the sheet")
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.20)).tap()
            try require(presentation(app) == nil, "guarded-sheet", "The discard presentation remained")
            try press(app, "Unrelated", "unrelated")
            try visible(app.staticTexts["Quiet 1"].firstMatch, "quiet-revision", "The quiet revision did not apply")
            try press(app, "Clear guard", "clear-guard")
            try visible(app.staticTexts["Guard cleared"].firstMatch, "clear-guard", "The guard did not clear")
            try press(app, "Arm guard", "arm-guard")
            try visible(app.staticTexts["Guarded"].firstMatch, "arm-guard", "The guard did not return")
            try tapNativeBack(app)
            let current = app.staticTexts[previousVisit].firstMatch
            try visible(current, "guarded-destination", "Guarded Back did not return to \(previousVisit)")
            try require(current.isHittable, "guarded-destination", "The previous visit is still covered")
            try require(!app.sheets.firstMatch.exists, "unguarded-back", "UIKit Back called the removed guard")
            try press(app, "Unrelated", "guarded-settlement")
            try visible(app.staticTexts["Quiet 2"], "guarded-settlement", "The destination did not accept its next turn")
        }
    }

    @MainActor
    func testDialogCommandPublications() async throws {
        let settings: Settings = try await control("config")
        for profile in settings.profiles where profile.name.hasPrefix("dialogs-") {
            let app = XCUIApplication(bundleIdentifier: profile.identifier)
            let mode = profile.name.split(separator: "-").dropFirst(2).joined(separator: "-")
            app.launchArguments = ["--dialog-command-witness", profile.name, "--applier-seed", mode]
            app.launch()
            defer { app.terminate() }
            let dialog = app.staticTexts["Commanded confirmation"]
            do {
                try visible(app.staticTexts["takeDialogCommands"], "registry-text", "Authored text did not survive registry selection")
                try press(app, "Close when closed", "closed-command")
                try visible(app.staticTexts["Quiet 1"], "quiet-revision", "The no-op close did not publish its text change")
                try require(!dialog.exists, "closed-command", "Close presented a closed dialog")
                try press(app, "Refuse a show", "refused-turn")
                try require(!dialog.exists, "refused-turn", "A refused turn presented a dialog")
                try visible(app.staticTexts["Unchanged"], "refused-turn", "A refused turn mounted the dialog")
                try press(app, "Mount and show", "mount-command")
                if mode == "wrong-base" {
                    try visible(app.staticTexts["Mounted"], "aborted-revision", "The whole retry did not mount the replacement")
                    try require(!dialog.exists, "aborted-revision", "The whole retry presented a discarded command")
                    print("NAVIGATION FORMS DIALOG COMMANDS \(profile.name) discarded the aborted revision's command")
                    continue
                }
                try visible(dialog, "mount-command", "The applied revision did not present its new dialog")
                try replace(app, "Repeat show", "x")
                try visible(dialog, "repeat-command", "A repeated show removed the open dialog")
                let close = field(app, "Command close")
                try tap(close, in: app)
                close.typeText("x")
                try require(dialog.waitForNonExistence(timeout: 4), "close-command", "Close left a dialog on screen")
                try visible(app.staticTexts["Quiet 1"], "dismissed-dialog", "The covered screen did not return")
                if mode == "release" {
                    try press(app, "Show then close", "command-order")
                    try visible(app.staticTexts["Quiet 2"], "command-order", "The ordered revision did not apply")
                    try require(!dialog.exists, "command-order", "The same revision presented Close before ShowModal")
                }
                try require(mode != "drops-dialog-command" && mode != "ignores-dialog-close"
                            && mode != "presents-dialog-before-apply" && mode != "presents-dialog-twice",
                            "escaped-seed", mode)
                print("NAVIGATION FORMS DIALOG COMMANDS \(profile.name) passed")
            } catch let finding as Finding {
                let expected = [
                    "drops-dialog-command": "mount-command",
                    "ignores-dialog-close": "close-command",
                    "presents-dialog-before-apply": "mount-command",
                ][mode]
                let duplicateCoveredField = mode == "presents-dialog-twice"
                    && ["mount-command", "software-keyboard", "typing", "close-command"].contains(finding.code)
                guard expected == finding.code || duplicateCoveredField else {
                    XCTFail("\(profile.name) \(finding.code): \(finding)")
                    continue
                }
                print("NAVIGATION FORMS DIALOG COMMANDS \(profile.name) refused \(finding.code): \(finding)")
            }
        }
    }

    @MainActor
    func testUnselectedResidentPublishesTheChangedPlan() async throws {
        let settings: Settings = try await control("config")
        for profile in settings.profiles where profile.name.hasPrefix("unselected-") {
            let app = try await open(profile, "/")
            defer { app.terminate() }
            try visible(app.staticTexts["Turns 0"], "unselected-cold", "The resident did not show the cold plan")
            try press(app, "Update", "unselected-turn")
            try visible(app.staticTexts["Turns 1"], "unselected-turn", "The unselected revision did not publish")
        }
    }

    @MainActor
    func testTwoPressesCannotDispatchThroughThePresentingDialog() async throws {
        let settings: Settings = try await control("config")
        for profile in settings.profiles where ["dialogs-8-control", "dialogs-8-release", "input-holds-dialog-ack", "input-dispatches-before-dialog-ack"].contains(profile.name) {
            let app = XCUIApplication(bundleIdentifier: profile.identifier)
            if profile.name.hasPrefix("input-") {
                app.launchArguments = ["--applier-seed", String(profile.name.dropFirst("input-".count))]
            }
            app.launch()
            defer { app.terminate() }
            let trigger = button(app, "Show on press")
            try visible(trigger, "covered-input", "The dialog trigger did not mount")
            trigger.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).doubleTap()
            try visible(app.staticTexts["Commanded confirmation"], "covered-input", "The first press did not present its dialog")
            let close = field(app, "Command close")
            try tap(close, in: app)
            close.typeText("x")
            try require(close.waitForNonExistence(timeout: 4), "dismissal", "The command did not dismiss the field")
            let seeded = profile.name == "input-dispatches-before-dialog-ack"
            do {
                try visible(app.staticTexts["Presses 1"], "covered-input", "A second press reached the engine under the presenting sheet")
                try require(!seeded, "escaped-seed", "An early press escaped the input hold check")
                print("NAVIGATION FORMS COVERED INPUT \(profile.name) accepted one press")
            } catch let finding as Finding where seeded && finding.code == "covered-input" {
                try visible(app.staticTexts["Presses 2"], "covered-input", "The seed did not dispatch the second press")
                print("NAVIGATION FORMS SEED early press refused after two engine effects")
            }
        }
    }

    @MainActor
    func testCommandedCloseNotifiesExactlyOnce() async throws {
        let settings: Settings = try await control("config")
        for profile in settings.profiles where ["dialogs-8-control", "dialogs-8-release"].contains(profile.name) {
            let app = XCUIApplication(bundleIdentifier: profile.identifier)
            app.launch()
            defer { app.terminate() }
            try press(app, "Mount and show", "close-handler")
            let close = field(app, "Command close")
            try tap(close, in: app)
            close.typeText("x")
            try require(close.waitForNonExistence(timeout: 4), "dismissal", "The command did not dismiss the field")
            try visible(app.staticTexts["Closed 1"], "commanded-close-handler", "The authored Close handler did not run once")
            try press(app, "Close when closed", "repeat-close-handler")
            try visible(app.staticTexts["Quiet 1"], "repeat-close-handler", "The repeated Close turn did not settle")
            try visible(app.staticTexts["Closed 1"], "repeat-close-handler", "The repeated Close ran the handler again")
            for (keep, count) in [(false, 2), (true, 3)] {
                try press(app, "Open discard sheet", "native-close-handler")
                let shown = try await waitForPresentation(app, previous: nil)
                try require(shown, "native-close-handler", "UIKit showed no discard presentation")
                _ = try chooseDiscard(app, keep: keep)
                try visible(app.staticTexts["Closed \(count)"], "native-close-handler", "The native dismissal did not run the handler once")
            }
            print("NAVIGATION FORMS CLOSE HANDLER \(profile.name) command, repeat, native action and dismissal")
        }
    }

    @MainActor
    private func enterDialogInput(_ app: XCUIApplication, _ name: String) throws {
        let fields = app.textFields.matching(NSPredicate(format: "label == %@", name)).allElementsBoundByIndex
        guard let front = fields.first(where: \.isHittable) else {
            throw Finding(code: "stack-input", description: "The front presentation has no hittable " + name)
        }
        try tap(front, in: app)
        front.typeText("x")
    }

    @MainActor
    func testClosingACoveredDialogSettlesThePresentedStack() async throws {
        let settings: Settings = try await control("config")
        for profile in settings.profiles where ["dialogs-8-control", "dialogs-8-release", "stack-sorts-dialog-stack", "stack-dismisses-covered-dialog-directly"].contains(profile.name) {
            let app = XCUIApplication(bundleIdentifier: profile.identifier)
            if profile.name == "dialogs-8-control" {
                app.launchArguments = ["--dialog-stack-witness", "stack-control"]
            } else if profile.name == "stack-sorts-dialog-stack" {
                app.launchArguments = ["--dialog-stack-witness", profile.name, "--applier-seed", "sorts-dialog-stack"]
            }
            let direct = profile.name == "stack-dismisses-covered-dialog-directly"
            if direct { app.launchArguments = ["--applier-seed", "dismisses-covered-dialog-directly"] }
            app.launch()
            defer { app.terminate() }
            let lower = app.staticTexts["Lower dialog"], upper = app.staticTexts["Upper dialog"]
            for covered in [true, false] {
                try press(app, "Open lower", "open-lower")
                try visible(lower, "open-lower", "UIKit did not show the lower dialog")
                try enterDialogInput(app, "Open upper")
                try visible(upper, "open-upper", "UIKit did not cover the lower dialog")
                if covered {
                    try enterDialogInput(app, "Open third")
                    try visible(app.staticTexts["Top dialog"], "open-third", "UIKit did not show a three-deep stack")
                }
                try enterDialogInput(app, covered ? "Close covered" : "Close upper")
                try require(upper.waitForNonExistence(timeout: 4), "close-stacked", "UIKit left the upper dialog on screen")
                if covered {
                    try require(app.staticTexts["Top dialog"].waitForNonExistence(timeout: 4),
                                "close-covered", "UIKit left the top dialog on screen")
                }
                if !covered {
                    try visible(lower, "close-stacked", "UIKit removed the uncovered lower dialog")
                    try enterDialogInput(app, "Close lower")
                }
                let lowerClosed = lower.waitForNonExistence(timeout: 4)
                if direct {
                    try require(!lowerClosed, "escaped-seed", "Direct dismissal escaped the covered-dialog check")
                    print("NAVIGATION FORMS SEED direct dismissal left the covered dialog on screen")
                    break
                }
                try require(lowerClosed, "close-covered", "UIKit left the lower dialog on screen")
                try visible(button(app, "Open lower"), "close-stacked", "The base screen did not return")
            }
            print("NAVIGATION FORMS STACK \(profile.name) covered and frontmost Close settled")
        }
    }

    @MainActor
    func testStackReportChangesTheEngineHitResult() async throws {
        let settings: Settings = try await control("config")
        let controls = ["dialogs-8-control", "dialogs-8-release", "stack-empties-dialog-stack-at-bridge"]
        for profile in settings.profiles where controls.contains(profile.name) {
            let app = XCUIApplication(bundleIdentifier: profile.identifier)
            let seeded = profile.name.hasPrefix("stack-")
            if seeded { app.launchArguments = ["--applier-seed", "empties-dialog-stack-at-bridge"] }
            app.launch()
            defer { app.terminate() }
            func read(_ layer: String) throws {
                try enterDialogInput(app, "Read presentation")
                let expected = app.staticTexts["Hit " + layer].firstMatch
                try require(expected.waitForExistence(timeout: 4), "stack-effect",
                            "Expected Hit " + layer + ", observed " + app.staticTexts.allElementsBoundByIndex
                                .map(\.label).filter { $0.hasPrefix("Hit ") }.joined(separator: ", "))
            }
            try press(app, "Open lower", "open-lower")
            try visible(app.staticTexts["Lower dialog"], "open-lower", "UIKit did not show the lower dialog")
            do {
                try read("lower")
                try require(!seeded, "escaped-seed", "An empty stack passed the engine's hit probe")
            } catch let finding as Finding where seeded && finding.code == "stack-effect" {
                print("NAVIGATION FORMS SEED empty bridge report refused by the engine hit probe")
                continue
            }
            try enterDialogInput(app, "Open upper")
            try visible(app.staticTexts["Upper dialog"], "open-upper", "UIKit did not cover the lower dialog")
            try read("upper")
            try enterDialogInput(app, "Close upper")
            try visible(app.staticTexts["Lower dialog"], "close-stacked", "UIKit did not uncover the lower dialog")
            try read("lower")
            try enterDialogInput(app, "Close lower")
            try visible(button(app, "Open lower"), "close-stacked", "The base screen did not return")
            try read("base")
            print("NAVIGATION FORMS STACK EFFECT \(profile.name) lower, upper, lower, base")
        }
    }

    @MainActor
    func testCommandedDiscardUsesUIKitPresentation() async throws {
        let settings: Settings = try await control("config")
        let controls = ["dialogs-8-release", "dialogs-64-release", "dialogs-8-control", "dialogs-64-control"]
        for profile in settings.profiles where controls.contains(profile.name) {
            let app = XCUIApplication(bundleIdentifier: profile.identifier)
            app.launch()
            defer { app.terminate() }
            for keep in [true, false] {
                try press(app, "Open discard sheet", "discard-dialog")
                let shown = try await waitForPresentation(app, previous: nil)
                try require(shown, "discard-dialog", "UIKit showed no discard presentation")
                let presentation = try chooseDiscard(app, keep: keep)
                try visible(app.staticTexts[keep ? "Quiet 0" : "Quiet 1"], "discard-effect", "The discard action settled to the wrong state")
                print("NAVIGATION FORMS PRESENTATION ordinary: \(presentation)")
            }
        }
    }

    @MainActor
    func testLostDraftSeed() async throws {
        let settings: Settings = try await control("config")
        for profile in settings.profiles where profile.seeded {
            let app = try await editor(profile)
            defer { app.terminate() }
            do {
                try await discard(app, native: false, keep: true)
                XCTFail("The dirty editor accepted an immediate departure")
            } catch let error as Finding where error.code == "draft-lost" {
                try visible(button(app, "Pencils"), "seed-destination", "The immediate departure did not return to Items")
                print("NAVIGATION FORMS SEED \(profile.name) draft-lost: \(error)")
            }
        }
    }

    @MainActor
    func testKKeyboardFrames() async throws {
        try await run("k") { profile in
            let app = try await editor(profile)
            defer { app.terminate() }
            let title = field(app, "Title")
            try visible(title, "typing", "Title is outside the hittable editor")
            try tap(title, in: app)
            let keyboard = app.keyboards.firstMatch
            try require(keyboard.waitForExistence(timeout: 4), "software-keyboard", "Title did not open the software keyboard")
            let screen = app.frame
            let clear = screen.intersection(CGRect(x: screen.minX, y: screen.minY,
                width: screen.width, height: keyboard.frame.minY - screen.minY))
            for control in [title, field(app, "Quantity"), button(app, "Save")] {
                let frame = control.frame
                try require(control.exists && !frame.isEmpty && clear.contains(frame),
                    "keyboard-frame", "\(control.label) \(frame) is outside visible keyboard-free frame \(clear)")
            }
        }
    }

    @MainActor
    func testLColdDestinations() async throws {
        try await run("l") { profile in
            let detail: Result<Void, Error>
            do {
                let item = try await open(profile, "/items/2", holdDetail: true)
                defer { item.terminate() }
                defer { snapshot(item, profile, "ColdEditor") }
                let label = "Loading item…"
                let message = item.staticTexts[label]
                try visible(message, "status-text", "Loading status is absent from the outside static text tree")
                try require(!item.buttons[label].exists && !item.otherElements[label].exists
                    && message.children(matching: .any).count == 0, "status-role",
                    "Loading status exposes a control or container")
                let _: Requests = try await control("release-detail")
                try values(item, "Folders", "5")
                try require(message.waitForNonExistence(timeout: 4), "status-removal",
                    "Loading status remained after the detail settled")
                detail = .success(())
            } catch { detail = .failure(error) }
            let settings: Result<Void, Error>
            do {
                let app = try await open(profile, "/settings")
                defer { app.terminate() }
                defer { snapshot(app, profile, "ColdSettings") }
                try visible(button(app, "Show item counts"), "settings-preference", "Cold Settings does not show its preference")
                try require(!field(app, "Title").exists, "cold-settings", "Cold Settings exposes an editor")
                settings = .success(())
            } catch { settings = .failure(error) }
            var findings = [Finding]()
            for (route, outcome) in [("/items/2", detail), ("/settings", settings)] {
                print("NAVIGATION FORMS COLD \(profile.name) \(route) \(outcome)")
                if case let .failure(error) = outcome {
                    findings.append(Finding(code: (error as? Finding)?.code ?? "fixture",
                        description: "\(route): \(error)"))
                }
            }
            if !findings.isEmpty {
                throw Finding(code: findings.map(\.code).joined(separator: "+"),
                    description: findings.map(\.description).joined(separator: ". "))
            }
        }
    }

    @MainActor
    func testSubmitReceiptSeeds() async throws {
        let _: Requests = try await control("reset")
        var request = URLRequest(url: URL(string: "http://127.0.0.1:43189/api/items/1")!)
        request.httpMethod = "PATCH"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = try JSONEncoder().encode(Patch.Body(id: "1", title: "Pens", quantity: 3))
        func send() async throws {
            let (data, response) = try await URLSession.shared.data(for: request)
            try require((response as? HTTPURLResponse)?.statusCode == 200, "seed-http", String(decoding: data, as: UTF8.self))
        }
        try await send()
        do {
            try await waitForHeldPatch()
            XCTFail("One settled PATCH satisfied the held PATCH check")
        } catch let error as Finding where error.code == "held-patch" {
            do {
                try await checkDroppedSubmitReceipt()
                XCTFail("One settled PATCH was accepted as evidence of a dropped submit")
            } catch let refusal as Finding where refusal.code == "dropped-submit-writes" {
                let receipt = try await requests()
                XCTAssertEqual(receipt.patches.count, 1)
                XCTAssertEqual(receipt.inFlight, 0)
                print("NAVIGATION FORMS SEED settled PATCH refused as a dropped submit: \(refusal)")
            }
        }
        let duplicate = Task {
            try await Task.sleep(for: .milliseconds(150))
            try await send()
        }
        do {
            try await writes(1, title: "Pens", quantity: 3, reads: 0)
            try await duplicate.value
            XCTFail("A PATCH triggered by reply completion escaped the write check")
        } catch let error as Finding where error.code == "patch-count" {
            try await duplicate.value
            let receipt = try await requests()
            XCTAssertEqual(receipt.patches.count, 2, error.description)
            print("NAVIGATION FORMS SEED reply-triggered duplicate refused: \(error)")
        }
    }
}
