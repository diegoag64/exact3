import UIKit
final class ReferenceSnap:NSObject,UIScrollViewDelegate {
    var mode=0
    func scrollViewWillEndDragging(_ scrollView:UIScrollView,withVelocity velocity:CGPoint,targetContentOffset:UnsafeMutablePointer<CGPoint>){
        if mode==2{return}
        let projected=targetContentOffset.pointee.x
        let candidates:[CGFloat]=[0,min(300,max(200,projected)),600]
        var nearest=candidates[0]
        for p in candidates.dropFirst() {if abs(p-projected)<abs(nearest-projected) || (abs(p-projected)==abs(nearest-projected) && p<nearest){nearest=p}}
        if mode==0 || abs(nearest-projected)<=100 {targetContentOffset.pointee.x=nearest}
    }
}
final class AppearanceChecks {
    weak var host:SessionView?
    var stage=0,comparisons=0,failures:[String]=[],ticks=0
    var paintRevision: UInt64?, lightBorders: [String: [Int]] = [:], paintTicks = 0
    let reference=UIScrollView(frame:CGRect(x:0,y:0,width:300,height:100)),snap=ReferenceSnap()
    init(_ host: SessionView) {
        self.host = host
        reference.contentSize = CGSize(width: 900, height: 100)
        reference.delegate = snap
#if DEVELOPMENT
        if host.seeded("delays-paint-frame") || host.seeded("withholds-paint-frame") {
            host.layer.isHidden = true
        }
#endif
        DispatchQueue.main.async { self.next() }
    }
    func check(_ test:Bool,_ name:String){comparisons += 1;if !test{failures.append("stage \(stage) \(name)")}}
    func view(_ label:String)->UIView? {host?.views.values.first(where:{$0.accessibilityLabel==label && !($0 is UILabel)})}
    func button(_ label:String)->UIControl? {host?.views.values.compactMap{$0 as? UIControl}.first(where:{$0.accessibilityLabel==label})}
    func hit(_ button:UIControl)->Bool {
        guard let window=host?.window else{return false};let r=button.convert(button.bounds,to:window)
        let result=window.hitTest(CGPoint(x:r.midX,y:r.midY),with:nil)
        return result === button || result?.isDescendant(of:button)==true
    }
    func colour(_ c:UIColor?,_ traits:UITraitCollection)->[CGFloat]? {
        guard let c=c?.resolvedColor(with:traits) else{return nil};var r:CGFloat=0,g:CGFloat=0,b:CGFloat=0,a:CGFloat=0
        guard c.getRed(&r,green:&g,blue:&b,alpha:&a) else{return nil};return [r,g,b,a]
    }
    func next(){
        guard let host=host else{return}
        if host.snapshot==nil || host.acknowledgement != nil {ticks += 1;if ticks>100{check(false,"did not settle");finish();return};DispatchQueue.main.asyncAfter(deadline:.now()+0.05){self.next()};return}
        ticks=0
        if CommandLine.arguments.contains("--paint-dark") {
            readPaintColours(host)
            return
        }
        if CommandLine.arguments.contains("--paint-census") {
            readPaint(host)
            return
        }
#if HOVER
        if CommandLine.arguments.contains("--appearance-hover") {
            for (name, expected) in [("Enabled hover", true), ("Blocked hover", false),
                                     ("Disabled hover", false), ("Plain label", false)] {
                let label = host.views.values.compactMap { $0 as? UILabel }.first { $0.text == name }
                check(label?.isUserInteractionEnabled == expected, name)
            }
            finish()
            return
        }
#endif
        let expectedAlpha:CGFloat=[0,0.5,1][stage]
        let fade=UIView();fade.alpha=expectedAlpha
        check(view("Fade")?.alpha==fade.alpha,"alpha")
        if let transparent=button("Transparent hit") {check(hit(transparent),"opacity changes hit testing")}else{check(false,"transparent control missing")}
        check(view("Blocked")?.isUserInteractionEnabled==false,"parent pointer gate")
        if let blocked=button("Inherited none") {check(!blocked.isUserInteractionEnabled,"inherited pointer gate");check(!hit(blocked),"inherited pointer hit")}else{check(false,"blocked control missing")}
        if let restored=button("Restored auto") {check(restored.isUserInteractionEnabled,"auto restores interaction");check(hit(restored),"auto restores hit")}else{check(false,"restored control missing")}
        let disabledTitle = "Authored disabled"
        if let actual = button(disabledTitle),
           !host.seeded("css-disabled-requires-button") || actual is UIButton {
            let expected=UIButton(type:.custom);let disabled=stage != 1
            expected.isEnabled = !disabled;expected.alpha=disabled ? 0.4 : 1
            expected.setTitleColor(disabled ? .red : .blue,for:.normal);expected.setTitleColor(disabled ? .red : .blue,for:.disabled)
            let native = actual as? UIButton
            let label = actual.subviews.compactMap { $0 as? UILabel }.first { $0.text == disabledTitle }
            if native == nil && disabled && host.seeded("css-disabled-dims") { actual.alpha *= 0.5 }
            check(actual.isEnabled==expected.isEnabled,"disabled state");check(abs(actual.alpha-expected.alpha)<0.000001,"disabled alpha")
            let a=colour(native?.currentTitleColor ?? label?.textColor,host.traitCollection),b=colour(expected.currentTitleColor,host.traitCollection)
            check(a != nil && b != nil && zip(a!,b!).allSatisfy{abs($0-$1)<0.000001},"authored disabled ink")
            if let native {
                check(!native.adjustsImageWhenDisabled, "automatic image dimming")
            } else {
                check(actual.accessibilityTraits.contains(.notEnabled) == !expected.isEnabled, "disabled accessibility")
            }
        }else{check(false,"disabled control missing")}
#if SNAP
        if let scroll=host.views.values.compactMap({$0 as? UIScrollView}).first {
            check(scroll.delegate === host,"snap delegate attached");check(!scroll.isPagingEnabled,"variable positions use the delegate")
            check(abs(scroll.contentSize.width-900)<0.5,"scroll extent")
            snap.mode=stage
            for x:CGFloat in [0,90,150,240,280,350,450,550,600] {
                var actual=CGPoint(x:x,y:0),expected=actual
                host.scrollViewWillEndDragging(scroll,withVelocity:.zero,targetContentOffset:&actual)
                reference.delegate?.scrollViewWillEndDragging?(reference,withVelocity:.zero,targetContentOffset:&expected)
                check(abs(actual.x-expected.x)<0.000001 && actual.y==expected.y,"snap at \(x): \(actual.x) expected \(expected.x)")
            }
        }else{check(false,"scroll missing")}
#endif
        if stage<2 {
            button("Toggle disabled")?.sendActions(for:.touchUpInside)
            button("Advance")?.sendActions(for:.touchUpInside)
            stage += 1;DispatchQueue.main.asyncAfter(deadline:.now()+0.15){self.next()}
        }else{finish()}
    }
    func readPaintColours(_ host: SessionView) {
        guard let snapshot = host.snapshot else { return }
        let revision = snapshot.header.revision
        if paintRevision == revision {
            paintTicks += 1
            if paintTicks >= 100 { check(false, "paint colour revision did not settle"); finish(); return }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.next() }
            return
        }
        var borders: [String: [Int]] = [:]
        for id in snapshot.all {
            let name = snapshot.name(id)
            guard name == "Uniform border" || name == "Separator",
                  let layer = host.layers[id],
                  let ink = layer.borderColor ?? layer.sublayers?.first?.backgroundColor,
                  let rgba = colour(UIColor(cgColor: ink), host.traitCollection) else { continue }
            borders[name] = rgba.map { Int(($0 * 255).rounded()) }
        }
        if paintRevision == nil {
            paintRevision = revision
            lightBorders = borders
            guard let toggle = button("Dark paint") else { check(false, "paint scheme button missing"); finish(); return }
            toggle.sendActions(for: .touchUpInside)
            DispatchQueue.main.async { self.next() }
            return
        }
        writePaint(["light": lightBorders, "dark": borders, "refusal": host.failure?.text ?? ""])
    }
    func readPaint(_ host: SessionView) {
        guard let snapshot = host.snapshot, let window = host.window else {
            check(false, "paint did not mount")
            finish()
            return
        }
        var kinds: [String: Any] = [:]
#if DEVELOPMENT
        let start = CACurrentMediaTime()
        var repeated: [UInt32] = []
#endif
        for id in snapshot.all {
            let name = snapshot.name(id)
            let mounted = name == "Clipped content" ? host.views[id]?.layer : host.layers[id]
            if let layer = mounted,
               !name.isEmpty, layer.superlayer != nil {
                // CSS admits a 16-point box for these borders. Exercise a smaller scene box.
                if name == "Overlapping square bands", let paint: ExactScenePaint = snapshot.row(id, .paint) {
                    CATransaction.begin(); CATransaction.setDisableActions(true)
                    var frame = layer.frame; frame.size.height = 10; layer.frame = frame
                    host.paint(paint, frame.size, on: layer)
                    CATransaction.commit()
                }
                let frame = layer.convert(layer.bounds, to: window.layer)
                let coordinates = [frame.minX, frame.minY, frame.width, frame.height].map(Double.init)
                var reading: [String: Any] = ["frame": coordinates]
#if DEVELOPMENT
                if host.seeded("adds-plain-paint-sublayer"),
                   ["Plain", "Uniform border", "Separator"].contains(name) { layer.addSublayer(CALayer()) }
                reading["counts"] = host.paintCensus([layer])
                if name.hasPrefix("Repeated separator ") { repeated.append(id); continue }
#endif
                kinds[name] = reading
            }
        }
        var report: [String: Any] = ["kinds": kinds, "scale": window.screen.scale,
                                     "refusal": host.failure?.text ?? ""]
#if DEVELOPMENT
        report["counts"] = host.paintCensus([window.layer])
        report["milliseconds"] = (CACurrentMediaTime() - start) * 1000
        func mountedPaintLayers() -> [[CALayer]] {
            repeated.map { id in
                guard let layer = host.layers[id], layer.superlayer != nil else { return [] }
                return host.paintLayers([layer])
            }
        }
        report["restyles"] = [1, 8].map { count -> [String: Any] in
            let previous = mountedPaintLayers()
            let started = CACurrentMediaTime()
            for id in repeated.prefix(count) {
                host.style(id)
                if host.seeded("replaces-mounted-paint-root"), let original = host.layers[id],
                   let parent = original.superlayer {
                    let replacement = CALayer()
                    replacement.frame = original.frame
                    replacement.sublayers = original.sublayers
                    parent.replaceSublayer(original, with: replacement)
                    host.layers[id] = replacement
                }
            }
            let milliseconds = (CACurrentMediaTime() - started) * 1000
            let next = mountedPaintLayers()
            let allocated = zip(previous, next).map { old, new in
                new.filter { layer in !old.contains(where: { $0 === layer }) }.count
            }
            let preserved = zip(previous, next).map { old, new in
                !old.isEmpty && old.count == new.count && zip(old, new).allSatisfy { $0 === $1 }
            }
            return ["changed": min(count, repeated.count), "milliseconds": milliseconds,
                    "allocated": allocated, "preserved": preserved]
        }
#endif
#if DEVELOPMENT
        if host.seeded("delays-paint-frame") { releasePaintAfterBlankCapture() }
#endif
        writePaint(report)
    }
