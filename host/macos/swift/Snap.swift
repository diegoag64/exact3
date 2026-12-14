// A snap area can move between scroll views without changing its node.
// Keep the last owner so a removal or move touches only its previous group.
struct MacSnapAreas {
  private var owner: [UInt32: UInt32] = [:]
  private var groups: [UInt32: [UInt32: ExactSceneSnapArea]] = [:]

  private mutating func remove(_ node: UInt32) {
    guard let id = owner.removeValue(forKey: node) else { return }
    groups[id]?.removeValue(forKey: node)
    if groups[id]?.isEmpty == true { groups.removeValue(forKey: id) }
  }

  mutating func apply(_ revision: Revision) {
    if revision.header.whole != 0 {
      self = Self()
    } else if !owner.isEmpty {
      for removal in revision.removals
      where removal.table == SceneTable.snaparea.rawValue
        || removal.table == SceneTable.node.rawValue
      {
        remove(UInt32(truncatingIfNeeded: removal.key))
      }
    }
    for area in revision.snapareas {
      if owner[area.node] != area.owner {
        remove(area.node)
        owner[area.node] = area.owner
      }
      groups[area.owner, default: [:]][area.node] = area
    }
  }

  func target(_ id: UInt32, _ port: ExactSceneSnapPort, _ range: CGRect, _ proposed: CGPoint)
    -> CGPoint
  {
    guard let areas = groups[id] else { return proposed }
    func axis(_ vertical: Bool, _ projected: CGFloat) -> CGFloat {
      let bit: UInt32 = vertical ? 2 : 1
      guard port.axes & bit != 0 else { return projected }
      let maximum = vertical ? range.height : range.width
      var nearest = projected
      var distance = CGFloat.infinity
      for area in areas.values where area.axes & bit != 0 {
        let from = max(0, min(maximum, CGFloat(vertical ? area.y_from : area.x_from)))
        let to = max(from, min(maximum, CGFloat(vertical ? area.y_to : area.x_to)))
        let candidate = min(to, max(from, projected))
        let delta = abs(candidate - projected)
        if delta < distance || (delta == distance && candidate < nearest) {
          nearest = candidate
          distance = delta
          if distance == 0 { break }
        }
      }
      let length = CGFloat(vertical ? port.height : port.width)
      return port.mandatory != 0 || distance <= length / 3 ? nearest : projected
    }
    return CGPoint(x: axis(false, proposed.x), y: axis(true, proposed.y))
  }
}

func snapshotSnapPortRow(_ snapshot: Snapshot, _ id: UInt32) -> ExactSceneSnapPort? {
  snapshot.row(id, .snapport)
}

@MainActor func snapMacScrollTarget(
  _ host: SessionView, _ id: UInt32, _ scrollView: NSView, _ proposed: CGPoint
) -> CGPoint {
  guard let scroll = scrollView as? SceneScrollView, let snapshot = host.snapshot,
    let port = snapshotSnapPortRow(snapshot, id)
  else { return proposed }
  return snapshot.snapAreas.target(id, port, scroll.contentView.scrollRange, proposed)
}
