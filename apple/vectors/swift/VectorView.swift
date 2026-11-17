// Draws a vector record into its bounds with Core Animation shape layers.
//
// One layer per record node: a group is a CALayer (its opacity composites
// the group as one, SVG 2 §13.6), a shape a CAShapeLayer with its path in
// user units. The viewBox transform sits on one root layer, so a stroke
// width in user units is scaled once, by the same transform as the path
// (non-uniform scales included). A colour change, from light to dark, the
// inherited text colour or a row, sets layer colours and redraws nothing.
import UIKit

public final class VectorView: UIView {
    private let record: VectorRecord
    private let root = CALayer()
    private var layers: [CALayer] = []
    private var rowColors: [UIColor?]
    private var laidOutSize: CGSize?
    #if VECTOR_SEEDS
    public private(set) var geometryWrites = 0
    public private(set) var paintPasses = 0
    public private(set) var layerWrites = 0
    public var layerCount: Int { layers.count }
    #endif

    /// The inherited text colour, which `currentColor` reads.
    public var textColor: UIColor = .label {
        didSet { if !oldValue.isEqual(textColor) { repaint() } }
    }

    #if VECTOR_SEEDS
    /// A seeded mutation, set only by the trial's checks.
    static let seed: String = {
        if let value = ProcessInfo.processInfo.environment["VECTOR_SEED"] { return value }
        let args = CommandLine.arguments
        return args.firstIndex(of: "--vector-seed").flatMap { $0 + 1 < args.count ? args[$0 + 1] : nil } ?? ""
    }()
    #endif

    public init(record: VectorRecord) {
        self.record = record
        rowColors = Array(repeating: nil, count: record.rows.count)
        super.init(frame: .zero)
        clipsToBounds = true
        isOpaque = false
        root.anchorPoint = .zero
        layer.addSublayer(root)
        layers.reserveCapacity(record.nodes.count)
        for node in record.nodes {
            let l: CALayer
            if let s = node.shape {
                let shape = CAShapeLayer()
                shape.path = s.path
                shape.fillRule = s.evenOdd ? .evenOdd : .nonZero
                shape.lineWidth = s.width
                switch s.cap {
                case .round: shape.lineCap = .round
                case .square: shape.lineCap = .square
                default: shape.lineCap = .butt
                }
                switch s.join {
                case .round: shape.lineJoin = .round
                case .bevel: shape.lineJoin = .bevel
                default: shape.lineJoin = .miter
                }
                shape.miterLimit = s.miter
                #if VECTOR_SEEDS
                if Self.seed == "butt" { shape.lineCap = .butt }
                if Self.seed == "nonzero" { shape.fillRule = .nonZero }
                #endif
                l = shape
            } else {
                l = CALayer()
            }
            l.anchorPoint = .zero
            if let t = node.transform { l.setAffineTransform(t) }
            l.opacity = node.opacity
            (node.parent.map { layers[$0] } ?? root).addSublayer(l)
            layers.append(l)
        }
        if let label = record.label {
            isAccessibilityElement = true
            accessibilityLabel = label
            accessibilityTraits = .image
        } else {
            isAccessibilityElement = false
            accessibilityElementsHidden = true
        }
        repaint()
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) { fatalError("VectorView is built from a record") }

    /// Set a row's colour (a fill, stroke or `color` bound to state).
    public func setRow(_ index: Int, color: UIColor?) {
        guard rowColors[index] != color else { return }
        rowColors[index] = color
        repaint()
    }

    public override func traitCollectionDidChange(_ previous: UITraitCollection?) {
        super.traitCollectionDidChange(previous)
        #if VECTOR_SEEDS
        if Self.seed == "stale-theme" { return }
        #endif
        if previous?.userInterfaceStyle != traitCollection.userInterfaceStyle { repaint() }
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        guard laidOutSize != bounds.size else { return }
        laidOutSize = bounds.size
        #if VECTOR_SEEDS
        geometryWrites += 1
        #endif
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        var t = record.viewBoxTransform(bounds.size)
        #if VECTOR_SEEDS
        if Self.seed == "alignment" { t.tx += 3 }
        #endif
        root.setAffineTransform(t)
        #if VECTOR_SEEDS
        if Self.seed == "stroke-twice" {
            for (node, l) in zip(record.nodes, layers) { (l as? CAShapeLayer)?.lineWidth = (node.shape?.width ?? 0) * t.a }
        }
        #endif
        CATransaction.commit()
    }

    private func color(_ p: VectorPaint, _ alpha: CGFloat) -> CGColor? {
        let trait = traitCollection
        let dark = trait.userInterfaceStyle == .dark
        var c: UIColor?
        switch p {
        case .none: return nil
        case .current:
            c = textColor
            #if VECTOR_SEEDS
            if Self.seed == "current-light" { c = textColor.resolvedColor(with: UITraitCollection(userInterfaceStyle: .light)) }
            #endif
        case let .color(light, darkValue):
            let v = dark ? darkValue : light
            return CGColor(srgbRed: CGFloat(v >> 24) / 255, green: CGFloat((v >> 16) & 0xff) / 255,
                           blue: CGFloat((v >> 8) & 0xff) / 255, alpha: CGFloat(v & 0xff) / 255 * alpha)
        case let .row(i): c = rowColors[i]
        }
        return c?.resolvedColor(with: trait).withAlphaComponent((c?.resolvedColor(with: trait).cgColor.alpha ?? 1) * alpha).cgColor
    }

    private func repaint() {
        #if VECTOR_SEEDS
        paintPasses += 1
        #endif
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        for (node, l) in zip(record.nodes, layers) {
            guard let s = node.shape, let shape = l as? CAShapeLayer else { continue }
        #if VECTOR_SEEDS
            layerWrites += 1
        #endif
            shape.fillColor = color(s.fill, s.fillOpacity)
            shape.strokeColor = color(s.stroke, s.strokeOpacity)
            #if VECTOR_SEEDS
            if Self.seed == "fill" && s.fill == .none { shape.fillColor = textColor.cgColor }
            #endif
        }
        CATransaction.commit()
    }
}
