import UIKit

private final class SubmitObservation {
    static let key = unsafeBitCast(SubmitObservation.self, to: UnsafeRawPointer.self)
}
extension SessionView {
    func rememberFieldDelivery(_ id: UInt32, _ value: String) {
        guard let field = views[id] as? UITextField,
              let node = snapshot?.node(id), node.flags & SceneFlag.fieldSubmit != 0 else { return }
        if fieldValues[id] != nil { dirtyFields[id] = value }
        objc_setAssociatedObject(field, SubmitObservation.key, value, .OBJC_ASSOCIATION_COPY_NONATOMIC)
    }
    func settleFieldDelivery(_ id: UInt32, _ field: UITextField) {
        if fieldValues[id] != nil { objc_setAssociatedObject(field, SubmitObservation.key, nil, .OBJC_ASSOCIATION_COPY_NONATOMIC) }
    }
    @objc func textFieldShouldReturn(_ field: UITextField) -> Bool {
        let id = UInt32(clamping: field.tag)
        guard views[id] === field, let session, let snapshot, let node = snapshot.node(id),
              node.flags & SceneFlag.fieldSubmit != 0, !snapshot.inert(id),
              field.isEnabled, field.markedTextRange == nil,
              let shown = snapshot.shown(ExactSceneTarget(revision: snapshot.header.revision,
                                                         node: id, generation: node.generation)) else { return true }
        let observed = objc_getAssociatedObject(field, SubmitObservation.key) as? String
        let last = dirtyFields[id] == nil ? fieldValues[id] ?? observed : observed ?? fieldValues[id]
        let value = field.text ?? ""
        guard node.flags & (SceneFlag.fieldInput | SceneFlag.fieldChange) == 0 ||
              (last ?? "").utf8.elementsEqual(value.utf8) || deliverText(shown, value) else { return false }
#if FIELD_CHANGE && (CAPTURED_SHOWN || CANVAS_FIELD_EVENTS)
        if changeDrafts[id] != nil {
            changeDrafts[id] = seeded("field-forgets-return-value")
                ? nil : FieldChangeDraft(original: value, owner: nil)
        }
#endif
        if !seeded("field-drops-submit") {
            for _ in 0..<(seeded("field-repeats-submit") ? 2 : 1) {
                var target = shown.target, queued = false
                if !postFieldSubmit(session, &target, shown.authority.raw, &queued) { refuse(sessionError()) }
                if queued { runPosted(shown: true) }
            }
        }
        return false
    }
}
