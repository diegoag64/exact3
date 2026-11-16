import UIKit

// The face oracle is an independently constructed platform button on this OS.
func buttonChecks(_ host: SessionView, _ expected: Snapshot, _ id: UInt32) -> [String] {
    guard let button = host.views[id] as? UIButton else { return [] }
    let reference = UIButton(type: .system), ids = expected.subtree([id])
    host.addSubview(reference); defer { reference.removeFromSuperview() }
    reference.frame = button.frame
    reference.setTitle(ids.map { expected.text($0) }.filter { !$0.isEmpty }.joined(separator: " "), for: .normal)
    reference.titleLabel?.font = ids.compactMap { expected.font($0) }.first.map { UIFont.preferredFont(forTextStyle: .body).withSize(CGFloat($0)) } ?? UIFont.preferredFont(forTextStyle: .body, compatibleWith: host.traitCollection)
    reference.titleLabel?.adjustsFontForContentSizeCategory = true
    let ink: ExactSceneTextColour? = ids.compactMap { expected.row($0, .textcolour) as ExactSceneTextColour? }.first
    if let ink = ink { reference.setTitleColor(host.packedColour(ink.light, ink.dark), for: .normal) }
    reference.isEnabled = !expected.inert(id) && expected.node(id)!.flags & SceneFlag.disabled == 0
    var failures: [String] = []
    func pixels(_ view: UIView) -> Data {
        view.layoutIfNeeded()
        let format = UIGraphicsImageRendererFormat(); format.scale = 1; format.opaque = false
        return UIGraphicsImageRenderer(size: view.bounds.size, format: format).image { view.layer.render(in: $0.cgContext) }.pngData()!
    }
    // Scene children supply label content, not a second face or independent placement.
    let children = button.subviews.filter { host.views[UInt32(clamping: $0.tag)] === $0 }
    let hidden = children.map { $0.isHidden }; children.forEach { $0.isHidden = true }
    defer { for (view, value) in zip(children, hidden) { view.isHidden = value }; button.isHighlighted = false }
    for highlighted in [false, true] {
        button.isHighlighted = highlighted; reference.isHighlighted = highlighted
        button.layoutIfNeeded(); reference.layoutIfNeeded()
        if button.title(for: .normal) != reference.title(for: .normal) || button.titleLabel?.font != reference.titleLabel?.font || button.alpha != reference.alpha || !samePixels(pixels(button), pixels(reference)) {
            failures.append("button-face: node \(id) differs from UIKit in \(highlighted ? "highlighted" : "normal") state")
        }
    }
    return failures
}
