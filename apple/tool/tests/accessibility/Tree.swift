import UIKit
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

