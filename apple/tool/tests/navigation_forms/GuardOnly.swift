
extension Observe {
    @MainActor
    func testGuardOnlyPublications() async throws {
        let settings: Settings = try await control("config")
        for profile in settings.profiles where profile.name.hasPrefix("guard-only-") {
            let seeds = [
                "guard-only-premature-pop": ("pops-before-back-guard", "premature-pop"),
                "guard-only-swipe": ("allows-guarded-swipe", "guarded-swipe"),
                "guard-only-no-animation": ("skips-guarded-pop-animation", "pop-animation"),
            ]
            let app = XCUIApplication(bundleIdentifier: profile.identifier)
            let (seed, expected) = seeds[profile.name] ?? ("", "")
            app.launchArguments = ["--applier-seed", seed]
            app.launch()
            defer { app.terminate() }
            do {
                try press(app, "Open detail", "open-detail")
                try visible(app.staticTexts["Detail calls 0"], "open-detail", "Detail did not mount")
                swipeNativeBack(app)
                try require(app.staticTexts["Detail calls 0"].isHittable, "guarded-swipe",
                            "The edge swipe left Detail or invoked authored Back")

                let refused = try await recordBack { try tapNativeBack(app) }
                try require(refused.first.map { $0[1] > 0.85 } == true, "pop-start", "No Detail frame before Back")
                try require(refused.allSatisfy { $0[2] <= 0.10 }, "premature-pop",
                            "Back exposed Home before the authored handler allowed it")
                try visible(app.staticTexts["Detail calls 1"], "refused-back", "Authored Back did not run and stay")

                try press(app, "Allow Back", "allow-back")
                try visible(app.staticTexts["Allowed"], "allow-back", "Detail did not allow Back")
                let allowed = try popMotion(try await recordBack { try tapNativeBack(app) })
                try visible(app.staticTexts["Home calls 2"], "allowed-back", "Authored Back did not run before arriving at Home")

                try press(app, "Open detail", "stock-setup")
                try press(app, "Clear guard", "stock-setup")
                try visible(app.staticTexts["Guard cleared"], "stock-setup", "Detail did not return Back to UIKit")
                let stock = try popMotion(try await recordBack { try tapNativeBack(app) })
                try visible(app.staticTexts["Home calls 2"], "stock-back", "Stock Back called the cleared handler")
                try require(abs(allowed.milliseconds - stock.milliseconds) <= max(80, stock.milliseconds * 0.25)
                            && abs(allowed.travel - stock.travel) <= 0.10,
                            "pop-animation", "Guarded slide \(allowed) differs from stock \(stock)")
                try require(seed.isEmpty, "escaped-seed", seed)
                print("NAVIGATION FORMS GUARD ONLY \(profile.name): edge swipe stayed, refused Back stayed for \(refused.count) frames, allowed \(allowed), stock \(stock)")
            } catch let finding as Finding where finding.code == expected {
                print("NAVIGATION FORMS GUARD ONLY \(profile.name): seed \(seed) refused: \(finding)")
            } catch {
                XCTFail("\(profile.name): \(error)")
            }
        }
    }
}
