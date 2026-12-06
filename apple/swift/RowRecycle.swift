import UIKit

typealias RowRecyclePlan = [(old: UInt32, new: UInt32)]
typealias RecycledViews = [(new: UInt32, view: UIView?, layer: CALayer?)]

extension SessionView {
  func prepareRowRecycle(_ snapshot: Snapshot, _ revision: Revision, _ removed: [UInt32])
    -> RowRecyclePlan
  {
    guard revision.header.whole == 0, !revision.replaces.isEmpty, !removed.isEmpty else {
      return []
    }
    let gone = Set(removed)
    var rows: [UInt32: ExactSceneNode] = [:]
    rows.reserveCapacity(revision.nodes.count)
    // Two records for one node: the snapshot refuses the revision before any view moves.
    for n in revision.nodes where rows.updateValue(n, forKey: n.node) != nil { return [] }
    let shapeFlags = rowRecycleShapeFlags()
    func children(_ n: ExactSceneNode) -> Slice<UnsafeBufferPointer<UInt32>>? {
      let start = Int(n.children_offset)
      let end = start + Int(n.children_count)
      return end <= revision.children.count ? revision.children[start..<end] : nil
    }
    var seenOld = Set<UInt32>()
    var seenNew = Set<UInt32>()
    var result: RowRecyclePlan = []
    func walk(_ old: UInt32, _ new: UInt32, _ pairs: inout RowRecyclePlan) -> Bool {
      guard seenOld.insert(old).inserted, seenNew.insert(new).inserted,
        gone.contains(old), let a = snapshot.node(old), let b = rows[new]
      else { return false }
      if let existing = snapshot.node(new) {
        guard gone.contains(new), existing.generation != b.generation else { return false }
      }
      let oldChildren = snapshot.children(old)
      guard let newChildren = children(b), a.kind == b.kind, a.tier == b.tier,
        oldChildren.count == newChildren.count,
        (a.flags ^ b.flags) & shapeFlags == 0
      else { return false }
      pairs.append((old, new))
      for (x, y) in zip(oldChildren, newChildren) {
        if !walk(x, y, &pairs) { return false }
      }
      return true
    }
    for pair in revision.replaces {
      var pairs: RowRecyclePlan = []
      if walk(pair.from, pair.node, &pairs) { result += pairs }
    }
    return result
  }

  func detachRecycledViews(_ pairs: RowRecyclePlan) -> RecycledViews {
    guard !pairs.isEmpty else { return [] }
    var detached: RecycledViews = []
    detached.reserveCapacity(pairs.count)
    for (old, new) in pairs {
      var keptView: UIView?
      if let view = views[old] {
        views.removeValue(forKey: old)
        if let control = view as? UIControl {
          if control.isTracking { control.cancelTracking(with: nil) }
          control.isHighlighted = false
          control.isSelected = false
        }
        view.accessibilityIdentifier = nil
        view.accessibilityElements = nil
        if #available(iOS 17.0, *) { view.automationElements = nil }
        resetRecycledAccess(old, view)
        resetRecycledImage(old, view)
        resetRecycledHover(view)
        resetRecycledScroll(old, view)
        resetRecycledColourScope(old, view)
        resetRecycledButton(view)
        resetRecycledGesture(view)
        keptView = view
      }
      let keptLayer = detachRecycledLayer(old)
      if keptView != nil || keptLayer != nil {
        detached.append((new, keptView, keptLayer))
      }
    }
    return detached
  }

  func adoptRecycledViews(_ detached: RecycledViews) {
    for (new, view, layer) in detached {
      if let view {
        views[new] = view
        view.tag = Int(new)
        adoptRecycledTestIdentifier(new, view)
        worked("recycled", new)
      }
      if let layer { adoptRecycledLayer(new, layer) }
    }
  }
}
