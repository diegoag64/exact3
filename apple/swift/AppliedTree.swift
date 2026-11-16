import UIKit

// The applied tree as the test mode reports it, compiled into simulator builds of hello only.
extension SessionView {
#if !APPEARANCE
    var layers: [UInt32: CALayer] { [:] }
#endif
    func observation() -> [String: Any] {
        var nodes: [[String: Any]] = []
        if let snapshot = snapshot {
            for n in snapshot.nodes {
                let object: AnyObject? = views[n.node] ?? layers[n.node]
                var why: Any = NSNull()
#if DEVELOPMENT
                if let session = session, let bytes = try? JSONSerialization.data(withJSONObject: ["site": n.node]) {
                    let text = bytes.withUnsafeBytes { b in stringBytes { exact_session_drive(session, b.bindMemory(to: UInt8.self).baseAddress, b.count, $0) } }
                    why = (try? JSONSerialization.jsonObject(with: Data(text.utf8))) ?? NSNull()
                }
#endif
                nodes.append(["node": n.node, "sceneFrame": rect(n.frame),
                              "class": object.map { String(describing: type(of: $0)) } ?? "nothing",
                              "frame": rect(views[n.node]?.frame ?? layers[n.node]?.frame ?? .zero),
                              "text": (views[n.node] as? UILabel)?.text ?? "", "why": why,
                              "fontSize": (views[n.node] as? UILabel)?.font.pointSize ?? 0])
            }
        }
        return ["session": identity, "revision": snapshot?.header.revision ?? 0,
                "generation": snapshot?.header.generation ?? 0, "nodes": nodes,
                "viewport": rect(frame), "refusal": failure?.text ?? ""]
    }
}
