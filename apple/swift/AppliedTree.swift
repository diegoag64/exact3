import UIKit

// The applied tree as the test mode reports it, compiled into simulator builds of hello only.
extension SessionView {
    func observation() -> [String: Any] {
        var nodes: [[String: Any]] = []
        if let snapshot = snapshot {
            for n in snapshot.nodes {
                var why: Any = NSNull()
#if DEVELOPMENT
                if let session = session { why = sourceOrigin(exact_session_site(session, n.node)) }
#endif
                let object: AnyObject? = views[n.node] ?? layers[n.node]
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
