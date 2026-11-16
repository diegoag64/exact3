// The trial's harness app. Arguments select a mode; each writes its result
// to Documents and then the file `ready`.
//
//   cells [--hand] [--dark] [--from N]   the corpus laid out from record N on;
//                                        frames.json lists what was placed
//   measure --count N --renderer layers|draw
//                                        first draw, footprint and a colour change
import UIKit
import os

struct Item {
    let id: String
    let size: CGSize
    let record: VectorRecord
}

/// `corpus.bin`: count:u32, then per record id:u16 len + utf8, w:f32, h:f32, len:u32, bytes.
func loadCorpus() -> [Item] {
    let url = Bundle.main.url(forResource: "corpus", withExtension: "bin")!
    let data = try! Data(contentsOf: url)
    var at = 0
    func u32() -> UInt32 { defer { at += 4 }; return data[at..<at + 4].withUnsafeBytes { $0.loadUnaligned(as: UInt32.self) } }
    func u16() -> Int { defer { at += 2 }; return Int(data[at]) | Int(data[at + 1]) << 8 }
    func f() -> CGFloat { CGFloat(Float(bitPattern: u32())) }
    return (0..<Int(u32())).map { _ in
        let n = u16()
        let id = String(decoding: data[at..<at + n], as: UTF8.self)
        at += n
        let size = CGSize(width: f(), height: f())
        let len = Int(u32())
        let (record, end) = try! VectorRecord.decode(data, at: at)
        precondition(end == at + len, "record \(id) decodes to its length")
        at += len
        return Item(id: id, size: size, record: record)
    }
}

let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
let arguments = ProcessInfo.processInfo.arguments
func argument(_ name: String) -> String? {
    arguments.firstIndex(of: name).flatMap { $0 + 1 < arguments.count ? arguments[$0 + 1] : nil }
}

func write(_ name: String, _ value: Any) {
    let data = try! JSONSerialization.data(withJSONObject: value, options: [.sortedKeys])
    try! data.write(to: documents.appendingPathComponent(name))
}

func rect(_ r: CGRect) -> [Double] { [r.minX, r.minY, r.width, r.height].map { Double($0) } }

/// The same drawing built by hand, as plain UIKit code would: one
/// CAShapeLayer per shape with the record's own CGPath and paint, and the
/// whole transform (viewBox, groups, its own) computed here and set on it.
/// `nil` where a group's opacity would need a group layer.
func handBuilt(_ item: Item, dark: Bool) -> UIView? {
    let r = item.record
    let view = UIView(frame: CGRect(origin: .zero, size: item.size))
    view.clipsToBounds = true
    let w = item.size.width, h = item.size.height
    var viewBox = CGAffineTransform.identity
    if let vb = r.viewBox {
        var sx = w / vb.width, sy = h / vb.height, fx: CGFloat = 0, fy: CGFloat = 0
        if let (ax, ay) = r.align {
            sx = r.slice ? max(sx, sy) : min(sx, sy)
            sy = sx
            fx = CGFloat(ax) / 2 * (w - vb.width * sx)
            fy = CGFloat(ay) / 2 * (h - vb.height * sy)
        }
        viewBox = CGAffineTransform(a: sx, b: 0, c: 0, d: sy, tx: fx - vb.minX * sx, ty: fy - vb.minY * sy)
    }
    var ctms: [CGAffineTransform] = []
    for node in r.nodes {
        if node.opacity != 1 && node.shape == nil { return nil }
        let parent = node.parent.map { ctms[$0] } ?? viewBox
        let t = (node.transform ?? .identity).concatenating(parent)
        ctms.append(t)
        guard let shape = node.shape else { continue }
        let layer = CAShapeLayer()
        layer.anchorPoint = .zero
        layer.setAffineTransform(t)
        layer.path = shape.path
        layer.lineWidth = shape.width
        layer.lineCap = shape.cap == .round ? .round : shape.cap == .square ? .square : .butt
        layer.lineJoin = shape.join == .round ? .round : shape.join == .bevel ? .bevel : .miter
        layer.miterLimit = shape.miter
        layer.fillRule = shape.evenOdd ? .evenOdd : .nonZero
        if !shape.dashes.isEmpty {
            layer.lineDashPattern = shape.dashes.map { NSNumber(value: Double($0)) }
            layer.lineDashPhase = shape.dashOffset
        }
        let label = dark ? UIColor.white : UIColor.black
        func paint(_ p: VectorPaint, _ alpha: CGFloat) -> CGColor? {
            switch p {
            case .none, .row: return nil
            case .current: return label.withAlphaComponent(alpha).cgColor
            case let .color(l, d):
                let v = dark ? d : l
                return CGColor(srgbRed: CGFloat(v >> 24) / 255, green: CGFloat((v >> 16) & 0xff) / 255, blue: CGFloat((v >> 8) & 0xff) / 255, alpha: CGFloat(v & 0xff) / 255 * alpha)
            }
        }
        layer.fillColor = paint(shape.fill, shape.fillOpacity)
        layer.strokeColor = paint(shape.stroke, shape.strokeOpacity)
        layer.opacity = node.opacity
        layer.contentsScale = UIScreen.main.scale
        view.layer.addSublayer(layer)
    }
    return view
}

