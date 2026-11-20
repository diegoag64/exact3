import UIKit

extension SessionView: UITextFieldDelegate {
#if CANVAS_FIELD_EVENTS
    func textFieldDidBeginEditing(_ field: UITextField) { fieldFocus(field, .focus) }
    func textFieldDidEndEditing(_ field: UITextField) { fieldFocus(field, .blur) }
    private func fieldFocus(_ field: UITextField, _ kind: SceneNativeEvent) {
        let id = UInt32(clamping: field.tag)
        guard views[id] === field, let snapshot, let node = snapshot.node(id),
              !snapshot.inert(id), node.flags & SceneFlag.disabled == 0 else { return }
        if kind == .focus && seeded("field-drops-authored-focus") { return }
        nativeInput(id, kind)
    }
#endif
    func installField(_ field: UITextField) {
        field.delegate = self
        field.addTarget(self, action: #selector(edit(_:)), for: .editingChanged)
    }
    func retireField(_ id: UInt32, _ field: UITextField) {
        fieldValues[id] = nil; dirtyFields[id] = nil; postponedFields.remove(id)
        if field.isSecureTextEntry { field.text = nil }
    }
    private func readField(_ id: UInt32, _ field: UITextField) -> String {
        worked("field-read", id)
        return field.text ?? ""
    }
    @discardableResult private func writeField(_ id: UInt32, _ field: UITextField, _ live: String, _ value: String) -> Bool {
        guard live != value || (seeded("field-compares-live-bytes") && !live.utf8.elementsEqual(value.utf8)) else { return false }
        worked("field-write", id)
        field.text = value
        return true
    }
    func settleFields() {
        guard postedRuns == 0, acknowledgement == nil else { return }
#if DEVELOPMENT
        if seeded("field-extra-work") || seeded("field-erases-undelivered") {
            for (id, value) in fieldValues {
                guard let field = views[id] as? UITextField else { continue }
                if seeded("field-extra-work") { _ = readField(id, field) }
                else if field.markedTextRange == nil { writeField(id, field, readField(id, field), value) }
            }
        }
#endif
        for (id, delivered) in dirtyFields { settleField(id, delivered) }
        for id in postponedFields where dirtyFields[id] == nil { settleField(id, nil) }
    }
    private func settleField(_ id: UInt32, _ delivered: String?) {
        if seeded("field-keeps-rejected") { return }
        worked("field-settle", id)
        guard let field = views[id] as? UITextField, field.markedTextRange == nil,
              let value = fieldValues[id] else { return }
        let live = readField(id, field)
        guard delivered?.utf8.elementsEqual(live.utf8) != false
                || seeded("field-erases-newer") else { return }
        dirtyFields[id] = nil; postponedFields.remove(id)
        writeField(id, field, live, value)
    }
    func textFieldDidChangeSelection(_ field: UITextField) {
        let id = UInt32(clamping: field.tag)
        guard dirtyFields[id] != nil || postponedFields.contains(id), views[id] === field, field.markedTextRange == nil else { return }
        // UIKit can send editingChanged after updating the selection for the committed candidate.
        if seeded("field-writes-during-selection") { settleFields(); return }
        DispatchQueue.main.async { [weak self] in self?.settleFields() }
    }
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
#if TYPOGRAPHY
        switch writingDirection(id) {
        case .rightToLeft: field.semanticContentAttribute = .forceRightToLeft
        case .leftToRight: field.semanticContentAttribute = .forceLeftToRight
        default: field.semanticContentAttribute = .unspecified
        }
#endif
        let ink: ExactSceneTextColour? = snapshot.row(id, .textcolour)
        field.textColor = ink.map { packedControlColour($0.light, $0.dark) } ?? .label
        if seeded("field-drops-marked") { field.unmarkText() }
        let value = snapshot.text(id), previous = fieldValues[id]
        if previous?.utf8.elementsEqual(value.utf8) != true && !(previous != nil && seeded("field-skips-bound-change")) {
            fieldValues[id] = value
            if field.markedTextRange == nil {
                postponedFields.remove(id)
                if writeField(id, field, readField(id, field), value) { dirtyFields[id] = nil }
            } else if !seeded("field-drops-postponed") {
                postponedFields.insert(id)
            }
        }
        if seeded("field-resets-selection") { field.selectedTextRange = field.textRange(from: field.beginningOfDocument, to: field.beginningOfDocument) }
        if seeded("field-loses-responder") { field.resignFirstResponder() }
    }
    @objc func edit(_ field: UITextField) {
        let id = UInt32(clamping: field.tag)
#if DEVELOPMENT
        guard let snapshot = snapshot, views[id] === field, let n = snapshot.node(id) else { return }
#else
        guard let session = session, let snapshot = snapshot, views[id] === field, let n = snapshot.node(id) else { return }
#endif
        let allowed = !snapshot.inert(id) && n.flags & SceneFlag.disabled == 0 && n.flags & SceneFlag.editable != 0
        if !allowed && seeded("field-ignores-disabled") { return }
#if DEVELOPMENT
        let attached = session != nil
        let delivered: String
        if attached {
            worked("field-edit-read", id)
            delivered = field.text ?? ""
            dirtyFields[id] = delivered
            if !allowed {
                if postedRuns == 0, acknowledgement == nil { settleField(id, delivered) }
                return
            }
        } else {
            guard allowed, !seeded("field-receipt-needs-session") else { return }
            delivered = ""
        }
        let generation = seeded("field-target-generation-zero") ? 0 : n.generation
#else
        worked("field-edit-read", id)
        let delivered = field.text ?? ""
        dirtyFields[id] = delivered
        guard allowed else {
            if postedRuns == 0, acknowledgement == nil { settleField(id, delivered) }
            return
        }
        let generation = n.generation
#endif
        var target = ExactSceneTarget(revision: snapshot.header.revision, node: id, generation: generation)
#if DEVELOPMENT
        textSink?(target)
        guard let session = session else { return }
#if RESIDENT
        hostWitness.delivered()
#endif
#endif
        let bytes = Array(delivered.utf8)
        if !bytes.withUnsafeBufferPointer({ exact_session_text(session, &target, $0.baseAddress, $0.count) }) { refuse(sessionError()) }
        runPosted()
    }
}
