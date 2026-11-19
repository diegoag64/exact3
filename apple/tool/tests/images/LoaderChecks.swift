import UIKit

final class AcceptanceScene: UIResponder, UIWindowSceneDelegate {
    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        (UIApplication.shared.delegate as! ImageAcceptance).begin(scene)
    }
}
@main final class ImageAcceptance: UIResponder, UIApplicationDelegate {
    var window: UIWindow?
    var loader: ImageLoader!
    var views: [SceneImageView] = []
    var failures: [String] = []
    var extra: [SceneImageView] = []
    var base = ""
    var started = CACurrentMediaTime()
    var replacingFailure = false
    var retained: UIImage?
    // The simulator traps an app that does not adopt the scene lifecycle; the window is the scene's.
    func application(_ application: UIApplication, configurationForConnecting session: UISceneSession,
                     options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        let configuration = UISceneConfiguration(name: "Images", sessionRole: session.role)
        configuration.delegateClass = AcceptanceScene.self
        return configuration
    }
    func begin(_ scene: UIWindowScene) {
        let args = CommandLine.arguments
        let base = args[args.firstIndex(of: "--base")! + 1]; self.base = base
        let seed = args[args.firstIndex(of: "--seed")! + 1]
        let controller = UIViewController(); controller.view.backgroundColor = .white
        let window = UIWindow(windowScene: scene); window.rootViewController = controller
        self.window = window; window.makeKeyAndVisible()
        loader = ImageLoader(); loader.seed = seed
        if args.contains("--flights-only") { checkFlights(seed); return }
        for (i, fit) in [1,2,3,4,5,2,2,2,2,2,2,2].enumerated() {
            let view = SceneImageView(frame: CGRect(x: (i % 3) * 100, y: 80 + (i / 3) * 100, width: 80, height: 80))
            controller.view.addSubview(view); views.append(view)
            view.configure(source: base + (i == 11 ? "/slow" : "/image"), kind: 0, fit: UInt32(fit), tint: .red, label: i == 10 ? "" : "photo", loader: loader, seed: seed)
        }
        for (i, item) in [("star.fill", UInt32(2), "symbol"), ("sample", 1, "asset"), (base + "/fail", 0, "failed"), (base + "/fast", 0, "retained"), (base + "/status-image", 0, "status")].enumerated() {
            let view = SceneImageView(frame: CGRect(x: i * 100, y: 500, width: 80, height: 80))
            controller.view.addSubview(view); extra.append(view)
            view.configure(source: item.0, kind: item.1, fit: 5, tint: .red, label: item.2, loader: loader, seed: seed)
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) {
            self.views[11].configure(source: base + "/fast", kind: 0, fit: 2, tint: .red, label: "replacement", loader: self.loader, seed: seed)
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.2) { self.settle(seed) }
    }
    func settle(_ seed: String) {
        if CACurrentMediaTime()-started < 10, views.contains(where: { $0.image == nil }) || extra[1].image == nil || (seed != "image-status-refused" && extra[4].image == nil) {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.settle(seed) }; return
        }
        if !replacingFailure {
            guard extra[3].image != nil else { failures.append("replacement-never-loaded"); finish(seed); return }
            replacingFailure = true; retained = extra[3].image
            extra[3].configure(source: base + "/fail", kind: 0, fit: 5, tint: nil, label: "retained", loader: loader, seed: seed)
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.8) { self.finish(seed) }; return
        }
        finish(seed)
    }
    func checkImageHitOwnership() {
        let frame = CGRect(x: 0, y: 0, width: 80, height: 80), point = CGPoint(x: 40, y: 40)
        let picture = SceneImageView(frame: frame), outside = UIView(frame: frame)
        let outer = UIControl(frame: frame), inner = UIControl(frame: frame)
        picture.isUserInteractionEnabled = true
        outside.addSubview(picture)
        if outside.hitTest(point, with: nil) !== picture { failures.append("standalone-image-hit") }
        outer.addSubview(picture)
        if outer.hitTest(point, with: nil) !== outer { failures.append("picture-steals-control-hit") }
        outer.addSubview(inner)
        inner.addSubview(picture)
        if outer.hitTest(point, with: nil) !== inner { failures.append("inner-control-loses-hit") }
    }
    func finish(_ seed: String) {
        checkImageHitOwnership()
        for (i, view) in views.enumerated() {
            let modes: [UIView.ContentMode] = [.scaleToFill, .scaleAspectFit, .scaleAspectFill, .center, .scaleAspectFit]
            failures += imageFailures(view.readback(), mode: i < 5 ? modes[i] : .scaleAspectFit, clips: i == 2 || i == 3, labelled: i != 10)
            if view.image == nil { failures.append("empty-image") }
            if view.image?.renderingMode != .alwaysOriginal { failures.append("full-colour-tint") }
        }
        if views[11].image?.cgImage?.width != 40 { failures.append("stale-response") }
        if extra[0].image == nil || extra[0].tintColor != .red { failures.append("symbol-tint") }
        if extra[1].image == nil || extra[1].contentMode != .center { failures.append("bundled-asset") }
        if extra[4].image == nil { failures.append("image-status-body") }
        if extra[3].image !== retained { failures.append("failed-replacement-cleared") }
        if extra[2].image != nil || extra[2].frame.size != CGSize(width: 80, height: 80) { failures.append("failed-box") }
        let samples = [pixel(views[1], CGPoint(x:40,y:5)), pixel(views[1], CGPoint(x:40,y:40)), pixel(views[2], CGPoint(x:40,y:5)), pixel(views[2], CGPoint(x:40,y:40))]
        if samples != [[255,255,255,255], [255,0,0,255], [255,0,0,255], [255,0,0,255]] { failures.append("cover-contain-pixels") }
        let cachedStart = CACurrentMediaTime()
        var cached: [SceneImageView] = []
        for _ in 0..<12 {
            let view = SceneImageView(frame: CGRect(x: 0,y: 0,width: 80,height: 80))
            view.configure(source: base + "/image", kind: 0, fit: 2, tint: nil, label: "cached", loader: loader)
            view.layoutIfNeeded(); cached.append(view)
        }
        let cachedMainMs = (CACurrentMediaTime()-cachedStart)*1000
        if cached.filter({ $0.image != nil }).count != 12 { failures.append("cached-screen") }
        var unique: [ObjectIdentifier: Int] = [:]
        for view in views { if let image = view.image, let cg = image.cgImage { unique[ObjectIdentifier(image)] = cg.bytesPerRow * cg.height } }
        let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        let report: [String: Any] = ["failures": failures, "rows": views.map { $0.readback() }, "extras": extra.map { $0.readback() }, "samples": samples, "cachedMainMs": cachedMainMs, "decodedBytes": unique.values.reduce(0,+), "fullSizeBytes": 4000*2000*4, "residentBytes": residentBytes(), "requests": loader.requests, "imageRequests": loader.requestCounts[base + "/image"] ?? 0, "decodeMain": loader.decodeMain, "elapsedMs": (CACurrentMediaTime()-started)*1000]
        try! JSONSerialization.data(withJSONObject: report, options: [.sortedKeys]).write(to: documents.appendingPathComponent("images.json"))
    }
}

