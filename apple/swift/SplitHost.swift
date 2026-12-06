import UIKit

/// Instance-owned adaptive multi-column split presenter (`LLP 1212.000` D2; `P9`).
@MainActor
final class SplitHost {
  private var columnNavs: [UInt64: UINavigationController] = [:]
  private let defaultSidebarWidth: CGFloat = 320

  private func key(_ outlet: UInt32, _ column: UInt32) -> UInt64 {
    (UInt64(outlet) << 8) | UInt64(column)
  }

  func syncColumns(
    _ view: SessionView,
    outlet: UInt32,
    entries: [ExactSceneEntry],
    buildController: (ExactSceneEntry) -> UIViewController
  ) -> Bool {
    guard (entries.map(\.column).max() ?? 0) > 0 else {
      teardownSecondaryColumns(outlet: outlet)
      return false
    }
    var grouped: [UInt32: [UIViewController]] = [:]
    for entry in entries { grouped[entry.column, default: []].append(buildController(entry)) }
    let activeCols = grouped.keys.sorted()
    for existing in Array(columnNavs.keys)
    where (existing >> 8) == UInt64(outlet) && !activeCols.contains(UInt32(existing & 0xff)) {
      removeNav(forKey: existing)
    }
    let totalWidth = view.bounds.width
    let fixedCount = max(0, activeCols.count - 1)
    let colWidth = min(defaultSidebarWidth, totalWidth / CGFloat(max(activeCols.count, 1)))
    var x: CGFloat = 0
    for (idx, col) in activeCols.enumerated() {
      let width = idx < fixedCount ? colWidth : max(0, totalWidth - x)
      let frame = CGRect(x: x, y: 0, width: width, height: view.bounds.height)
      x += width
      let stack = grouped[col] ?? []
      let nav: UINavigationController
      if col == 0, let primary = view.navigation[outlet] {
        nav = primary
      } else {
        let k = key(outlet, col)
        nav = columnNavs[k] ?? makeNav(view: view, frame: frame)
        columnNavs[k] = nav
      }
      nav.view.frame = frame
      if nav.viewControllers != stack { nav.setViewControllers(stack, animated: false) }
      nav.view.layoutIfNeeded()
    }
    return true
  }

  func teardownSecondaryColumns(outlet: UInt32) {
    for k in Array(columnNavs.keys) where (k >> 8) == UInt64(outlet) { removeNav(forKey: k) }
  }

  private func makeNav(view: SessionView, frame: CGRect) -> UINavigationController {
    let nav = UINavigationController()
    nav.delegate = view
    view.hostViewController()?.addChild(nav)
    view.addSubview(nav.view)
    nav.view.frame = frame
    nav.didMove(toParent: nav.parent)
    return nav
  }

  private func removeNav(forKey k: UInt64) {
    guard let nav = columnNavs.removeValue(forKey: k) else { return }
    nav.willMove(toParent: nil)
    nav.view.removeFromSuperview()
    nav.removeFromParent()
  }
}
