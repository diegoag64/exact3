import UIKit

/// One recording in two colours. The UIKit reference draws its primitives
/// directly, with paths still in user space.
private struct Recording {
    let extent: CGFloat
    let stamps: Int

    private var transform: CGAffineTransform {
        CGAffineTransform(a: 1.5, b: 0, c: 0, d: 1, tx: 4, ty: 3)
    }
    private let fill = CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1)
    private let alternate = CGColor(srgbRed: 0, green: 0, blue: 1, alpha: 1)
    private let black = CGColor(srgbRed: 0, green: 0, blue: 0, alpha: 1)
    private let hole = CGRect(x: 4, y: 4, width: 2, height: 2)

    private func points(_ index: Int) -> [CGPoint] {
        let x = CGFloat(index % 4) * 12
        let y = CGFloat(index / 4) * 12
        return [CGPoint(x: x + 1, y: y + 1), CGPoint(x: x + 8, y: y + 1),
                CGPoint(x: x + 8, y: y + 8), CGPoint(x: x + 1, y: y + 8)]
    }

    func publication(revision: UInt64, box: CGRect) -> CanvasPublication {
        CanvasPublication(box: box, revision: revision, commands: recordedCommands(stamps, revision))
    }

    func reference(revision: UInt64, size: CGSize, scale: CGFloat) -> UIImage {
        raster(size, scale) { context in
            context.concatenate(transform)
            context.setFillColor(revision == 1 ? fill : alternate)
            context.setStrokeColor(black)
            context.setLineWidth(2)
            for index in 0..<stamps {
                let p = points(index)
                context.beginPath()
                context.move(to: p[0])
                context.addLine(to: p[1])
                context.addQuadCurve(to: p[2], control: CGPoint(x: p[1].x + 2, y: p[2].y))
                context.addCurve(to: p[3], control1: CGPoint(x: p[2].x, y: p[2].y + 2),
                                 control2: CGPoint(x: p[3].x + 2, y: p[3].y))
                context.closePath()
                context.drawPath(using: .fillStroke)
            }
            context.fill(CGRect(x: 1, y: 12, width: 6, height: 3))
            context.stroke(CGRect(x: 9, y: 12, width: 3, height: 4))
            context.clear(hole)
        }
    }
}

private func raster(_ size: CGSize, _ scale: CGFloat, _ draw: (CGContext) -> Void) -> UIImage {
    let format = UIGraphicsImageRendererFormat()
    format.scale = scale
    format.preferredRange = .standard
    return UIGraphicsImageRenderer(size: size, format: format).image { draw($0.cgContext) }
}

private func pixels(_ image: UIImage) -> [UInt8] {
    let bitmap = image.cgImage!
    var bytes = [UInt8](repeating: 0, count: bitmap.width * bitmap.height * 4)
    bytes.withUnsafeMutableBytes { data in
        let info = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
        let context = CGContext(data: data.baseAddress, width: bitmap.width, height: bitmap.height,
                                bitsPerComponent: 8, bytesPerRow: bitmap.width * 4,
                                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: info)!
        context.draw(bitmap, in: CGRect(x: 0, y: 0, width: bitmap.width, height: bitmap.height))
    }
    return bytes
}

@main
final class CanvasFixture: UIResponder, UIApplicationDelegate {
    var window: UIWindow?

    func application(_ application: UIApplication,
                     didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?) -> Bool {
        let window = UIWindow(frame: UIScreen.main.bounds)
        window.rootViewController = UIViewController()
        window.backgroundColor = .white
        window.makeKeyAndVisible()
        self.window = window
        DispatchQueue.main.async { self.check() }
        return true
    }

    private func check() {
        let host = window!.rootViewController!.view!
        var failures: [String] = []
        var measurements: [[String: Any]] = []
        for (extent, stamps) in [(24.0, 1), (192.0, 16)] {
            let drawing = Recording(extent: extent, stamps: stamps)
            let box = CGRect(x: 0, y: 0, width: drawing.extent, height: drawing.extent)
            let initial = drawing.publication(revision: 1, box: box)
            let changed = drawing.publication(revision: 2, box: box)
            let view = CanvasView(frame: .zero)
            host.addSubview(view)
            let started = CACurrentMediaTime()

            func compare(_ stage: String, _ publication: CanvasPublication, _ canvas: CanvasView) -> [UInt8] {
                if canvas.frame != publication.box { failures.append("\(stage) box at \(stamps) stamps") }
                canvas.layer.displayIfNeeded()
                let scale = canvas.contentScaleFactor
                let actual = pixels(raster(canvas.bounds.size, scale) { canvas.layer.render(in: $0) })
                let expected = pixels(drawing.reference(revision: publication.revision, size: publication.box.size, scale: scale))
                let different = zip(actual, expected).filter { abs(Int($0) - Int($1)) > 1 }.count
                if actual.count != expected.count || different != 0 {
                    failures.append("\(stage) pixels at \(stamps) stamps: \(different) channels")
                }
                return actual
            }

            view.present(initial)
            _ = compare("cold", initial, view)
            view.present(changed)
            let live = compare("live", changed, view)
            let cold = CanvasView(frame: .zero)
            host.addSubview(cold)
            cold.present(changed)
            if compare("rebuild", changed, cold) != live { failures.append("live and cold differ at \(stamps) stamps") }
            cold.removeFromSuperview()
#if CANVAS_DEVELOPMENT
            let beforeQuiet = view.work
#endif
            // The label is a separate object in the same UIKit hierarchy.
            let label = UILabel(frame: CGRect(x: 0, y: box.maxY, width: 60, height: 20))
            host.addSubview(label)
            label.text = "Unrelated"
            view.present(changed)
            _ = compare("quiet", changed, view)
            label.removeFromSuperview()
#if CANVAS_DEVELOPMENT
            if view.work != beforeQuiet { failures.append("unrelated publication redrew at \(stamps) stamps") }
            if beforeQuiet.draws != 2 || beforeQuiet.commands != initial.commands.count + changed.commands.count
                || beforeQuiet.pathSegments != 2 * 15 * stamps {
                failures.append("draw work at \(stamps) stamps: \(beforeQuiet)")
            }
#endif

            let resized = drawing.publication(revision: 2, box: box.insetBy(dx: -2, dy: -2))
            view.present(resized)
            _ = compare("resize", resized, view)
            view.contentScaleFactor = view.contentScaleFactor == 2 ? 3 : 2
            _ = compare("scale", resized, view)
            var row: [String: Any] = ["stamps": stamps, "commandsPerDraw": initial.commands.count,
                                      "milliseconds": (CACurrentMediaTime() - started) * 1000]
#if CANVAS_DEVELOPMENT
            row["draws"] = view.work.draws
            row["commands"] = view.work.commands
            row["pathSegments"] = view.work.pathSegments
            row["replayMilliseconds"] = view.work.milliseconds
            if view.work.draws != 4 || view.work.commands != initial.commands.count * 4
                || view.work.pathSegments != 4 * 15 * stamps {
                failures.append("box and scale work at \(stamps) stamps: \(view.work)")
            }
#endif
            measurements.append(row)
            view.removeFromSuperview()
        }
        let output = ["failures": failures, "measurements": measurements] as [String: Any]
        let file = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        try! JSONSerialization.data(withJSONObject: output).write(to: file.appendingPathComponent("canvas.json"), options: .atomic)
    }
}
