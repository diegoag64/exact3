import UIKit
import XCTest

final class Observe: XCTestCase {
    func testCaltrainCensus() {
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
        let glassPixels = comparison(in: edge, relativeTo: app.frame) {
            guard ink.isHittable else { return false }
            ink.tap()
            return true
        }
        if glass.isHittable { glass.tap() }

        let deckToggle = app.buttons["deck-toggle"]
        if deckToggle.isHittable { deckToggle.tap() }
        let deck = app.descendants(matching: .any)["deck"].firstMatch
        let card = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "card-")).firstMatch
        for _ in 0..<3 where !card.isHittable && scroll.exists { scroll.swipeUp() }
        let deckPixels = deck.exists ? comparison(in: deck.frame.intersection(app.frame), relativeTo: app.frame) {
            guard card.isHittable else { return false }
            card.tap()
            return true
        } : nil
        for _ in 0..<4 where !app.buttons["change-station"].isHittable && scroll.exists { scroll.swipeDown() }
        let picker = app.buttons["change-station"]
        var station = false
        if picker.isHittable {
            picker.tap()
            let field = app.textFields["station-search"]
            if field.waitForExistence(timeout: 5) {
                field.tap()
                field.typeKey(.downArrow, modifierFlags: [])
                let hint = app.staticTexts["search-hint"].firstMatch
                let expected = NSPredicate(format: "label == %@", "searching · last key ArrowDown")
                let observed = XCTNSPredicateExpectation(predicate: expected, object: hint)
                station = XCTWaiter.wait(for: [observed], timeout: 5) == .completed
            }
        }
        let glassReport = glassPixels.map(String.init) ?? "null"
        let deckReport = deckPixels.map(String.init) ?? "null"
        print("CALTRAIN-CENSUS {\"station\":\(station),\"glass\":\(glassReport),\"stack\":\(deckReport)}")
    }

    private func comparison(in region: CGRect, relativeTo window: CGRect, change: () -> Bool) -> Int? {
        guard !region.isNull, !region.isEmpty,
              let control = settledPixels(region, window), change(),
              let candidate = settledPixels(region, window), candidate.count == control.count else { return nil }
        return stride(from: 0, to: control.count, by: 4).reduce(into: 0) { changed, pixel in
            if control[pixel..<pixel + 3] != candidate[pixel..<pixel + 3] { changed += 1 }
        }
    }

    private func settledPixels(_ region: CGRect, _ window: CGRect) -> [UInt8]? {
        var before: [UInt8]?
        for _ in 0..<8 {
            guard let after = pixels(region, window) else { return nil }
            if before == after { return after }
            before = after
            Thread.sleep(forTimeInterval: 0.15)
        }
        return nil
    }

    private func pixels(_ region: CGRect, _ window: CGRect) -> [UInt8]? {
        guard let screen = XCUIScreen.main.screenshot().image.cgImage else { return nil }
        let scale = CGFloat(screen.width) / window.width
        let crop = region.offsetBy(dx: -window.minX, dy: -window.minY)
            .applying(CGAffineTransform(scaleX: scale, y: scale)).integral
        guard let image = screen.cropping(to: crop) else { return nil }
        var bytes = [UInt8](repeating: 0, count: image.width * image.height * 4)
        return bytes.withUnsafeMutableBytes { buffer in
            guard let context = CGContext(
                data: buffer.baseAddress, width: image.width, height: image.height, bitsPerComponent: 8,
                bytesPerRow: image.width * 4, space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
            ) else { return false }
            context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
            return true
        } ? bytes : nil
    }
}