#if DEVELOPMENT
    private func releasePaintAfterBlankCapture() {
        guard let host else { return }
        let cue = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("release-paint-frame")
        guard FileManager.default.fileExists(atPath: cue.path) else {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in
                self?.releasePaintAfterBlankCapture()
            }
            return
        }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        host.layer.isHidden = false
        CATransaction.commit()
    }
#endif
    func writePaint(_ report: [String: Any]) {
        let url = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("appearance.json")
        try! JSONSerialization.data(withJSONObject: report).write(to: url, options: .atomic)
    }
    func finish(){let path=FileManager.default.urls(for:.documentDirectory,in:.userDomainMask)[0].appendingPathComponent("appearance.json");try! JSONSerialization.data(withJSONObject:["comparisons":comparisons,"failures":failures]).write(to:path,options:.atomic)}
}

#if APPEARANCE
extension SessionView {
#if DEVELOPMENT
    func paintLayers(_ roots: [CALayer]) -> [CALayer] {
        var pending = roots, result: [CALayer] = [], seen = Set<ObjectIdentifier>()
        while let layer = pending.popLast() {
            guard seen.insert(ObjectIdentifier(layer)).inserted else { continue }
            result.append(layer)
            if let mask = layer.mask { pending.append(mask) }
            pending.append(contentsOf: layer.sublayers ?? [])
        }
        return result
    }

    func paintCensus(_ roots: [CALayer]) -> [String: Int] {
        let painted = Set(layers.values.map(ObjectIdentifier.init))
        let clipped = Set(views.compactMap { (id, view) -> ObjectIdentifier? in
            let clip: ExactSceneClipRect? = snapshot?.row(id, .cliprect)
            return clip.map { _ in ObjectIdentifier(view.layer) }
        })
        var counts = ["painted": 0, "masks": 0, "shapes": 0, "bounds": 0, "clipMasks": 0, "sublayers": 0]
        for layer in paintLayers(roots) {
            let id = ObjectIdentifier(layer)
            if painted.contains(id) {
                counts["painted", default: 0] += 1
                counts["sublayers", default: 0] += layer.sublayers?.count ?? 0
            }
            if layer is CAShapeLayer { counts["shapes", default: 0] += 1 }
            if layer.masksToBounds { counts["bounds", default: 0] += 1 }
            if layer.mask != nil {
                counts["masks", default: 0] += 1
                if clipped.contains(id) { counts["clipMasks", default: 0] += 1 }
            }
        }
        return counts
    }
#endif
}
#endif
