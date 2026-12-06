import UIKit
import UIKit.UIGestureRecognizerSubclass

/// Hybrid UIKit shell over session-scoped Rust `AppleGestureSession` (`LLP 1215.002` D2, P9, P12).
///
/// Runs inside UIKit's native `UIGestureRecognizer` graph so `UIScrollView`,
/// `interactivePopGestureRecognizer`, `UITextField`, and VoiceOver cooperate natively
/// while Rust owns contact arbitration, transfers, velocity-projected detents, and haptics.
@MainActor
final class ExactGestureBridge: UIGestureRecognizer, UIGestureRecognizerDelegate {
  private var session: UnsafeMutableRawPointer?
  private let nodeId: UInt64
  let dsl: String
  private var primaryGestureId: UInt32 = 1
  private var touchIds: [ObjectIdentifier: UInt32] = [:]
  private var nextTouchId: UInt32 = 1
  private let selectionHaptic = UISelectionFeedbackGenerator()
  private let lightHaptic = UIImpactFeedbackGenerator(style: .light)
  private let mediumHaptic = UIImpactFeedbackGenerator(style: .medium)
  private let commitHaptic = UIImpactFeedbackGenerator(style: .rigid)

  init(nodeId: UInt64, dsl: String) {
    self.nodeId = nodeId
    self.dsl = dsl
    super.init(target: nil, action: nil)
    let raw = exact_gesture_session_create()
    self.session = raw
    if let raw {
      var copy = dsl
      let pid = copy.withUTF8 { buf in
        exact_gesture_register_dsl(raw, nodeId, buf.baseAddress, buf.count)
      }
      if pid > 0 { primaryGestureId = pid }
    }
    self.delegate = self
    self.cancelsTouchesInView = false
  }

  static func sync(_ view: UIView, nodeId: UInt64, dsl: String?) {
    let existing = (view.gestureRecognizers ?? []).compactMap { $0 as? ExactGestureBridge }
    if let dsl, existing.count == 1, existing[0].nodeId == nodeId, existing[0].dsl == dsl {
      return
    }
    detach(view)
    if let dsl {
      view.addGestureRecognizer(ExactGestureBridge(nodeId: nodeId, dsl: dsl))
    }
  }

  static func detach(_ view: UIView) {
    for recognizer in view.gestureRecognizers ?? [] {
      guard let bridge = recognizer as? ExactGestureBridge else { continue }
      bridge.close()
      view.removeGestureRecognizer(bridge)
    }
  }

  func close() {
    guard let raw = session else { return }
    session = nil
    exact_gesture_detach_node(raw, nodeId)
    exact_gesture_session_free(raw)
  }

  deinit {
    if let raw = session {
      exact_gesture_session_free(raw)
    }
  }

  private func touchId(for touch: UITouch) -> UInt32 {
    let key = ObjectIdentifier(touch)
    if let existing = touchIds[key] { return existing }
    let id = nextTouchId
    nextTouchId &+= 1
    touchIds[key] = id
    return id
  }

  private func edgeDistances(for point: CGPoint) -> (Double, Double) {
    guard let window = view?.window else { return (.infinity, .infinity) }
    let width = Double(window.bounds.width)
    let left = max(0.0, Double(point.x))
    let right = max(0.0, width - Double(point.x))
    let rtl = view?.effectiveUserInterfaceLayoutDirection == .rightToLeft
    return rtl ? (right, left) : (left, right)
  }

  private func feed(_ touches: Set<UITouch>, phase: UInt32, event: UIEvent?) {
    guard let raw = session else { return }
    let targetWindow = view?.window
    var hit: [UInt64] = [nodeId]
    for touch in touches {
      let id = touchId(for: touch)
      let pt = touch.location(in: targetWindow)
      let (leading, trailing) = phase == 0 ? edgeDistances(for: pt) : (.infinity, .infinity)
      let nextState = hit.withUnsafeBufferPointer { buf in
        exact_gesture_step_pointer(
          raw,
          id,
          phase,
          Double(pt.x),
          Double(pt.y),
          touch.timestamp,
          leading,
          trailing,
          phase == 0 ? buf.baseAddress : nil,
          phase == 0 ? buf.count : 0
        )
      }
      applyState(nextState)
      if phase >= 2 { touchIds.removeValue(forKey: ObjectIdentifier(touch)) }
    }
    drainHaptics(raw)
    _ = event
  }

  private func applyState(_ code: UInt32) {
    switch code {
    case 1: state = .began
    case 2: state = .changed
    case 3: state = .ended
    case 4: state = .cancelled
    default: break
    }
  }

  private func drainHaptics(_ raw: UnsafeMutableRawPointer) {
    var kinds = [UInt32](repeating: 0, count: 8)
    let count = kinds.withUnsafeMutableBufferPointer { buf in
      exact_gesture_take_haptics(raw, buf.baseAddress, buf.count)
    }
    for i in 0..<count {
      switch kinds[i] {
      case 0: selectionHaptic.selectionChanged()
      case 1: lightHaptic.impactOccurred()
      case 2: mediumHaptic.impactOccurred()
      default: commitHaptic.impactOccurred()
      }
    }
  }

  override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
    feed(touches, phase: 0, event: event)
  }

  override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent) {
    feed(touches, phase: 1, event: event)
  }

  override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) {
    feed(touches, phase: 2, event: event)
  }

  override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) {
    feed(touches, phase: 3, event: event)
  }

  override func reset() {
    touchIds.removeAll(keepingCapacity: true)
    super.reset()
  }

  private func scrollAxes(of other: UIGestureRecognizer) -> UInt32 {
    guard let scroll = other.view as? UIScrollView, scroll.panGestureRecognizer === other else {
      return 0
    }
    let h = scroll.contentSize.width > scroll.bounds.width + 0.5
    let v = scroll.contentSize.height > scroll.bounds.height + 0.5
    if h && v { return 3 }
    if h { return 1 }
    if v { return 2 }
    return 0
  }

  func gestureRecognizer(
    _ gestureRecognizer: UIGestureRecognizer,
    shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer
  ) -> Bool {
    guard let raw = session else { return false }
    let axes = scrollAxes(of: other)
    if axes == 0 { return false }
    let mask = exact_gesture_scroll_arbitration(raw, primaryGestureId, axes)
    return (mask & 1) != 0
  }

  func gestureRecognizer(
    _ gestureRecognizer: UIGestureRecognizer,
    shouldRequireFailureOf other: UIGestureRecognizer
  ) -> Bool {
    guard let raw = session else { return false }
    let axes = scrollAxes(of: other)
    if axes == 0 { return false }
    let mask = exact_gesture_scroll_arbitration(raw, primaryGestureId, axes)
    return (mask & 2) != 0
  }

  func gestureRecognizer(
    _ gestureRecognizer: UIGestureRecognizer,
    shouldBeRequiredToFailBy other: UIGestureRecognizer
  ) -> Bool {
    guard let raw = session else { return false }
    let axes = scrollAxes(of: other)
    if axes == 0 { return false }
    let mask = exact_gesture_scroll_arbitration(raw, primaryGestureId, axes)
    return (mask & 4) != 0
  }
}