func pixel(_ view: UIView, _ at: CGPoint) -> [Int] {
    let format = UIGraphicsImageRendererFormat(); format.scale = 1
    let drawn = UIGraphicsImageRenderer(size: view.bounds.size, format: format).image { ctx in
        UIColor.white.setFill(); ctx.fill(view.bounds); view.layer.render(in: ctx.cgContext)
    }
    var bytes = [UInt8](repeating: 0, count: 4)
    let cg = drawn.cgImage!.cropping(to: CGRect(origin: at,size: CGSize(width: 1,height: 1)))!
    bytes.withUnsafeMutableBytes { buffer in
        let context = CGContext(data: buffer.baseAddress, width: 1,height: 1,bitsPerComponent: 8,bytesPerRow: 4,space: CGColorSpaceCreateDeviceRGB(),bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        context.draw(cg, in: CGRect(x:0,y:0,width:1,height:1))
    }
    return bytes.map(Int.init)
}
func residentBytes() -> UInt64 {
    var info = mach_task_basic_info(), count = mach_msg_type_number_t(MemoryLayout<mach_task_basic_info>.size / MemoryLayout<integer_t>.size)
    let result = withUnsafeMutablePointer(to: &info) { ptr in
        ptr.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { task_info(mach_task_self_, task_flavor_t(MACH_TASK_BASIC_INFO), $0, &count) }
    }
    precondition(result == KERN_SUCCESS)
    return info.resident_size
}

// Decode flights over real HTTP and real decoding, each on its own loader so counts are its own.
final class FlightChecks {
    var failures: [String] = []
    var loaders: [ImageLoader] = []
    var joinedCancelled = 0, joinedDelivered = 0, abandonedDelivered = 0
    var scales: [CGFloat: CGFloat] = [:], cachedScale: CGFloat = 0
    func loader(_ seed: String) -> ImageLoader { let l = ImageLoader(); l.seed = seed; loaders.append(l); return l }
    func start(_ base: String, _ seed: String) {
        let size = CGSize(width: 80, height: 80)
        // A waiter cancelled when the decode starts does not end the flight another joined.
        let joined = loader(seed), url = URL(string: base + "/decode-flight/fast")!
        var ticket: UUID!
        joined.beforeDecode = { [unowned self, unowned joined] _ in
            joined.beforeDecode = nil
            joined.cancel(url, ticket)
            joined.load(url, pixels: size, fit: 2) { _ in self.joinedDelivered += 1 }
        }
        ticket = joined.load(url, pixels: size, fit: 2) { _ in self.joinedCancelled += 1 }
        // A flight whose only waiter cancels decodes and caches nothing.
        let abandoned = loader(seed), gone = URL(string: base + "/decode-abandoned/fast")!
        var cancelled: UUID!
        abandoned.beforeDecode = { [unowned abandoned] _ in abandoned.beforeDecode = nil; abandoned.cancel(gone, cancelled) }
        cancelled = abandoned.load(gone, pixels: size, fit: 2) { _ in self.abandonedDelivered += 1 }
        // Two display scales on one flight are two decodes; each waiter and the cache get their own.
        let scaled = loader(seed), shared = URL(string: base + "/decode-scale/fast")!
        for scale in [CGFloat(2), 3] {
            scaled.load(shared, pixels: size, fit: 4, scale: scale) { [unowned self, unowned scaled] result in
                self.scales[scale] = (try? result.get())?.image.scale ?? 0
                guard self.scales.count == 2 else { return }
                scaled.load(shared, pixels: size, fit: 4, scale: 3) { self.cachedScale = (try? $0.get())?.image.scale ?? 0 }
            }
        }
    }
    var done: Bool { joinedDelivered > 0 && scales.count == 2 }
    func report() -> [String: Any] {
        let (joined, abandoned, scaled) = (loaders[0], loaders[1], loaders[2])
        if joinedCancelled != 0 || joinedDelivered != 1 || joined.requests != 1 || joined.decodes != 1 { failures.append("decode-flight-lifetime") }
        if abandonedDelivered != 0 || abandoned.decodedBytes != 0 || abandoned.decodes != 0 { failures.append("decode-abandoned-work") }
        if scales != [2: 2, 3: 3] || cachedScale != 3 || scaled.requests != 1 || scaled.decodes != 2 { failures.append("decode-scale-key") }
        return ["failures": failures, "imageRequests": joined.requests, "decodes": loaders.map { $0.decodes }, "requests": loaders.map { $0.requests },
                "joined": [joinedCancelled, joinedDelivered], "scales": scales.map { "\($0.key)=\($0.value)" }.sorted(), "cachedScale": cachedScale]
    }
}
extension ImageAcceptance {
    func checkFlights(_ seed: String) {
        let checks = FlightChecks(); checks.start(base, seed)
        func finish() {
            if !checks.done && CACurrentMediaTime()-started < 10 { DispatchQueue.main.asyncAfter(deadline: .now() + 0.05, execute: finish); return }
            // Late deliveries to cancelled or abandoned waiters arrive within this settle.
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
                let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
                try! JSONSerialization.data(withJSONObject: checks.report(), options: [.sortedKeys]).write(to: documents.appendingPathComponent("images.json"))
            }
        }
        finish()
    }
}