/// The alternative measured against the layers: one Core Graphics drawing per view.
final class DrawnVectorView: UIView {
    let record: VectorRecord
    var textColor: UIColor = .label { didSet { setNeedsDisplay() } }
    init(record: VectorRecord) {
        self.record = record
        super.init(frame: .zero)
        isOpaque = false
        contentMode = .redraw
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (v: DrawnVectorView, _) in v.setNeedsDisplay() }
    }
    required init?(coder: NSCoder) { fatalError() }
    override func draw(_ rect: CGRect) {
        guard let ctx = UIGraphicsGetCurrentContext() else { return }
        ctx.concatenate(record.viewBoxTransform(bounds.size))
        let dark = traitCollection.userInterfaceStyle == .dark
        func color(_ p: VectorPaint, _ a: CGFloat) -> CGColor? {
            switch p {
            case .none, .row: return nil
            case .current: return textColor.resolvedColor(with: traitCollection).withAlphaComponent(a).cgColor
            case let .color(l, d):
                let v = dark ? d : l
                return CGColor(srgbRed: CGFloat(v >> 24) / 255, green: CGFloat((v >> 16) & 0xff) / 255, blue: CGFloat((v >> 8) & 0xff) / 255, alpha: CGFloat(v & 0xff) / 255 * a)
            }
        }
        func node(_ i: Int) {
            let n = record.nodes[i]
            ctx.saveGState()
            if let t = n.transform { ctx.concatenate(t) }
            if n.opacity != 1 { ctx.setAlpha(CGFloat(n.opacity)); ctx.beginTransparencyLayer(auxiliaryInfo: nil) }
            if let s = n.shape {
                if let f = color(s.fill, s.fillOpacity) { ctx.addPath(s.path); ctx.setFillColor(f); ctx.fillPath(using: s.evenOdd ? .evenOdd : .winding) }
                if let c = color(s.stroke, s.strokeOpacity) {
                    ctx.addPath(s.path); ctx.setStrokeColor(c); ctx.setLineWidth(s.width); ctx.setLineCap(s.cap); ctx.setLineJoin(s.join)
                    ctx.setMiterLimit(s.miter); ctx.setLineDash(phase: s.dashOffset, lengths: s.dashes); ctx.strokePath()
                }
            }
            for (j, c) in record.nodes.enumerated() where c.parent == i { node(j) }
            if n.opacity != 1 { ctx.endTransparencyLayer() }
            ctx.restoreGState()
        }
        for (i, n) in record.nodes.enumerated() where n.parent == nil { node(i) }
    }
}

func footprint() -> UInt64 {
    var info = task_vm_info_data_t()
    var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<integer_t>.size)
    let kr = withUnsafeMutablePointer(to: &info) {
        $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count) }
    }
    return kr == KERN_SUCCESS ? info.phys_footprint : 0
}

/// Calls `then` after `frames` more frames have been presented.
final class Frames: NSObject {
    var left: Int
    let then: () -> Void
    var link: CADisplayLink?
    init(_ frames: Int, then: @escaping () -> Void) {
        left = frames
        self.then = then
        super.init()
        link = CADisplayLink(target: self, selector: #selector(tick))
        link?.add(to: .main, forMode: .common)
    }
    @objc func tick() {
        left -= 1
        if left <= 0 { link?.invalidate(); link = nil; then() }
    }
}

final class Root: UIViewController {
    let items = loadCorpus()
    var keep: Frames?
    let signposter = OSSignposter(subsystem: "org.exact.trial.vectors", category: "draw")

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        if arguments.contains("measure") { measure() } else { cells() }
    }

