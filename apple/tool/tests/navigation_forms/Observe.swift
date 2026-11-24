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
    let reads: [String]
    let patches: [Patch]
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
    private func discard(_ app: XCUIApplication, native: Bool) async throws {
        func leave() throws {
            if native {
                let back = app.navigationBars.buttons.firstMatch
                try visible(back, "native-back", "No native navigation-bar Back button")
                try tap(back, in: app)
            } else {
                try press(app, "Cancel", "cancel")
            }
        }
        func dialogChoice(_ name: String) async throws {
            let alert = app.alerts.firstMatch
            if !alert.exists && !alert.waitForExistence(timeout: 4) {
                try await writes(0, title: "Draft", quantity: 3, reads: 2)
                let title = field(app, "Title")
                try require(title.exists && !title.frame.isEmpty && title.value as? String == "Draft",
                    "draft-lost", "Departure lost the displayed dirty Title before any discard choice")
                try visible(field(app, "Quantity"), "draft-lost", "Departure hid the editor before any discard choice")
                throw Finding(code: "discard-dialog", description: "No native discard dialog. The dirty editor remains and no PATCH was sent.")
            }
            let choice = alert.buttons[name]
            try visible(choice, "discard-choice", "Discard dialog did not expose \(name)")
            try tap(choice, in: app)
        }
        try replace(app, "Title", "Draft")
        try leave()
        try await dialogChoice("Keep editing")
        try values(app, "Draft", "3")
        try leave()
        try await dialogChoice("Discard changes")
        try press(app, "Pencils", "discard-destination")
        try values(app, "Pencils", "3")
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
        if pressBackEarly { try press(app, "Back", "authored-back") }
        let _: Requests = try await control("release-detail")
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
            let app = try await editor(profile)
            defer { app.terminate() }
            try await discard(app, native: false)
            try await writes(0, title: "Pencils", quantity: 3, reads: 2)
        }
    }

    @MainActor
    func testJNativeBackConfirmsDiscard() async throws {
        try await run("j") { profile in
            let app = try await editor(profile)
            defer { app.terminate() }
            try await discard(app, native: true)
            try await writes(0, title: "Pencils", quantity: 3, reads: 2)
        }
    }

    @MainActor
    func testLostDraftSeed() async throws {
        let settings: Settings = try await control("config")
        for profile in settings.profiles where profile.seeded {
            let app = try await editor(profile)
            defer { app.terminate() }
            do {
                try await discard(app, native: false)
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
