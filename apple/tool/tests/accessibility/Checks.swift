import UIKit
// The product screen's accessibility acceptance (apple/tool/tests/accessibility.rs): after
// the first revision and after each press, the tree UIKit exposes for exact3's screen equals
// the tree of the hand-built screen (Reference.swift) in the same window, and no element that
// shows a node is replaced by a state change. Writes Documents/accessibility.json.

/// The tree an accessibility client reads from `root`: hidden objects are absent, an element
/// ends its branch, a container's children are its public enumeration (or its subviews), a
/// modal child leaves its siblings unreachable (VoiceOver's rule for accessibilityViewIsModal),
/// and a container is kept only where it says something: traits, a container type, a name or
/// modality. Labels, values, traits, container types, frames and order are read.
func accessTree(_ root: NSObject) -> [[String: Any]] {
    func hidden(_ o: NSObject) -> Bool {
        if o.accessibilityElementsHidden { return true }
        if let v = o as? UIView, v.isHidden || v.alpha <= 0 { return true }
        return false
    }
    func children(_ o: NSObject) -> [NSObject] {
        if let elements = (o as? UIView)?.accessibilityElements ?? (o as? UIAccessibilityElement)?.accessibilityElements {
            return elements.compactMap { $0 as? NSObject }
        }
        let count = o.accessibilityElementCount()
        if count != NSNotFound && count > 0 { return (0..<count).compactMap { o.accessibilityElement(at: $0) as? NSObject } }
        return (o as? UIView)?.subviews ?? []
    }
    func frame(_ r: CGRect) -> [Double] { [r.minX, r.minY, r.width, r.height].map { (Double($0) * 2).rounded() / 2 } }
    func row(_ o: NSObject) -> [String: Any] {
        ["label": o.accessibilityLabel ?? "", "value": o.accessibilityValue ?? "", "traits": o.accessibilityTraits.rawValue,
         "container": o.accessibilityContainerType.rawValue, "modal": o.accessibilityViewIsModal, "frame": frame(o.accessibilityFrame)]
    }
    func walk(_ o: NSObject) -> [[String: Any]] {
        if hidden(o) { return [] }
        if o.isAccessibilityElement { return [row(o)] }
        var kids = children(o).filter { !hidden($0) }
        if let modal = kids.last(where: { $0.accessibilityViewIsModal }) { kids = [modal] }
        let inner = kids.flatMap(walk)
        let says = !o.accessibilityTraits.isEmpty || o.accessibilityContainerType != .none || o.accessibilityViewIsModal || !(o.accessibilityLabel ?? "").isEmpty
        if says && o !== root { var r = row(o); r["children"] = inner; return [r] }
        return inner
    }
    return walk(root)
}

final class AccessibilityChecks {
    weak var host: SessionView?
    var reference: ReferenceScreen?
    var failures: [String] = [], records: [[String: Any]] = []
    var step = 0, attempts = 0, waitingFor: UInt64 = 0
    /// Each press, by the name of the control pressed: tab, check, press, busy off and on, a
    /// progress value, hide and show, open and dismiss the dialog.
    let presses = ["Reviews", "Open", "Sort by price", "Reload", "Reload", "Upload more", "Hide promo", "Hide promo", "Delete item", "Cancel"]
    init(_ host: SessionView) {
        self.host = host
        // UIKit's own accessibility (a button's title as its label, a progress view's value) is
        // answered by the runtime an automation client loads.
        if let library = dlopen("/usr/lib/libAccessibility.dylib", RTLD_NOW) {
            for name in ["_AXSSetAccessibilityEnabled", "_AXSSetAutomationEnabled", "_AXSApplicationAccessibilitySetEnabled"] {
                if let symbol = dlsym(library, name) { unsafeBitCast(symbol, to: (@convention(c) (Bool) -> Void).self)(true) }
            }
        }
        if let process = dlopen(nil, RTLD_NOW), let initialize = dlsym(process, "_UIAccessibilityInitialize") {
            unsafeBitCast(initialize, to: (@convention(c) () -> Void).self)()
        } else { failures.append("the accessibility runtime did not load") }
        poll()
    }
    func poll() { DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in self?.tick() } }
    func tick() {
        guard let host = host, let snapshot = host.snapshot else { return }
        attempts += 1
        if attempts > 400 { failures.append("timeout at step \(step): \(host.failure?.text ?? "")"); return finish() }
        guard snapshot.header.revision > waitingFor, host.acknowledgement == nil, host.failure == nil else { return poll() }
        if reference == nil, let parent = host.superview {
            let screen = ReferenceScreen(frame: host.frame); parent.insertSubview(screen, belowSubview: host); reference = screen
        }
        guard let reference = reference else { return poll() }
        host.layoutIfNeeded(); reference.layoutIfNeeded()
        let name = step == 0 ? "first revision" : "after \(presses[step - 1])"
        let actual = accessTree(host), expected = accessTree(reference)
        if NSArray(array: actual) != NSArray(array: expected) { failures.append("tree \(name): \(difference(actual, expected))") }
        let held = identities(host)
        if let before = records.last?["identities"] as? [UInt32: ObjectIdentifier] {
            for (node, object) in held where before[node].map({ $0 != object }) ?? false { failures.append("identity \(name): node \(node) was replaced") }
        }
        records.append(["step": name, "actual": actual, "expected": expected, "identities": held])
        guard step < presses.count else { return finish() }
        let press = presses[step]; step += 1
        guard let id = snapshot.order.first(where: { snapshot.name($0) == press && host.views[$0] is UIControl }), let control = host.views[id] as? UIControl else {
            failures.append("no control named \(press)"); return finish()
        }
        waitingFor = snapshot.header.revision
        control.sendActions(for: .touchUpInside); reference.press(press)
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
                var r = r; let kids = r.removeValue(forKey: "children") as? [[String: Any]] ?? []
                let text = r.keys.sorted().map { "\($0)=\(r[$0]!)" }.joined(separator: " ")
                return [String(repeating: "  ", count: depth) + text] + lines(kids, depth + 1)
            }
        }
        let (x, y) = (lines(a, 0), lines(b, 0))
        let at = (0..<min(x.count, y.count)).first { x[$0] != y[$0] } ?? min(x.count, y.count)
        return "exact3 \(at < x.count ? x[at] : "(nothing)") | hand-built \(at < y.count ? y[at] : "(nothing)")"
    }
    func finish() {
        guard let host = host else { return }
        if NSArray(array: host.announcements) != NSArray(array: reference?.announcements ?? []) {
            failures.append("announcements: exact3 \(host.announcements) | hand-built \(reference?.announcements ?? [])")
        }
        let report: [String: Any] = ["failures": failures, "seed": host.seed, "system": UIDevice.current.systemVersion,
                                     "steps": records.map { $0.filter { $0.key != "identities" } }, "announcements": host.announcements]
        do {
            let data = try JSONSerialization.data(withJSONObject: report, options: [.sortedKeys, .prettyPrinted])
            try data.write(to: FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0].appendingPathComponent("accessibility.json"), options: .atomic)
        } catch { NSLog("accessibility report refused: %@", String(describing: error)) }
    }
}
