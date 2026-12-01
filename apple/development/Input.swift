import UIKit
func pointPress(_ control: UIControl, in window: UIWindow) throws {
    guard control.window === window, let centre = visibleCentre(control) else { throw NSError(domain: "press node \(control.tag) has no visible centre; uncover it, select its tab or scroll it into view", code: 1) }
    let hit = window.hitTest(centre, with: nil)
    guard hit === control else { throw NSError(domain: "point press hits \(hit.map { String(describing: type(of: $0)) } ?? "none") instead of node \(control.tag)", code: 1) }
    control.sendActions(for: control.allControlEvents.contains(.touchUpInside) ? .touchUpInside : .primaryActionTriggered)
}

func pointHits(_ view: UIView, in window: UIWindow?) -> Bool {
    guard let window, view.window === window, let centre = visibleCentre(view),
          let hit = window.hitTest(centre, with: nil) else { return false }
    return hit === view || hit.isDescendant(of: view)
}
#if RESIDENT
  final class HostWitness {
    private let path = argument("--host-witness")
    var count: UInt64 = 0
    init() { write() }
    func delivered() {
      count += 1
      write()
    }
    private func write() {
      guard let path else { return }
      do { try String(count).write(toFile: path, atomically: true, encoding: .utf8) } catch {
        fatalError("write UIKit witness: \(error)")
      }
    }
  }
#endif
