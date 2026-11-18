import UIKit
func rect(_ r: CGRect) -> [Double] { [r.minX, r.minY, r.width, r.height].map(Double.init) }
// Writes the tree document after the first content commit. Its launch proxy runs from process
// start to the targetTimestamp of the first display-link callback after that commit: the time
// the system plans to show the next frame, measured inside the process. Whether that frame was
// presented is seen only from outside the process, so the proxy is never a launch measurement.
final class FrameObserver: NSObject {
    weak var controller: ScreenController?
    var link: CADisplayLink?
    var commit: CFRunLoopObserver?
    var proxy: [String: Any] = [:]
    var ticks = 0
    var before: [[String: Any]] = []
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
        data.merge(proxy) { kept, _ in kept }
        do {
            guard !name.contains("/") else { throw NSError(domain: "--tree requires a document filename", code: 1) }
            let bytes = try JSONSerialization.data(withJSONObject: data, options: [.sortedKeys])
            try bytes.write(to: document(name), options: .atomic)
        } catch { NSLog("tree write refused: %@", String(describing: error)) }
    }
}
