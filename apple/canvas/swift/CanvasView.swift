import UIKit

final class CanvasView: UIView, CanvasPresenting {
    private var drawing: CanvasPublication?
#if CANVAS_DEVELOPMENT
    struct Work: Equatable {
        var draws = 0
        var commands = 0
        var pathSegments = 0
        var milliseconds = 0.0
    }
    private(set) var work = Work()
    private let seed: String? = {
        let args = CommandLine.arguments
        guard let index = args.firstIndex(of: "--canvas-seed"), index + 1 < args.count else { return nil }
        return args[index + 1]
    }()
#endif

    override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = false
        contentMode = .redraw
    }

    required init?(coder: NSCoder) {
        preconditionFailure("create a canvas with its accepted scene box")
    }

    override var contentScaleFactor: CGFloat {
        didSet {
            if contentScaleFactor != oldValue { setNeedsDisplay() }
        }
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if let scale = window?.screen.scale, scale != contentScaleFactor {
            contentScaleFactor = scale
        }
    }

    func present(_ canvas: CanvasPublication) {
#if CANVAS_DEVELOPMENT
        if seed == "stale-list" && drawing != nil && drawing?.revision != canvas.revision { return }
        if seed == "quiet-redraw" { setNeedsDisplay() }
#endif
        let boxChanged = drawing?.box != canvas.box
        guard boxChanged || drawing?.revision != canvas.revision else { return }
        drawing = canvas
        if boxChanged { frame = canvas.box }
        setNeedsDisplay()
    }

    override func draw(_ rect: CGRect) {
        guard let drawing, let context = UIGraphicsGetCurrentContext() else { return }
#if CANVAS_DEVELOPMENT
        let start = CACurrentMediaTime()
        var segments = 0
        defer {
            work.draws += 1
            work.commands += drawing.commands.count
            work.milliseconds += (CACurrentMediaTime() - start) * 1000
        }
#endif
        context.saveGState()
        defer { context.restoreGState() }
        let black = CGColor(srgbRed: 0, green: 0, blue: 0, alpha: 1)
        context.setFillColor(black)
        context.setStrokeColor(black)
        context.setLineWidth(1)

        var transform = CGAffineTransform.identity
        var path = CGMutablePath()
        for command in drawing.commands {
#if CANVAS_DEVELOPMENT
            switch command {
            case .beginPath: segments = 0
            case .move, .line, .quad, .cubic, .closePath: segments += 1
            case .fill: work.pathSegments += segments
            case .stroke: work.pathSegments += 2 * segments
            default: break
            }
#endif
            switch command {
            case let .setTransform(matrix):
#if CANVAS_DEVELOPMENT
                if seed == "ignore-transform" { continue }
#endif
                transform = matrix
            case let .fillColor(color): context.setFillColor(color)
            case let .strokeColor(color): context.setStrokeColor(color)
            case let .lineWidth(width): context.setLineWidth(width)
            case .beginPath: path = CGMutablePath()
            case let .move(point): path.move(to: point)
            case let .line(point):
                if path.isEmpty { path.move(to: point) } else { path.addLine(to: point) }
            case let .quad(control, end): path.addQuadCurve(to: end, control: control)
            case let .cubic(first, second, end): path.addCurve(to: end, control1: first, control2: second)
            case .closePath: path.closeSubpath()
            case let .fill(rule):
                context.addPath(path)
                context.fillPath(using: rule)
            case .stroke:
                // Stroke in user space so the current matrix affects the pen.
                var inverse = transform.inverted()
                let userPath = path.copy(using: &inverse)!
                transformed(context, transform) { context.addPath(userPath); context.strokePath() }
            case let .fillRect(rect):
                transformed(context, transform) { context.fill(rect) }
            case let .strokeRect(rect):
                transformed(context, transform) {
                    let box = rect.standardized
                    if box.width > 0 && box.height > 0 {
                        context.stroke(box)
                    } else if box.width > 0 || box.height > 0 {
                        context.move(to: box.origin)
                        context.addLine(to: CGPoint(x: box.maxX, y: box.maxY))
                        context.strokePath()
                    }
                }
            case let .clearRect(rect):
#if CANVAS_DEVELOPMENT
                if seed == "drop-rect" { continue }
#endif
                transformed(context, transform) { context.clear(rect) }
            }
        }
    }
}

private func transformed(_ context: CGContext, _ matrix: CGAffineTransform, draw: () -> Void) {
    context.saveGState()
    context.concatenate(matrix)
    draw()
    context.restoreGState()
}
