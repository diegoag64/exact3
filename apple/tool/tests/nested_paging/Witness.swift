import UIKit

// The offset leg uses the same native scroll view as the touch leg.
final class PagingWitness {
    private let placement = PlacementWitness()
    private var samples: [[String: Any]] = []
    private var next = 2
    private var frame = 0
    private weak var list: UIScrollView?
    private var firstID: UInt32?
    private var lastRevision: UInt64?
    private var lastOffset: Double?
    private var lastReports = 0

    func read(_ observer: FrameObserver, _ controller: ScreenController) -> Bool {
        guard let mode = argument("--paging") else { return false }
        guard let host = controller.sessions.first, let snapshot = host.snapshot,
              let window = host.window else { return true }
        let texts = host.views.values.compactMap { $0 as? UILabel }
        let scroll = host.views.values.compactMap { $0 as? UIScrollView }.first { $0.window === window }
        let scenario = argument("--placement") ?? "nested"
        guard placement.prepare(host, scroll, scenario) else { return true }
        let route = scroll.flatMap { scroll in
            host.controllers.values.first {
                $0.viewIfLoaded.map { scroll.isDescendant(of: $0) } == true
            }
        }
        if let scroll, firstID == nil {
            list = scroll
            firstID = UInt32(scroll.tag)
        }
        func record(_ step: String) {
            let visible = texts.filter { label in
                guard let scroll, !label.isHidden, label.window === window, label.isDescendant(of: scroll) else { return false }
                return label.convert(label.bounds, to: window).intersects(scroll.convert(scroll.bounds, to: window))
            }.compactMap(\.text).sorted()
            let sample: [String: Any] = [
                "step": step, "revision": snapshot.header.revision, "loading": placement.sawLoading,
                "url": host.session.map { session in stringBytes { exact_session_url(session, $0) } } ?? "",
                "before": placement.resizeBefore, "after": placement.resizeAfter,
                "node": firstID ?? 0, "nodePresent": firstID.flatMap { snapshot.node($0) } != nil,
                "mounted": scroll != nil,
                "sameView": scroll != nil && scroll === list,
                "chromeScroll": route.flatMap { host.chrome(UInt32($0.view.tag))?.scroll } ?? 0,
                "follows": scroll != nil && route?.contentScrollView(for: .top) === scroll,
                "delegate": scroll?.delegate === host, "reports": host.reports.posted,
                "port": scroll.map { Double($0.bounds.height) } ?? 0,
                "viewport": [host.viewport.width, host.viewport.height],
                "labels": texts.compactMap(\.text).filter { $0.hasPrefix("Records:") || $0 == "Loading records" },
                "offset": scroll.map { mainAxis($0).offset } ?? -1,
                "maximum": scroll.map { mainAxis($0).maximum } ?? -1,
                "visibleRows": visible, "refusal": host.failure?.text ?? "",
                "milliseconds": CACurrentMediaTime() * 1000,
            ]
            samples.append(sample)
            do {
                let data = try JSONSerialization.data(withJSONObject: samples)
                try data.write(to: observer.document("paging-\(mode).json"), options: .atomic)
            } catch {
                NSLog("Paging witness refused: %@", String(describing: error))
            }
        }
        frame += 1
        if lastRevision != snapshot.header.revision {
            lastRevision = snapshot.header.revision
            record("presented")
        }
        if let scroll {
            let position = mainAxis(scroll)
            if position.offset != lastOffset && (position.offset >= position.maximum - 0.5
                || (mode == "drag" && lastOffset == 0)) {
                record("native-scroll")
            }
            lastOffset = position.offset
        }
        if host.reports.posted != lastReports {
            lastReports = host.reports.posted
            if mode == "offset" { record("reported") }
        }
        guard mode == "offset", next <= 5, let scroll,
              host.acknowledgement == nil, mainAxis(scroll).maximum > 0,
              texts.contains(where: { $0.text == "Records: \(next)" }),
              frame >= 12 else { return true }
        let maximum = mainAxis(scroll).maximum
        scroll.setContentOffset(CGPoint(x: scroll.contentOffset.x, y: maximum - scroll.adjustedContentInset.top), animated: false)
        record("end-\(next)")
        next += 1
        frame = 0
        return true
    }
}
