import UIKit
extension SessionView {
    func imageFace(_ id: UInt32) {
        guard let snapshot = snapshot, let n = snapshot.node(id), let view = views[id] as? SceneImageView else { return }
        let row: ExactSceneImageSource? = snapshot.row(id, .imagesource)
#if DEVELOPMENT
        let imageSeed = seed
        configuredImages.append(id)
#else
        let imageSeed = ""
#endif
        let source = row == nil ? "" : stringBytes { exact_images_snapshot_source(snapshot.raw, id, $0) }
        let style: ExactSceneImageStyle? = snapshot.row(id, .imagestyle)
#if COLOUR_SCOPES
        let tint: UIColor? = style.flatMap { style in
            guard style.tint == 1 else { return nil }
            let colour = packedControlColour(style.light, style.dark)
            return seeded("scope-resolves-image-in-window") ? colour.resolvedColor(with: traitCollection) : colour
        }
#else
        let value = traitCollection.userInterfaceStyle == .dark ? style?.dark : style?.light
        let tint = style?.tint == 1 ? value.map { n in UIColor(red: CGFloat(n >> 24 & 255)/255, green: CGFloat(n >> 16 & 255)/255, blue: CGFloat(n >> 8 & 255)/255, alpha: CGFloat(n & 255)/255) } : nil
#endif
        let revision = snapshot.header.revision
        view.configure(source: source, kind: row?.kind ?? 0, fit: style?.fit ?? 0, tint: tint, label: snapshot.name(id), loader: imageLoader, seed: imageSeed) { [weak self, weak view] size in
            guard let self = self, let view = view, self.views[id] === view else {return}
            let r = ExactSceneNaturalImageSize(session: snapshot.header.session, revision: revision, node: id, generation: n.generation, width: Float(size?.width ?? 0), height: Float(size?.height ?? 0), source_offset: 0, source_count: 0)
#if RESIDENT
            if size != nil && argument("--host-seed")?.hasSuffix("previous-image-report") == true {
                self.heldImageReport = (r, source)
                return
            }
#endif
            self.pendingImageSizes[id] = (r, source)
            if self.imageSizePosted {return}; self.imageSizePosted = true
            DispatchQueue.main.async { [weak self] in self?.reportImageSizes() }
        }
    }
#if RESIDENT
    func releaseHeldImageReport() -> String? {
        guard let (held, source) = heldImageReport else { return nil }
        heldImageReport = nil
        var record = held
        record.session = 0
        pendingImageSizes[record.node] = (record, source)
        var refusal: String?
        reportImageSizes { refusal = $0 }
        return refusal
    }
#endif
    private func reportImageSizes(onRefusal: (String) -> Void = { _ in }) {
        imageSizePosted = false
        let pending = pendingImageSizes; pendingImageSizes.removeAll()
        guard let session = session, !pending.isEmpty else {return}
        var arena: [UInt8] = [], records: [ExactSceneNaturalImageSize] = []
        for (record, source) in pending.values {
            var r = record; r.source_offset = UInt32(arena.count); r.source_count = UInt32(source.utf8.count)
            arena.append(contentsOf: source.utf8); records.append(r)
        }
        let accepted = records.withUnsafeBufferPointer { rows in arena.withUnsafeBufferPointer { bytes in exact_images_sizes(session, rows.baseAddress, rows.count, bytes.baseAddress, bytes.count) } }
        if !accepted {
            let error = sessionError()
            refuse(error)
            onRefusal(error)
        }
        take()
    }
}
