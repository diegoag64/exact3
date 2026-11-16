import UIKit

// The same acceptance reads the real view in control and mutated runs.
func imageFailures(_ row: [String: Any], mode: UIView.ContentMode, clips: Bool, labelled: Bool) -> [String] {
    var failures: [String] = []
    if row["class"] as? String != "SceneImageView" { failures.append("class") }
    if row["mode"] as? Int != mode.rawValue { failures.append("object_fit") }
    if row["clips"] as? Bool != clips { failures.append("clipping") }
    if row["accessible"] as? Bool != labelled { failures.append("accessibility") }
    if row["decodeMain"] as? Bool != false { failures.append("decode-main") }
    return failures
}
