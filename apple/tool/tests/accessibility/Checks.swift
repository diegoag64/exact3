import UIKit

// The product screen's accessibility acceptance (apple/tool/tests/accessibility.rs): after
// the first revision and after each press, the tree UIKit exposes for exact3's screen equals
// the tree of the hand-built screen (Reference.swift) in the same window, and no element that
// shows a node is replaced by a state change. Writes Documents/accessibility.json.

final class AccessibilityChecks {
  weak var host: SessionView?
  var reference: ReferenceScreen?
  var failures: [String] = [], records: [[String: Any]] = []
  var step = 0, attempts = 0, waitingFor: UInt64 = 0
  private let visibilityWork = CommandLine.arguments.contains("--visibility-work")
  private let visibilityResize = CommandLine.arguments.contains("--visibility-resize")
  private var visibilityStarted = 0.0
  /// Each press, by the name of the control pressed: tab, check, press, busy off and on, a
  /// progress value, hide and show, open and dismiss the dialog.
  let presses = [
    "Reviews", "Open", "Sort by price", "Reload", "Reload", "Upload more", "Hide promo",
    "Hide promo", "Delete item", "Cancel",
  ]
  init(_ host: SessionView) {
    self.host = host
    // UIKit's own accessibility (a button's title as its label, a progress view's value) is
    // answered by the runtime an automation client loads.
    if let library = dlopen("/usr/lib/libAccessibility.dylib", RTLD_NOW) {
      for name in [
        "_AXSSetAccessibilityEnabled", "_AXSSetAutomationEnabled",
        "_AXSApplicationAccessibilitySetEnabled",
      ] {
        if let symbol = dlsym(library, name) {
          unsafeBitCast(symbol, to: (@convention(c) (Bool) -> Void).self)(true)
        }
      }
    }
    if let process = dlopen(nil, RTLD_NOW),
      let initialize = dlsym(process, "_UIAccessibilityInitialize")
    {
      unsafeBitCast(initialize, to: (@convention(c) () -> Void).self)()
    } else {
      failures.append("the accessibility runtime did not load")
    }
    poll()
  }
  func poll() {
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in self?.tick() }
  }
  private func enclosingControl(_ view: UIView?) -> UIControl? {
    var cur = view
    while let v = cur {
      if let control = v as? UIControl { return control }
      cur = v.superview
    }
    return nil
  }
  private func hittable(_ control: UIControl) -> Bool {
    guard control.isEnabled, let window = control.window else { return false }
    window.layoutIfNeeded()
    let frame = control.convert(control.bounds, to: window)
    let hit = window.hitTest(CGPoint(x: frame.midX, y: frame.midY), with: nil)
    return enclosingControl(hit) === control
  }
  func tick() {
    guard let host = host, let snapshot = host.snapshot else { return }
    attempts += 1
    if attempts > 400 {
      failures.append("timeout at step \(step): \(host.failure?.text ?? "")")
      return finish()
    }
    guard snapshot.header.revision > waitingFor, host.acknowledgement == nil, host.failure == nil
    else { return poll() }
    if visibilityWork { return measureVisibility(host, snapshot) }
    if reference == nil, let parent = host.superview {
      let screen = ReferenceScreen(frame: host.frame)
      parent.insertSubview(screen, belowSubview: host)
      reference = screen
    }
    guard let reference = reference else { return poll() }
    host.layoutIfNeeded()
    reference.layoutIfNeeded()
    let name = step == 0 ? "first revision" : "after \(presses[step - 1])"
    let actual = accessTree(host)
    let expected = accessTree(reference)
    if NSArray(array: actual) != NSArray(array: expected) {
      failures.append("tree \(name): \(difference(actual, expected))")
    }
    let held = identities(host)
    if let before = records.last?["identities"] as? [UInt32: ObjectIdentifier] {
      for (node, object) in held where before[node].map({ $0 != object }) ?? false {
        failures.append("identity \(name): node \(node) was replaced")
      }
    }
    records.append(["step": name, "actual": actual, "expected": expected, "identities": held])
    guard step < presses.count else { return finish() }
    let press = presses[step]
    step += 1
    guard
      let id = snapshot.order.first(where: {
        snapshot.name($0) == press && host.views[$0] is UIControl
      }), let control = host.views[id] as? UIControl
    else {
      failures.append("no control named \(press)")
      return finish()
    }
    guard hittable(control) else {
      failures.append("control \(press) is not hittable")
      return finish()
    }
    waitingFor = snapshot.header.revision
    control.sendActions(for: .touchUpInside)
    reference.press(press)
    poll()
  }
  private func measureVisibility(_ host: SessionView, _ snapshot: Snapshot) {
    if step == 1 || step == 4 {
      let count = step == 1 ? 8 : 64
      let expected = Set((0..<count).map { "Retained \($0)" })
      let retained = Set(host.views.values.compactMap { ($0 as? UILabel)?.text }).intersection(
        expected)
      let reads = host.revisionWork["hidden-read"]?.count ?? 0
      let publications = snapshot.header.revision - waitingFor
      let leaves = Set(
        host.views.compactMap { id, view in
          ((view as? UILabel)?.text).map(expected.contains) == true ? id : nil
        })
      let visits = (host.revisionWork["hidden-visit"] ?? []).filter(leaves.contains).count
      // The affected controls and their ancestor paths fit under 42 reads.
      if visibilityResize && (visits != count || publications != 1 || retained.count != count) {
        failures.append(
          "combined resize and hide with \(count) leaves: \(visits) visits, \(publications) publications"
        )
      } else if !visibilityResize
        && (retained.count != count || !(1...42).contains(reads) || publications != 1)
      {
        failures.append(
          "hidden work with \(count) retained: \(reads) reads, \(publications) publications, \(retained.count) retained"
        )
      }
      records.append([
        "retained": retained.count, "reads": reads, "publications": publications, "visits": visits,
        "milliseconds": (CACurrentMediaTime() - visibilityStarted) * 1000,
      ])
    }
    if step == 4 { return finish() }
    let resize = "Resize and hide retained rows"
    let name =
      (visibilityResize
      ? [resize, "Restore retained rows", "Retain more", resize]
      : ["Hide rows", "Show rows", "Retain more", "Hide rows"])[step]
    guard
      let control = host.views.first(where: {
        snapshot.name($0.key) == name && $0.value is UIControl
      })?.value as? UIControl
    else {
      failures.append("visibility work needs the control \(name)")
      return finish()
    }
    guard hittable(control) else {
      failures.append("visibility control \(name) is not hittable")
      return finish()
    }
    step += 1
    waitingFor = snapshot.header.revision
    visibilityStarted = CACurrentMediaTime()
    control.sendActions(for: .touchUpInside)
    poll()
  }

  /// Each node's element: its view, or the element answering for it.
  func identities(_ host: SessionView) -> [UInt32: ObjectIdentifier] {
    var out: [UInt32: ObjectIdentifier] = [:]
    for (id, view) in host.views { out[id] = ObjectIdentifier(view) }
    for (id, held) in host.accessObjects { out[id] = ObjectIdentifier(held.1) }
    return out
  }
  func difference(_ a: [[String: Any]], _ b: [[String: Any]]) -> String {
    func lines(_ rows: [[String: Any]], _ depth: Int) -> [String] {
      rows.flatMap { r -> [String] in
        var r = r
        let kids = r.removeValue(forKey: "children") as? [[String: Any]] ?? []
        let text = r.keys.sorted().map { "\($0)=\(r[$0]!)" }.joined(separator: " ")
        return [String(repeating: "  ", count: depth) + text] + lines(kids, depth + 1)
      }
    }
    let (x, y) = (lines(a, 0), lines(b, 0))
    let at = (0..<min(x.count, y.count)).first { x[$0] != y[$0] } ?? min(x.count, y.count)
    return
      "exact3 \(at < x.count ? x[at] : "(nothing)") | hand-built \(at < y.count ? y[at] : "(nothing)")"
  }
  func finish() {
    guard let host = host else { return }
    if NSArray(array: host.announcements) != NSArray(array: reference?.announcements ?? []) {
      failures.append(
        "announcements: exact3 \(host.announcements) | hand-built \(reference?.announcements ?? [])"
      )
    }
    let report: [String: Any] = [
      "failures": failures, "seed": host.seed, "system": UIDevice.current.systemVersion,
      "steps": records.map { $0.filter { $0.key != "identities" } },
      "announcements": host.announcements,
    ]
    do {
      let data = try JSONSerialization.data(
        withJSONObject: report, options: [.sortedKeys, .prettyPrinted])
      try data.write(
        to: FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
          .appendingPathComponent("accessibility.json"), options: .atomic)
    } catch { NSLog("accessibility report refused: %@", String(describing: error)) }
  }
}
