import UIKit
// Read through the platform's accessibility enumeration, beside actual decoded pixels.
final class MixedChecks {
    weak var host: SessionView?
    var step = 0, attempts = 0
    var revision: UInt64 = 0
    var records: [[String: Any]] = [], failures: [String] = []
    init(_ host: SessionView) { self.host = host; sourceClear(); poll() }
    // A cleared source reports absence once; the seed that keeps it silent is refused.
    func sourceClear() {
        func accepted(_ seed: String) -> Bool {
            let view = SceneImageView(frame: .zero), loader = ImageLoader()
            var sizes: [CGSize?] = []
            view.configure(source: "star.fill", kind: 2, fit: 0, tint: nil, label: "Star", loader: loader, seed: seed, onNatural: { sizes.append($0) })
            view.configure(source: "", kind: 0, fit: 0, tint: nil, label: "", loader: loader, seed: seed, onNatural: { sizes.append($0) })
            return sizes.count == 2 && (sizes[0]?.width ?? 0) > 0 && sizes[1] == nil && view.image == nil
        }
        if !accepted("") { failures.append("source-clear-observation") }
#if DEVELOPMENT
        if accepted("image-clear-unreported") { failures.append("source-clear-seed") }
#endif
    }
    func poll() { DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in self?.tick() } }
    func tick() {
        guard let host = host else { return }
        attempts += 1
        if attempts > 400 { failures.append("mixed timeout: \(host.failure?.text ?? "")"); return finish() }
        guard let snapshot = host.snapshot, snapshot.header.revision > revision, host.acknowledgement == nil,
              let image = host.views.values.compactMap({ $0 as? SceneImageView }).first,
              image.image != nil else { return poll() }
        func walk(_ objects: [Any]) -> [NSObject] {
            objects.compactMap { $0 as? NSObject }.flatMap { o in
                if o.isAccessibilityElement { return [o] }
                let children = (o as? UIView)?.accessibilityElements ?? (o as? UIAccessibilityElement)?.accessibilityElements ?? []
                return walk(children)
            }
        }
        let elements = walk(host.accessibleContent(nil))
        let tab = elements.first { $0.accessibilityLabel == "Photo" }
        let photo = elements.first { $0.accessibilityLabel == "Favourite" }
        let selected = tab?.accessibilityTraits.contains(.selected) ?? false
        if tab == nil || selected != (step == 0) { failures.append("tab selected at step \(step)") }
        if photo?.accessibilityTraits.contains(.image) != true { failures.append("image accessibility at step \(step)") }
        records.append(["selected": selected, "pixels": image.image != nil, "elements": elements.count])
        guard step == 0 else { return finish() }
        guard let control = host.views.values.compactMap({ $0 as? UIControl }).first(where: { $0.accessibilityLabel == "Photo" }) else { failures.append("tab control missing"); return finish() }
        revision = snapshot.header.revision; step += 1
        control.sendActions(for: .touchUpInside); poll()
    }
    func finish() {
        let report: [String: Any] = ["failures": failures, "steps": records]
        let url = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0].appendingPathComponent("image-accessibility.json")
        do { try JSONSerialization.data(withJSONObject: report).write(to: url, options: .atomic) }
        catch { fatalError("write mixed acceptance: \(error)") }
    }
}
