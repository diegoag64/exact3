import UIKit
extension SessionView {
    func fieldFace(_ id: UInt32) {
        guard let snapshot = snapshot, snapshot.node(id) != nil, let field = views[id] as? UITextField else { return }
#if NATIVE_HINTS
        if let r: ExactSceneFieldHints = snapshot.row(id, .fieldhints) {
            let value = stringBytes { count in
                // The row's string uses the snapshot's generated arena accessor.
                exact_snapshot_side_text(snapshot.raw, SceneTable.fieldhints.rawValue, UInt64(id), count)
            }
            let previousContent = field.textContentType
            let previousSecure = field.isSecureTextEntry
            let wasTraits = [field.keyboardType.rawValue, field.returnKeyType.rawValue, field.autocapitalizationType.rawValue, field.autocorrectionType.rawValue, field.spellCheckingType.rawValue]
            field.attributedPlaceholder = nil
            field.placeholder = seeded("field-placeholder") ? "wrong" : value
            if r.coloured != 0 && !seeded("field-placeholder-colour") { field.attributedPlaceholder = NSAttributedString(string:value,attributes:[.foregroundColor:packedControlColour(r.light,r.dark)]) }
            field.autocapitalizationType = seeded("field-capitalization") ? .none : field_capitalization(r.capitalization)
            field.inputView = r.keyboard == 1 ? UIView(frame:.zero) : nil
            field.keyboardType = seeded("field-keyboard") ? .phonePad : field_keyboard(r.keyboard)
            field.returnKeyType = seeded("field-return") ? .go : field_returnkey(r.returnkey)
            field.textContentType = seeded("field-content") ? .URL : fieldContent(r.content)
            field.autocorrectionType = r.correction_off != 0 && !seeded("field-correction") ? .no : .default
            field.spellCheckingType = r.spelling_off != 0 ? .no : .default
            field.isSecureTextEntry = r.secure != 0
            if field.isFirstResponder && (previousContent != field.textContentType || previousSecure != field.isSecureTextEntry || wasTraits != [field.keyboardType.rawValue, field.returnKeyType.rawValue, field.autocapitalizationType.rawValue, field.autocorrectionType.rawValue, field.spellCheckingType.rawValue]) { field.reloadInputViews() }
        }
#endif
        field.adjustsFontForContentSizeCategory = snapshot.font(id) == nil
        field.font = platformFont(id)
#if TEXT_STYLES
        field.textAlignment = textStyle(id).map { $0.alignment == 0 ? .natural : textAlignment($0.alignment - 1) } ?? .natural
#endif
        let ink: ExactSceneTextColour? = snapshot.row(id, .textcolour)
        field.textColor = ink.map { packedControlColour($0.light, $0.dark) } ?? .label
        if seeded("field-drops-marked") { field.unmarkText() }
        if field.markedTextRange == nil && field.text != snapshot.text(id) { field.text = snapshot.text(id) }
        if seeded("field-resets-selection") { field.selectedTextRange = field.textRange(from: field.beginningOfDocument, to: field.beginningOfDocument) }
        if seeded("field-loses-responder") { field.resignFirstResponder() }
    }
    @objc func edit(_ field: UITextField) {
        let id = UInt32(clamping: field.tag)
        guard let snapshot = snapshot, views[id] === field, let n = snapshot.node(id), !snapshot.inert(id), n.flags & SceneFlag.disabled == 0, n.flags & SceneFlag.editable != 0 else { return }
        var target = ExactSceneTarget(revision: snapshot.header.revision, node: id, generation: n.generation)
#if DEVELOPMENT
        textSink?(&target)
#if RESIDENT
        hostWitness.delivered()
#endif
#endif
        guard let session = session else { return }
        let bytes = Array((field.text ?? "").utf8)
        if !bytes.withUnsafeBufferPointer({ exact_session_text(session, &target, $0.baseAddress, $0.count) }) { refuse(sessionError()) }
        runPosted()
    }
}
