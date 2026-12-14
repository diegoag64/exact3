import Foundation
import UIKit

enum SceneTable { case effect }
enum SceneFlag { static let disabled: UInt32 = 1 << 0 }
struct ExactSceneEffect {
  var opacity: Float = 1
  var interactive: UInt32 = 1
  var disabled_styled: UInt32 = 0
}
struct ExactSceneNode { var flags: UInt32 = 0 }

final class Snapshot {
  var nodes: [UInt32: ExactSceneNode] = [:]
  var effects: [UInt32: ExactSceneEffect] = [:]
  var inertNodes: Set<UInt32> = []
  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func inert(_ id: UInt32) -> Bool { inertNodes.contains(id) }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    effects[id] as? T
  }
}

func nativeSearchField(_ view: UIView?) -> Bool { view is UISearchTextField }
func applyTextAreaGate(_: SessionView, _: UIView, enabled: Bool, node: ExactSceneNode) {}

final class SceneBox: UIView { weak var host: SessionView? }
final class SceneScroll: UIScrollView { weak var host: SessionView? }

final class SessionView: UIView {
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: UIView] = [:]
  var layers: [UInt32: CALayer] = [:]
  func isNonInteractiveTextView(_ view: UIView) -> Bool { view is UILabel }
}

@main
@MainActor
struct NativeAppearanceMain {
  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func main() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
    let s = host.snapshot!

    // Present node 1: interactive enabled box with pointer-events: none wrapper node 2.
    s.nodes[1] = ExactSceneNode(flags: 0)
    s.effects[1] = ExactSceneEffect(opacity: 1, interactive: 1, disabled_styled: 0)
    let box1 = SceneBox(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
    box1.host = host
    box1.tag = 1
    host.views[1] = box1
    host.addSubview(box1)
    check(cssCanTraverse(box1) == true, "present interactive node must traverse")
    check(cssCanReceive(box1) == true, "present interactive node must receive")

    // Departing/stale view: still referenced in views[id], but node was removed from snapshot!
    s.nodes[2] = nil
    s.effects[2] = ExactSceneEffect(opacity: 1, interactive: 0, disabled_styled: 0)
    let departingTraverse = SceneBox(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
    departingTraverse.host = host
    departingTraverse.tag = 2
    departingTraverse.isUserInteractionEnabled = false
    host.views[2] = departingTraverse
    host.addSubview(departingTraverse)

    let traverseResult = cssCanTraverse(departingTraverse)
    check(
      traverseResult == false,
      "removed node must return false from cssCanTraverse instead of crashing")

    s.nodes[3] = nil
    s.effects[3] = ExactSceneEffect(opacity: 1, interactive: 1, disabled_styled: 0)
    let departingReceive = SceneBox(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
    departingReceive.host = host
    departingReceive.tag = 3
    host.views[3] = departingReceive
    host.addSubview(departingReceive)

    let receiveResult = cssCanReceive(departingReceive)
    check(
      receiveResult == false,
      "removed node must return false from cssCanReceive instead of crashing")

    // The navigation header covers its document subtree. Only the search gate
    // can disable the editor, even when a bound edit touches its appearance.
    let bar = UISearchBar()
    let editor = bar.searchTextField
    s.nodes[4] = ExactSceneNode()
    s.inertNodes.insert(4)
    host.views[4] = editor
    host.applyNativeAppearances([4], [])
    check(editor.isUserInteractionEnabled, "header search lost interaction after an edit")
    editor.isEnabled = false
    s.inertNodes.remove(4)
    host.applyNativeAppearances([4], [4])
    check(!editor.isEnabled, "appearance overrode the disabled search gate")

    let ordinary = UITextField()
    s.nodes[5] = ExactSceneNode()
    s.inertNodes.insert(5)
    host.views[5] = ordinary
    host.applyNativeAppearances([5], [])
    check(!ordinary.isUserInteractionEnabled, "an inert document field accepted interaction")

    print("NATIVE_APPEARANCE_SAFE_NODE_PASSED")
    exit(0)
  }
}
