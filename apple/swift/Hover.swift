import UIKit

final class SceneHover: UIHoverGestureRecognizer {
  weak var host: SessionView?
  var entered = false
}

extension SessionView {
  func resetRecycledHover(_ view: UIView) {
    for case let hover as SceneHover in view.gestureRecognizers ?? [] {
      hover.entered = false
      hover.isEnabled = false
      hover.isEnabled = true
    }
  }

  func updateHover(_ view: UIView, _ node: ExactSceneNode) {
    let existing = view.gestureRecognizers?.first { $0 is SceneHover }
    if node.flags & SceneFlag.nativeHover == 0 {
      if let existing { view.removeGestureRecognizer(existing) }
    } else if existing == nil {
      let hover = SceneHover(target: self, action: #selector(hoverChanged(_:)))
      hover.host = self
      hover.cancelsTouchesInView = false
      view.addGestureRecognizer(hover)
    }
  }

  @objc private func hoverChanged(_ sample: SceneHover) {
    switch sample.state {
    case .began where !sample.entered:
      if let view = sample.view { sample.entered = deliverHover(view, entered: true) }
    case .ended, .cancelled:
      let entered = sample.entered
      sample.entered = false
      if entered, let view = sample.view { _ = deliverHover(view, entered: false) }
    default:
      break
    }
  }

  @discardableResult func deliverHover(_ view: UIView, entered: Bool) -> Bool {
    guard let id = UInt32(exactly: view.tag), views[id] === view,
      let snapshot, let node = snapshot.node(id), !snapshot.inert(id),
      node.flags & (SceneFlag.disabled | SceneFlag.nativeHover) == SceneFlag.nativeHover,
      let target = snapshot.nativeTarget(id)
    else { return false }
    return nativeInput(target, entered ? .hoverenter : .hoverleave)
  }
}
