import UIKit
import ExactVectors
final class VectorProductChecks {
    weak var host: SessionView?
    var stage = 0, attempts = 0, comparisons = 0
    var failures: [String] = []
    var previous: [UInt32: Int] = [:]
    var previousPaints: [UInt32: Int] = [:], previousGeometry: [UInt32: Int] = [:]
    var counts: [[String: Any]] = []
    var frames: [[String: Any]] = []
    var observedAt: CFTimeInterval = 0
    var argumentMode: Bool { CommandLine.arguments.contains("--vector-arguments") }
    init(_ host: SessionView) { self.host = host; host.overrideUserInterfaceStyle = CommandLine.arguments.contains("--vector-dark") ? .dark : .light; poll() }
    func poll() { DispatchQueue.main.asyncAfter(deadline: .now()+0.08) { [weak self] in self?.step() } }
    func icons(_ host: SessionView) -> [(UInt32, SceneVectorView)] {
        host.views.compactMap { id, view in (view as? SceneVectorView).map { (id, $0) } }.sorted { $0.0 < $1.0 }
    }
    func work(_ host: SessionView) -> [UInt32: Int] {
        Dictionary(uniqueKeysWithValues: icons(host).map { ($0.0, $0.1.vector?.layerWrites ?? -1) })
    }
    func remember(_ host: SessionView) {
        observedAt = CACurrentMediaTime()
        previous = work(host)
        previousPaints = Dictionary(uniqueKeysWithValues: icons(host).map { ($0.0, $0.1.vector!.paintPasses) })
        previousGeometry = Dictionary(uniqueKeysWithValues: icons(host).map { ($0.0, $0.1.vector!.geometryWrites) })
    }
    func checkedWork(_ host: SessionView, paints: Int) {
        let paintCount = icons(host).reduce(0) { $0 + $1.1.vector!.paintPasses - (previousPaints[$1.0] ?? 0) }
        let geometryCount = icons(host).reduce(0) { $0 + $1.1.vector!.geometryWrites - (previousGeometry[$1.0] ?? 0) }
        counts.append(["paintPasses":paintCount,"geometryWrites":geometryCount,"milliseconds":(CACurrentMediaTime()-observedAt)*1000])
        if paintCount != paints { failures.append("paint-pass-count") }
        if geometryCount != 0 { failures.append("geometry-rebuilt-on-turn") }
    }
    func action(_ name: String) {
        guard let host = host, let id = host.snapshot?.all.first(where: { host.snapshot?.name($0) == name }), let view = host.views[id] as? UIControl else { failures.append("missing-button-\(name)"); return }
        view.sendActions(for: .touchUpInside)
    }
    func step() {
        guard let host = host else { return }
        attempts += 1
        if let failure = host.failure?.text { failures.append(failure); finish(); return }
        if attempts > 120 { failures.append("vector-timeout-\(stage)"); finish(); return }
        guard host.acknowledgement == nil else { poll(); return }
        let views = icons(host), expected = Int(argument("--vector-rows") ?? "8")! + (argumentMode ? 0 : 4)
        guard views.count == expected, views.allSatisfy({ $0.1.vector != nil }) else { poll(); return }
        if argumentMode { argumentStep(host); return }
        switch stage {
        case 0:
            checkRecordBoundary()
            if host.vectorCatalogue?.decodes != 5 { failures.append("geometry-not-shared") }
            counts.append(["rows":expected-4,"records":host.vectorCatalogue?.decodes ?? -1,"views":views.count,"layers":views.reduce(0) { $0 + ($1.1.vector?.layerCount ?? 0) }])
            compare(host, pressed: false, disabled: false)
            frames = views.map { id, view in let r = view.convert(view.bounds, to: host.window); return ["node":id,"site":view.site!,"label":host.snapshot?.name(id) ?? "", "frame":[r.minX,r.minY,r.width,r.height]] }
            if CommandLine.arguments.contains("--vector-snapshot") { finish(); return }
            host.overrideUserInterfaceStyle = .dark; stage = 1
        case 1:
            compare(host, pressed: false, disabled: false)
            host.overrideUserInterfaceStyle = .light; stage = 2
        case 2:
            remember(host); action("Change icon"); stage = 3
        case 3:
            checkedWork(host, paints: 1)
            compare(host, pressed: true, disabled: false)
            let changed = work(host).filter { previous[$0.key] != $0.value }.map { $0.key }
            if changed.count != 1 || changed.first.flatMap({ host.snapshot?.name($0) }) != "Search" { failures.append("colour-touches-other-icons") }
            let writes = work(host).reduce(0) { $0 + $1.value - (previous[$1.key] ?? 0) }
            if writes != 2 { failures.append("colour-layer-writes") }
            counts.append(["colourChangedIcons":changed.count,"colourLayerWrites":writes])
            remember(host); action("Unrelated"); stage = 4
        case 4:
            checkedWork(host, paints: 0)
            if previous != work(host) { failures.append("unrelated-turn-vector-work") }
            counts.append(["unrelatedLayerWrites":work(host).reduce(0) { $0 + $1.value - (previous[$1.key] ?? 0) }])
            remember(host); action("Disable"); stage = 5
        default:
            checkedWork(host, paints: 1)
            compare(host, pressed: true, disabled: true)
            let changed = work(host).filter { previous[$0.key] != $0.value }.count
            if changed != 1 { failures.append("disabled-touches-other-icons") }
            let writes = work(host).reduce(0) { $0 + $1.value - (previous[$1.key] ?? 0) }
            if writes != 1 { failures.append("disabled-layer-writes") }
            if host.vectorCatalogue?.decodes != 5 { failures.append("geometry-rebuilt") }
            counts.append(["disabledChangedIcons":changed,"disabledLayerWrites":writes]); finish(); return
        }
        poll()
    }
    func argumentStep(_ host: SessionView) {
        switch stage {
        case 0:
            if host.vectorCatalogue?.decodes != 4 { failures.append("selection-record-count") }
            counts.append(["records":host.vectorCatalogue?.decodes ?? -1,"views":icons(host).count])
            frames = icons(host).map { id, view in let r = view.convert(view.bounds, to: host.window); return ["node":id,"site":view.site!,"frame":[r.minX,r.minY,r.width,r.height]] }
            argumentCompare(host, changed: false)
            if CommandLine.arguments.contains("--vector-snapshot") { finish(); return }
            host.overrideUserInterfaceStyle = .dark
        case 1:
            argumentCompare(host, changed: false)
            host.overrideUserInterfaceStyle = .light
        case 2:
            remember(host); action("Change icon")
        case 3:
            checkedWork(host, paints: 1)
            let changed = work(host).filter { previous[$0.key] != $0.value }.count
            let writes = work(host).reduce(0) { $0 + $1.value - (previous[$1.key] ?? 0) }
            if changed != 1 || writes != 2 { failures.append("selection-colour-work") }
            counts.append(["changedIcons":changed,"layerWrites":writes])
            argumentCompare(host, changed: true)
            remember(host); action("Unrelated")
        default:
            checkedWork(host, paints: 0)
            if previous != work(host) { failures.append("selection-unrelated-work") }
            finish(); return
        }
        stage += 1; poll()
    }
    func argumentCompare(_ host: SessionView, changed: Bool) {
        do {
            let data = try Data(contentsOf: Bundle.main.url(forResource:"vector-arguments",withExtension:"json")!)
            let drawings = try JSONSerialization.jsonObject(with:data) as! [[[[Double]]]]
            let views = icons(host)
            guard drawings.count == views.count else { failures.append("selection-reference-count"); return }
            for (index, entry) in views.enumerated() {
                let vector = entry.1.vector!
                let hand = UIView(frame:CGRect(origin:.zero,size:vector.bounds.size))
                for segments in drawings[index] {
                    let path = CGMutablePath()
                    for s in segments {
                        switch Int(s[0]) {
                        case 0: path.move(to:CGPoint(x:s[1],y:s[2]))
                        case 1: path.addLine(to:CGPoint(x:s[1],y:s[2]))
                        case 2: path.addCurve(to:CGPoint(x:s[5],y:s[6]),control1:CGPoint(x:s[1],y:s[2]),control2:CGPoint(x:s[3],y:s[4]))
                        default: path.closeSubpath()
                        }
                    }
                    let layer = CAShapeLayer(); layer.path = path; layer.fillColor = nil
                    layer.strokeColor = (changed && index == 0 ? UIColor.red : UIColor.blue).cgColor; layer.lineWidth = 2
                    hand.layer.addSublayer(layer)
                }
                let actual = pixels(vector), expected = pixels(hand)
                if !vectorPixelsAgree(actual, expected) { failures.append("selection-pixels-\(index)-stage-\(stage)") }
                comparisons += 1
            }
        } catch { failures.append("selection-reference-\(error)") }
    }
    func checkRecordBoundary() {
        do {
            let data = try Data(contentsOf: Bundle.main.url(forResource: "vectors", withExtension: "bin")!)
            for offset in [-1, data.count+1, Int.max] {
                do { _ = try VectorRecord.decode(data, at: offset); failures.append("record-offset-accepted") }
                catch VectorRecordError.truncated { }
            }
            let length = data.withUnsafeBytes { Int(UInt32(littleEndian: $0.loadUnaligned(fromByteOffset: 8, as: UInt32.self))) }
            let (_, end) = try VectorRecord.decode(data, range: 12..<12+length)
            if end != 12+length { failures.append("record-boundary-end") }
            do {
                _ = try VectorRecord.decode(data, range: 12..<12+length-1)
                failures.append("record-read-past-boundary")
            } catch VectorRecordError.truncated { }
        } catch { failures.append("record-boundary-\(error)") }
    }
    func compare(_ host: SessionView, pressed: Bool, disabled: Bool) {
        for (id, wrapper) in icons(host) {
            guard let vector = wrapper.vector, let site = wrapper.site, let record = host.vectorCatalogue?.records[site] else { failures.append("missing-record"); continue }
            let label = record.label ?? ""
            let native = UIView(); native.isAccessibilityElement = !label.isEmpty; native.accessibilityLabel = label; native.accessibilityTraits = .image
            if wrapper.isAccessibilityElement != native.isAccessibilityElement || (!label.isEmpty && (wrapper.accessibilityLabel != native.accessibilityLabel || !wrapper.accessibilityTraits.contains(.image))) { failures.append("accessibility-\(id)") }
            let hand = reference(record, size: vector.bounds.size, dark: host.traitCollection.userInterfaceStyle == .dark, pressed: pressed, disabled: disabled)
            let actual = pixels(vector), expected = pixels(hand)
            if !vectorPixelsAgree(actual, expected) { failures.append("pixels-\(site)-stage-\(stage)") }
            comparisons += 1
        }
    }
    func reference(_ record: VectorRecord, size: CGSize, dark: Bool, pressed: Bool, disabled: Bool) -> UIView {
        let view = UIView(frame: CGRect(origin:.zero,size:size))
        view.overrideUserInterfaceStyle = dark ? .dark : .light
        view.clipsToBounds = true
        let vb = record.viewBox ?? CGRect(origin:.zero,size:size)
        let scale = min(size.width/vb.width,size.height/vb.height)
        let transform = CGAffineTransform(a:scale,b:0,c:0,d:scale,tx:(size.width-vb.width*scale)/2-vb.minX*scale,ty:(size.height-vb.height*scale)/2-vb.minY*scale)
        func colour(_ paint: VectorPaint, _ opacity: CGFloat) -> CGColor? {
            let c: UIColor
            switch paint {
            case .none: return nil
            case .current: c = dark ? .white : .black
            case .row: c = pressed ? .red : .blue
            case let .color(light,darkValue):
                let value = dark ? darkValue : light
                c = UIColor(red:CGFloat(value>>24&255)/255,green:CGFloat(value>>16&255)/255,blue:CGFloat(value>>8&255)/255,alpha:CGFloat(value&255)/255)
            }
            return c.withAlphaComponent(c.cgColor.alpha*opacity).cgColor
        }
        // The fixture has no group opacity; the trial's larger corpus covers that composition.
        for node in record.nodes {
            guard let s = node.shape else { continue }
            let layer = CAShapeLayer(); layer.path = s.path; layer.lineWidth = s.width
            layer.lineCap = s.cap == .round ? .round : s.cap == .square ? .square : .butt
            layer.lineJoin = s.join == .round ? .round : s.join == .bevel ? .bevel : .miter
            layer.fillRule = s.evenOdd ? .evenOdd : .nonZero
            layer.miterLimit = s.miter
            layer.fillColor = colour(s.fill,s.fillOpacity); layer.strokeColor = colour(s.stroke,s.strokeOpacity)
            if record.label == nil, record.rows.count == 1 { layer.fillColor = (disabled ? UIColor(red:128.0/255,green:128.0/255,blue:128.0/255,alpha:1) : UIColor(red:0,green:128.0/255,blue:0,alpha:1)).cgColor }
            layer.setAffineTransform((node.transform ?? .identity).concatenating(transform)); layer.opacity = node.opacity
            view.layer.addSublayer(layer)
        }
        return view
    }
    func pixels(_ view: UIView) -> VectorPixels {
        view.layoutIfNeeded()
        let format = UIGraphicsImageRendererFormat()
        format.scale = 3
        format.opaque = false
        format.preferredRange = .standard
        let image = UIGraphicsImageRenderer(size: view.bounds.size, format: format).image { context in
            view.layer.render(in: context.cgContext)
        }.cgImage!
        precondition(image.bitsPerComponent == 8 && image.bitsPerPixel == 32)
        precondition(image.alphaInfo == .premultipliedFirst || image.alphaInfo == .premultipliedLast)
        let data = image.dataProvider!.data!
        let bytes = Array(UnsafeBufferPointer(start: CFDataGetBytePtr(data), count: CFDataGetLength(data)))
        return VectorPixels(width: image.width, height: image.height, bytesPerRow: image.bytesPerRow, bytes: bytes)
    }
    func finish() {
        let value: [String:Any] = ["comparisons":comparisons,"failures":failures,"counts":counts,"frames":frames]
        do {
            let url = FileManager.default.urls(for:.documentDirectory,in:.userDomainMask)[0].appendingPathComponent("vectors.json")
            try JSONSerialization.data(withJSONObject:value,options:[.sortedKeys]).write(to:url)
        } catch { NSLog("Vector check refused: %@",String(describing:error)) }
    }
}

func vectorPixelsAgree(_ actual: VectorPixels, _ expected: VectorPixels) -> Bool {
    guard actual.width == expected.width, actual.height == expected.height,
          actual.valid, expected.valid else { return false }
    // Both images use the same renderer, so antialiased coverage must also agree.
    let visibleBytes = actual.width * 4
    for y in 0..<actual.height {
        let a = y * actual.bytesPerRow
        let b = y * expected.bytesPerRow
        if !actual.bytes[a..<a + visibleBytes].elementsEqual(expected.bytes[b..<b + visibleBytes]) {
            return false
        }
    }
    return true
}

struct VectorPixels {
    let width: Int
    let height: Int
    let bytesPerRow: Int
    let bytes: [UInt8]

    var valid: Bool {
        width > 0 && height > 0 && width <= bytesPerRow / 4 && height <= bytes.count / bytesPerRow
    }
}
