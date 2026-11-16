import UIKit

func backElement(_ host: SessionView, _ nav: UINavigationController) throws -> NSObject {
    guard nav.viewControllers.count > 1 else { throw NSError(domain: "Back requires a previous controller", code: 1) }
    let bar = nav.navigationBar.convert(nav.navigationBar.bounds, to: nil)
    guard let back = windowElements(host, root: nav.navigationBar).first(where: {
        $0.accessibilityTraits.contains(.button) && bar.intersects($0.accessibilityFrame)
    }) else { throw NSError(domain: "pushed entry has no accessible Back", code: 1) }
    return back
}
func backHit(_ host: SessionView, _ nav: UINavigationController) throws -> UIControl {
    let element = try backElement(host, nav), frame = element.accessibilityFrame
    guard let window = host.window, !frame.isEmpty else { throw NSError(domain: "Back has no hittable frame", code: 1) }
    let point = window.convert(CGPoint(x: frame.midX, y: frame.midY), from: nil)
    var view = window.hitTest(point, with: nil)
    while let at = view, !(at is UIControl), at !== nav.navigationBar { view = at.superview }
    guard let control = view as? UIControl, control.isDescendant(of: nav.navigationBar), control.isEnabled else {
        throw NSError(domain: "Back element is not hittable at its accessibility centre \(point), hit \(String(describing: view))", code: 1)
    }
    return control
}
func pressBack(_ host: SessionView, _ nav: UINavigationController) throws {
    let control = try backHit(host, nav)
    guard control.allControlEvents.contains(.touchUpInside) || control.allControlEvents.contains(.primaryActionTriggered) else {
        throw NSError(domain: "Back hit has no press action", code: 1)
    }
    control.sendActions(for: control.allControlEvents.contains(.touchUpInside) ? .touchUpInside : .primaryActionTriggered)
}
func backSeed(_ host: SessionView, _ nav: UINavigationController) {
    guard nav.viewControllers.count > 1 else { return }
    switch host.seed {
    case "back-hidden": nav.topViewController?.navigationItem.hidesBackButton = true
    case "back-inaccessible": nav.navigationBar.accessibilityElementsHidden = true
    case "back-unhittable": nav.navigationBar.isUserInteractionEnabled = false
    default: break
    }
}

// A live non-entry child paints above its outlet's stack and may cover the bar.
func backCoveredByScene(_ host: SessionView, _ nav: UINavigationController) -> Bool {
    guard let element=try? backElement(host,nav),let window=host.window,let snapshot=host.snapshot else {return false}
    let frame=element.accessibilityFrame, point=window.convert(CGPoint(x:frame.midX,y:frame.midY),from:nil)
    guard let hit=window.hitTest(point,with:nil) as? UIControl else {return false}
    let id=UInt32(clamping:hit.tag)
    guard host.views[id] === hit, !snapshot.inert(id) else {return false}
    var at=Int64(id)
    while at>=0 {if snapshot.entries.contains(where:{Int64($0.node)==at}) {return false};at=snapshot.parent(at)}
    return true
}
