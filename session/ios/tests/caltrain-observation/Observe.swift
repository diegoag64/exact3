import UIKit
import XCTest

final class Observe: XCTestCase {
    private struct ObservationFailure: LocalizedError {
        let reason: String
        init(_ reason: String) { self.reason = reason }
        var errorDescription: String? { reason }
    }

    func testCaltrainCensus() throws {
        let app = XCUIApplication(bundleIdentifier: bundleIdentifier)
        continueAfterFailure = false
        XCTAssertNotEqual(app.state, .notRunning, "the resident must already have opened Home")
        app.activate()

        let scroll = app.scrollViews.firstMatch
        let ink = app.buttons["material-ink"], glass = app.buttons["material-glass"]
        for _ in 0..<3 where !ink.isHittable && scroll.exists { scroll.swipeDown() }
        // The side margin is outside the content whose text colour changes with the material.
        let sky = app.frame.insetBy(dx: 2, dy: 80)
        let edge = CGRect(x: sky.minX, y: sky.minY, width: 4, height: sky.height)
        let glassReading = observe {
            try comparison(in: edge, relativeTo: app.frame) {
                try tap(ink, "Ink button")
                try waitForMaterial(app, "Ink", suffix: "composed by the surface")
            }
        }

        let deckReading = observe {
            try tap(glass, "Glass button")
            try waitForMaterial(app, "Glass", suffix: "refracted by the aurora")
            try tap(app.buttons["deck-toggle"], "Deck toggle")
            let deck = app.descendants(matching: .any)["deck"].firstMatch
            let card = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "card-")).firstMatch
            for _ in 0..<3 where !card.isHittable && scroll.exists { scroll.swipeUp() }
            guard deck.exists else { throw ObservationFailure("the deck did not appear") }
            guard card.isHittable else { throw ObservationFailure("departure card is not hittable") }
            let id = card.identifier
            let witness = URL(fileURLWithPath: focusWitnessPath, isDirectory: true)
            let pixels = try comparison(in: deck.frame.intersection(app.frame), relativeTo: app.frame) {
                try id.write(to: witness.appendingPathComponent("request"), atomically: true, encoding: .utf8)
                try waitForFile(witness.appendingPathComponent("ready"), "the turn witness was not ready for \(id)")
                try tap(app.buttons[id], "departure card \(id)")
                try waitForFile(witness.appendingPathComponent("committed"), "the tap did not commit focus for \(id)")
            }
            return ["card": id, "pixels": pixels] as [String: Any]
        }
        let stationReading = observe {
            let picker = app.buttons["change-station"]
            for _ in 0..<4 where !picker.isHittable && scroll.exists { scroll.swipeDown() }
            try tap(picker, "Change station button")
            let field = app.textFields["station-search"]
            guard field.waitForExistence(timeout: 5) else {
                throw ObservationFailure("the station search field did not appear")
            }
            try tap(field, "station search field")
            field.typeKey(.downArrow, modifierFlags: [])
            let hint = app.staticTexts["search-hint"].firstMatch
            let expected = NSPredicate(format: "label == %@", "searching · last key ArrowDown")
            let observed = XCTNSPredicateExpectation(predicate: expected, object: hint)
            return XCTWaiter.wait(for: [observed], timeout: 5) == .completed
        }
        // The caller brackets these readings with the app's committed turn record.
        let census = try JSONSerialization.data(withJSONObject: [
            "station": stationReading, "glass": glassReading, "stack": deckReading,
        ])
        print("CALTRAIN-CENSUS \(String(decoding: census, as: UTF8.self))")
    }

    private func observe<T>(_ reading: () throws -> T) -> Any {
        do { return try reading() }
        catch { return ["error": error.localizedDescription] }
    }

    private func tap(_ element: XCUIElement, _ name: String) throws {
        guard element.isHittable else { throw ObservationFailure("\(name) is not hittable") }
        element.tap()
    }

    private func waitForMaterial(_ app: XCUIApplication, _ name: String, suffix: String) throws {
        let label = app.staticTexts.containing(NSPredicate(format: "label ENDSWITH %@", suffix)).firstMatch
        guard label.waitForExistence(timeout: 5) else {
            throw ObservationFailure("the \(name) tap did not present the expected material text")
        }
    }

    private func waitForFile(_ file: URL, _ failure: String) throws {
        let exists = NSPredicate { _, _ in FileManager.default.fileExists(atPath: file.path) }
        let observed = XCTNSPredicateExpectation(predicate: exists, object: nil)
        guard XCTWaiter.wait(for: [observed], timeout: 5) == .completed else {
            throw ObservationFailure(failure)
        }
    }

    private func comparison(in region: CGRect, relativeTo window: CGRect, change: () throws -> Void) throws -> Int {
        guard !region.isNull, !region.isEmpty, window.width > 0 else {
            throw ObservationFailure("the screenshot region is empty")
        }
        let control = try settledPixels(region, window, phase: "before interaction")
        try change()
        let candidate = try settledPixels(region, window, phase: "after interaction")
        guard candidate.count == control.count else {
            throw ObservationFailure("the screenshot dimensions changed after interaction")
        }
        return stride(from: 0, to: control.count, by: 4).reduce(into: 0) { changed, pixel in
            if control[pixel..<pixel + 3] != candidate[pixel..<pixel + 3] { changed += 1 }
        }
    }

    private func settledPixels(_ region: CGRect, _ window: CGRect, phase: String) throws -> [UInt8] {
        var before: [UInt8]?
        for _ in 0..<8 {
            let after = try pixels(region, window, phase: phase)
            if before == after { return after }
            before = after
            Thread.sleep(forTimeInterval: 0.15)
        }
        throw ObservationFailure("the surface kept changing \(phase)")
    }

    private func pixels(_ region: CGRect, _ window: CGRect, phase: String) throws -> [UInt8] {
        guard let screen = XCUIScreen.main.screenshot().image.cgImage else {
            throw ObservationFailure("no screenshot image \(phase)")
        }
        let scale = CGFloat(screen.width) / window.width
        let crop = region.offsetBy(dx: -window.minX, dy: -window.minY)
            .applying(CGAffineTransform(scaleX: scale, y: scale)).integral
        guard let image = screen.cropping(to: crop) else {
            throw ObservationFailure("the screenshot crop failed \(phase)")
        }
        var bytes = [UInt8](repeating: 0, count: image.width * image.height * 4)
        let drawn = bytes.withUnsafeMutableBytes { buffer in
            guard let context = CGContext(
                data: buffer.baseAddress, width: image.width, height: image.height, bitsPerComponent: 8,
                bytesPerRow: image.width * 4, space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
            ) else { return false }
            context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
            return true
        }
        guard drawn else { throw ObservationFailure("the screenshot could not be decoded \(phase)") }
        return bytes
    }
}
