import UIKit

final class Snapshot: SceneRevision {
    let raw: UnsafeMutableRawPointer
    var header: ExactSceneHeader { exact_revision_header(raw).pointee }
    init(_ raw: UnsafeMutableRawPointer) { self.raw = raw }
    deinit { exact_revision_release(raw) }
    func rows(_ array: SceneArray, _ count: inout Int) -> UnsafeRawPointer? { exact_revision_rows(raw, array.rawValue, &count) }
}

private func measureText(_ bytes: UnsafePointer<UInt8>?, _ count: Int, _ size: Float,
                         _ width: Float, _ output: UnsafeMutablePointer<ExactSceneMetrics>?) {
    guard let bytes = bytes, let output = output else { return }
    let text = String(decoding: UnsafeBufferPointer(start: bytes, count: count), as: UTF8.self)
    let font = UIFont.preferredFont(forTextStyle: .body).withSize(CGFloat(size))
    let label = UILabel()
    label.font = font
    label.numberOfLines = 0
    label.text = text
    let size = label.sizeThatFits(CGSize(width: CGFloat(width), height: .greatestFiniteMagnitude))
    output.pointee = ExactSceneMetrics(width: Float(ceil(size.width)),
                                     height: Float(ceil(size.height)), baseline: Float(font.ascender))
}

final class SessionView: UIView {
    let identity: UInt64
    private(set) var session: UnsafeMutableRawPointer?
    private(set) var snapshot: Snapshot?
    private(set) var views: [UInt32: UIView] = [:]
    private(set) var layers: [UInt32: CALayer] = [:]
    private(set) var failure: UILabel?
    private var font = Float(UIFont.preferredFont(forTextStyle: .body).pointSize)

    init(frame: CGRect, identity: UInt64) {
        self.identity = identity
        super.init(frame: frame)
        backgroundColor = .systemBackground
        do {
            guard let url = Bundle.main.url(forResource: "hello", withExtension: "plan") else {
                throw NSError(domain: "embed hello.plan; rebuild the bundle", code: 1)
            }
            let bytes = try Data(contentsOf: url)
            session = bytes.withUnsafeBytes { buffer in
                exact_session_create(buffer.bindMemory(to: UInt8.self).baseAddress, buffer.count,
                                     identity, Float(frame.width), Float(frame.height), font, measureText)
            }
            take(published: session != nil)
        } catch { refuse(String(describing: error)) }
    }

    // A new size, safe area or text size is a resize, in the closed synchronous set (LLP 1172.005
    // E4): the revision is applied in the platform's layout pass. True when the geometry changed.
    func resize(_ frame: CGRect) -> Bool {
        let font = Float(UIFont.preferredFont(forTextStyle: .body).pointSize)
        guard frame != self.frame || font != self.font, let session = session else { return false }
        self.frame = frame
        self.font = font
        take(published: exact_session_resize(session, Float(frame.width), Float(frame.height), font))
        return true
    }

    private func take(published: Bool) {
        do {
            guard published, let session = session, let revision = exact_session_take(session) else {
                return refuse(sessionError())
            }
            try apply(Snapshot(revision))
        } catch { refuse(String(describing: error)) }
    }

    required init?(coder: NSCoder) { fatalError("create a session view with a viewport") }
    deinit { dispose() }

    private func sessionError() -> String {
        guard let session = session else { return "session is closed; create a session" }
        var count = 0
        let bytes = exact_session_error(session, &count)!
        return String(decoding: UnsafeBufferPointer(start: bytes, count: count), as: UTF8.self)
    }

    private func apply(_ next: Snapshot) throws {
        let h = next.header
        let base = snapshot?.header.revision ?? 0
        guard h.schema == sceneSchema, h.session == identity, h.generation == 1,
              h.whole == 1, h.revision > base else {
            throw NSError(domain: "revision identity or order refused; restart this session", code: 1)
        }
        // Hello's rows are few, so a node's text and font are found by scanning their tables.
        let (texts, fonts) = (next.texts, next.fonts)
        for node in next.nodes {
            switch node.tier {
            case .nothing: break
            case .layer:
                let item = layers[node.node] ?? CALayer()
                item.frame = node.frame
                layer.addSublayer(item)
                layers[node.node] = item
            case .view:
                let label = (views[node.node] as? UILabel) ?? UILabel()
                // The session follows Dynamic Type through resize, so the label does not rescale itself;
                // a size no author wrote is the body size the session was given.
                let size = fonts.first { $0.node == node.node }?.size ?? font
                label.font = UIFont.preferredFont(forTextStyle: .body).withSize(CGFloat(size))
                label.accessibilityTraits = next.roles.first { $0.node == node.node }.flatMap { SceneRole(rawValue: $0.role) }?.traits ?? .staticText
                label.textColor = .label
                label.numberOfLines = 0
                let text = texts.first { $0.node == node.node }
                label.text = text.map { sceneString(next.utf8, $0.text_offset, $0.text_count) } ?? ""
                label.frame = node.frame
                addSubview(label)
                views[node.node] = label
            }
        }
        snapshot = next
    }

    func open(_ location: String) {
        guard let session = session else { return }
        let bytes = Array(location.utf8)
        if !bytes.withUnsafeBufferPointer({ exact_session_open(session, $0.baseAddress, $0.count) }) {
            refuse(sessionError())
        } else { failure?.removeFromSuperview(); failure = nil }
    }

    private func refuse(_ message: String) {
        NSLog("Exact refused: %@", message)
        let label = failure ?? UILabel()
        label.text = message
        label.textColor = .label
        label.font = .preferredFont(forTextStyle: .body)
        label.numberOfLines = 0
        label.frame = bounds
        addSubview(label)
        failure = label
    }

    func dispose() {
        snapshot = nil
        if let session = session { exact_session_free(session); self.session = nil }
        views.values.forEach { $0.removeFromSuperview() }
        layers.values.forEach { $0.removeFromSuperlayer() }
        views.removeAll(); layers.removeAll()
    }
}
