import UIKit
func rect(_ r: CGRect) -> [Double] { [r.minX, r.minY, r.width, r.height].map(Double.init) }
#if OBSERVATION
// The tree records the first content commit and the proxy from process start to the first
// display-link target timestamp after it. Measuring presentation requires an outside observer.
final class FrameObserver: NSObject {
    weak var controller: ScreenController?
    var link: CADisplayLink?
    var commit: CFRunLoopObserver?
    var proxy: [String: Any] = [:]
    var ticks = 0
    var before: [[String: Any]] = []
#if SCENE_ADMISSION_ACCEPTANCE
    let sceneAdmission = SceneAdmissionObserver()
#endif
#if NAVIGATION && !RESIDENT
    var walk: [[String: Any]] = [], walkStart = CACurrentMediaTime(), walkKeyboard: WalkKeyboard?, walkNext = 0
#endif
    init(controller: ScreenController) { self.controller = controller }
    deinit {
        link?.invalidate()
        if let commit = commit { CFRunLoopObserverInvalidate(commit) }
    }
    func start() {
        // Core Animation commits in a before-waiting observer; one ordered last runs after it.
        commit = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue,
                                                    false, CFIndex.max) { [weak self] _, _ in
            guard let self = self else { return }
            self.link = CADisplayLink(target: self, selector: #selector(self.frame(_:)))
            self.link?.add(to: .main, forMode: .common)
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), commit, .commonModes)
    }
    func document(_ name: String) -> URL {
        FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0].appendingPathComponent(name)
    }
    @objc func frame(_ link: CADisplayLink) {
        if proxy.isEmpty {
            // targetTimestamp is on the media clock; the offset carries it to the process start's.
            let target = link.targetTimestamp + Date().timeIntervalSince1970 - CACurrentMediaTime()
            proxy = ["processStartUnix": exact_process_start(), "presentTargetUnix": target,
                     "launchProxyMs": (target - exact_process_start()) * 1000,
                     "launchProxyBoundary": "process start to the targetTimestamp of the first display-link callback after the first content commit; in-process proxy"]
        }
        ticks += 1
        // Later ticks give the system time to present before the checks screenshot from outside.
        guard ticks >= 3, let controller = controller, let name = argument("--tree") else { return }
#if NAVIGATION && !RESIDENT
        if navigationWalk(controller) { return }
#endif
#if SCENE_ADMISSION_ACCEPTANCE
        if sceneAdmission.read(self, controller, name) { return }
#endif
        let freeing = CommandLine.arguments.contains("--free-first") && controller.sessions.count == 2
        if freeing && before.isEmpty {
            // Both sessions are written, then held until the check has captured them on screen.
            before = controller.sessions.map { $0.observation() }
            write(name, controller)
        } else if freeing {
            guard FileManager.default.fileExists(atPath: document(name + ".free").path) else { return }
            let first = controller.sessions.removeFirst()
            first.dispose()
            first.removeFromSuperview()
            ticks = 0
        } else {
            link.invalidate()
            self.link = nil
            write(before.isEmpty ? name : "after-" + name, controller)
        }
    }
    func write(_ name: String, _ controller: ScreenController) {
        var data: [String: Any] = [
            "sessions": controller.sessions.map { $0.observation() }, "beforeFree": before,
            "contentArea": rect(controller.view.safeAreaLayoutGuide.layoutFrame),
            "scale": controller.view.window?.screen.scale ?? 1,
        ]
#if NAVIGATION && !RESIDENT
        if !walk.isEmpty { data["walk"] = walk }
#endif
#if SCENE_ADMISSION_ACCEPTANCE
        data.merge(sceneAdmission.observation(controller)) { kept, _ in kept }
#endif
        data.merge(proxy) { kept, _ in kept }
        do {
            guard !name.contains("/") else { throw NSError(domain: "--tree requires a document filename", code: 1) }
            let bytes = try JSONSerialization.data(withJSONObject: data, options: [.sortedKeys])
            try bytes.write(to: document(name), options: .atomic)
        } catch { NSLog("tree write refused: %@", String(describing: error)) }
    }
}
#endif