    func cells() {
        let dark = arguments.contains("--dark")
        let hand = arguments.contains("--hand")
        view.backgroundColor = dark ? .black : .white
        let top = view.safeAreaInsets.top + 8
        var x: CGFloat = 8, y = top, rowHeight: CGFloat = 0
        var placed: [[String: Any]] = [], next: Int? = nil
        var i = Int(argument("--from") ?? "0") ?? 0
        while i < items.count {
            let item = items[i]
            if x + item.size.width > view.bounds.width - 8 { x = 8; y += rowHeight + 8; rowHeight = 0 }
            if y + item.size.height > view.bounds.height - view.safeAreaInsets.bottom - 8 { next = i; break }
            let frame = CGRect(origin: CGPoint(x: x, y: y), size: item.size)
            var shapes: [[Double]] = []
            if hand {
                if let v = handBuilt(item, dark: dark) {
                    v.frame = frame
                    view.addSubview(v)
                    shapes = (v.layer.sublayers ?? []).compactMap { l -> [Double]? in
                        guard let l = l as? CAShapeLayer, let p = l.path else { return nil }
                        return rect(l.convert(p.boundingBoxOfPath, to: view.layer))
                    }
                } else {
                    placed.append(["id": item.id, "frame": rect(frame), "hand": false])
                    x += item.size.width + 8; rowHeight = max(rowHeight, item.size.height); i += 1
                    continue
                }
            } else {
                let v = VectorView(record: item.record)
                v.accessibilityIdentifier = item.id
                v.frame = frame
                view.addSubview(v)
                v.layoutIfNeeded()
                var layers: [CAShapeLayer] = []
                func collect(_ l: CALayer) { for s in l.sublayers ?? [] { if let s = s as? CAShapeLayer { layers.append(s) }; collect(s) } }
                collect(v.layer)
                shapes = layers.compactMap { l in l.path.map { rect(l.convert($0.boundingBoxOfPath, to: view.layer)) } }
            }
            placed.append(["id": item.id, "frame": rect(frame), "hand": true, "shapes": shapes])
            x += item.size.width + 8
            rowHeight = max(rowHeight, item.size.height)
            i += 1
        }
        write("frames.json", ["placed": placed, "next": next as Any, "scale": Double(UIScreen.main.scale),
                              "accessibility": view.subviews.compactMap { v -> [String: Any]? in
                                  guard let v = v as? VectorView else { return nil }
                                  return ["id": v.accessibilityIdentifier ?? "", "label": v.accessibilityLabel ?? NSNull(), "element": v.isAccessibilityElement,
                                          "hidden": v.accessibilityElementsHidden, "image": v.accessibilityTraits.contains(.image)]
                              }])
        keep = Frames(10) { FileManager.default.createFile(atPath: documents.appendingPathComponent("ready").path, contents: nil) }
    }

    func measure() {
        let count = Int(argument("--count") ?? "15") ?? 15
        let drawn = argument("--renderer") == "draw"
        let icons = items.filter { $0.id.hasPrefix("icon-") }
        view.backgroundColor = .white
        let side: CGFloat = count > 15 ? 24 : 48
        let scroll = UIScrollView(frame: view.bounds)
        view.addSubview(scroll)
        let before = footprint()
        let state = signposter.beginInterval("first draw", "\(count) \(drawn ? "draw" : "layers")")
        let t0 = CACurrentMediaTime()
        var views: [UIView] = []
        for k in 0..<count {
            let record = icons[k % icons.count].record
            let v: UIView = drawn ? DrawnVectorView(record: record) : VectorView(record: record)
            let column = count > 15 ? 0 : k % 5, row = count > 15 ? k : k / 5
            v.frame = CGRect(x: 16 + CGFloat(column) * (side + 16), y: 16 + CGFloat(row) * (side + 20), width: side, height: side)
            scroll.addSubview(v)
            views.append(v)
        }
        scroll.contentSize = CGSize(width: view.bounds.width, height: 16 + CGFloat(count) * (side + 20))
        scroll.layoutIfNeeded()
        CATransaction.flush()
        let committed = CACurrentMediaTime()
        keep = Frames(1) { [self] in
            let shown = CACurrentMediaTime()
            signposter.endInterval("first draw", state)
            keep = Frames(30) { [self] in
                let settled = footprint()
                let t1 = CACurrentMediaTime()
                let change = signposter.beginInterval("colour change")
                view.window?.overrideUserInterfaceStyle = .dark
                for v in views { (v as? VectorView)?.textColor = .systemBlue; (v as? DrawnVectorView)?.textColor = .systemBlue }
                view.layoutIfNeeded()
                CATransaction.flush()
                let changed = CACurrentMediaTime()
                keep = Frames(1) { [self] in
                    signposter.endInterval("colour change", change)
                    write("measure.json", [
                        "count": count, "renderer": drawn ? "draw" : "layers",
                        "build_and_commit_ms": (committed - t0) * 1000, "first_frame_ms": (shown - t0) * 1000,
                        "footprint_bytes": Int64(settled) - Int64(before),
                        "colour_change_commit_ms": (changed - t1) * 1000, "colour_change_frame_ms": (CACurrentMediaTime() - t1) * 1000,
                    ])
                    FileManager.default.createFile(atPath: documents.appendingPathComponent("ready").path, contents: nil)
                }
            }
        }
    }
}

final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        try? FileManager.default.removeItem(at: documents.appendingPathComponent("ready"))
        let window = UIWindow(windowScene: scene)
        window.overrideUserInterfaceStyle = arguments.contains("--dark") ? .dark : .light
        window.rootViewController = Root()
        window.makeKeyAndVisible()
        self.window = window
    }
}

@main
final class AppDelegate: UIResponder, UIApplicationDelegate {
    func application(_ application: UIApplication, configurationForConnecting session: UISceneSession, options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        let c = UISceneConfiguration(name: nil, sessionRole: session.role)
        c.delegateClass = SceneDelegate.self
        return c
    }
}
