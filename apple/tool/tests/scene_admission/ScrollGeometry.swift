import UIKit

extension SessionView {
    func scrollGeometry(_ scroll: UIScrollView, marker: UInt32, in window: UIWindow) -> [String: Any] {
        let id = UInt32(scroll.tag)
        guard let snapshot, let (parent, frame) = placement(id) else { return [:] }
        let committed = parent.convert(frame, to: window)
        let offset = scroll.contentOffset
        func insets(_ value: UIEdgeInsets) -> [CGFloat] {
            [value.top, value.right, value.bottom, value.left]
        }
        var reading: [String: Any] = [
            "window": rect(window.bounds),
            "safeArea": insets(safeAreaInsets),
            "committed": rect(committed),
            "presented": rect(scroll.convert(scroll.bounds, to: window)),
            "offset": [offset.x, offset.y],
            "inset": insets(scroll.contentInset),
            "adjustedInset": insets(scroll.adjustedContentInset),
            "adjustment": scroll.contentInsetAdjustmentBehavior.rawValue,
        ]
        var checked = 0
        var mismatch: [String: Any]?
        func visit(_ id: UInt32, from origin: CGPoint, displacedBy shift: CGPoint) {
            guard let node = snapshot.node(id) else { return }
            let box = node.frame.offsetBy(dx: origin.x, dy: origin.y)
            let actual: CGRect?
            if let view = views[id] {
                actual = view.convert(view.bounds, to: window)
            } else {
#if APPEARANCE
                actual = layers[id].map { $0.convert($0.bounds, to: window.layer) }
#else
                actual = nil
#endif
            }
            if let actual {
                let expected = box.offsetBy(dx: -shift.x, dy: -shift.y)
                let sample: [String: Any] = ["node": id, "committed": rect(box), "presented": rect(actual)]
                if id == marker { reading["marker"] = sample }
                checked += 1
                if mismatch == nil, zip(rect(expected), rect(actual)).contains(where: { abs($0 - $1) > 0.5 }) {
                    mismatch = sample
                }
            }
            let nested = (views[id] as? UIScrollView)?.contentOffset ?? .zero
            let displacement = CGPoint(x: shift.x + nested.x, y: shift.y + nested.y)
            for child in snapshot.children(id) { visit(child, from: box.origin, displacedBy: displacement) }
        }
        for child in snapshot.children(id) { visit(child, from: committed.origin, displacedBy: offset) }
        reading["checked"] = checked
        reading["mismatch"] = mismatch
        return reading
    }
}
