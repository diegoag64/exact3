import UIKit
// A scroll view's offset is an input the engine reads (LLP 1172.005 E6): at most one report a
// frame for each scroller, its newest offset, posted through the session's queue before the
// run loop sleeps. The engine's list decides its window and edges from it; UIKit keeps its own
// scrolling, deceleration and rubber-banding, and nothing here moves a scroll view.
final class ScrollReports {
    var pending: [UInt32: Double] = [:]
    var observer: CFRunLoopObserver?
    var posted = 0
}
/// A scroll view's offset and largest offset along its main axis, insets included.
func mainAxis(_ s: UIScrollView) -> (offset: Double, maximum: Double, across: Bool) {
    let i = s.adjustedContentInset
    let across = s.contentSize.width > s.bounds.width && s.contentSize.height <= s.bounds.height
    let (offset, extent, port) = across ? (s.contentOffset.x + i.left, s.contentSize.width + i.left + i.right, s.bounds.width)
        : (s.contentOffset.y + i.top, s.contentSize.height + i.top + i.bottom, s.bounds.height)
    return (Double(offset), Double(max(0, extent - port)), across)
}
extension SessionView: UIScrollViewDelegate {
    func scrollViewDidScroll(_ scroll: UIScrollView) {
        let id = UInt32(clamping: scroll.tag)
        guard views[id] === scroll else { return }
        reports.pending[id] = mainAxis(scroll).offset
        guard reports.observer == nil else { return }
        let observer = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue, false, CFIndex.max - 2) { [weak self] _, _ in self?.flushReports() }
        reports.observer = observer
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
    }
    func flushReports() {
        if let observer = reports.observer { CFRunLoopObserverInvalidate(observer) }
        reports.observer = nil
        let pending = reports.pending; reports.pending = [:]
        guard let session = session, let snapshot = snapshot else { return }
        for (id, offset) in pending.sorted(by: { $0.key < $1.key }) {
            guard let n = snapshot.node(id) else { continue }
            var target = ExactSceneTarget(revision: snapshot.header.revision, node: id, generation: n.generation)
#if DEVELOPMENT
            if seeded("reports-only-at-end"), let scroll = views[id] as? UIScrollView, offset < mainAxis(scroll).maximum - 0.5 { continue }
            if seeded("reports-reset-offset") { reports.posted += 1; _ = exact_session_scrolled(session, snapshot.header.session, &target, 0) }
#endif
            reports.posted += 1
#if RESIDENT
            let accepted = argument("--host-seed") == "uses-core-scroll-target" ? exact_session_scrolled(session, snapshot.header.session, &target, offset) : exact_host_scrolled(session, snapshot.header.session, &target, offset)
#else
            let accepted = exact_session_scrolled(session, snapshot.header.session, &target, offset)
#endif
            if !accepted { refuse(sessionError()) }
        }
        take()
    }
}
