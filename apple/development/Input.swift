import UIKit
func pointPress(_ control: UIControl, in window: UIWindow) throws {
    let text = control.subviews.flatMap { $0 is UILabel ? [$0] : $0.subviews }.first { $0 is UILabel && !$0.isHidden } ?? control
    let visible = text.convert(text.bounds, to: window).intersection(window.bounds)
    guard !visible.isEmpty else { throw NSError(domain: "press has no visible centre", code: 1) }
    let point = CGPoint(x: visible.midX, y: visible.midY)
    let hit = window.hitTest(point, with: nil)
    guard hit === control else { throw NSError(domain: "point press hits \(hit.map { String(describing: type(of: $0)) } ?? "none") instead of node \(control.tag)", code: 1) }
    control.sendActions(for: control.allControlEvents.contains(.touchUpInside) ? .touchUpInside : .primaryActionTriggered)
}

