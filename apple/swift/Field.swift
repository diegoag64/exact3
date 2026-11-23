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
        if let target = snapshot.nativeTarget(id) { nativeInput(target, kind) }
    }
#endif
    func installField(_ field: UITextField) {
        field.delegate = self
        field.addTarget(self, action: #selector(edit(_:)), for: .editingChanged)
    }
    func retireField(_ id: UInt32, _ field: UITextField) {
        fieldValues[id] = nil; dirtyFields[id] = nil; composingFields[id] = nil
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
    }
    private func settleField(_ id: UInt32, _ delivered: String?) {
        dirtyFields[id] = nil
        if seeded("field-keeps-rejected") { return }
        worked("field-settle", id)
        guard let field = views[id] as? UITextField, field.markedTextRange == nil,
              let value = fieldValues[id] else { return }
        let live = readField(id, field)
        guard delivered?.utf8.elementsEqual(live.utf8) != false
                || seeded("field-erases-newer") else { return }
        writeField(id, field, live, value)
    }
    func textFieldDidChangeSelection(_ field: UITextField) {
        let id = UInt32(clamping: field.tag)
        guard composingFields[id] != nil, views[id] === field, field.markedTextRange == nil else { return }
        // Let UIKit finish sending the candidate before applying a held write.
        let finish = { [weak self] in
            guard let self, self.views[id] === field, field.markedTextRange == nil,
                  let delivered = self.composingFields.removeValue(forKey: id) else { return }
            self.dirtyFields[id] = .some(delivered)
            self.settleFields()
        }
        if seeded("field-writes-during-selection") { finish(); return }
        DispatchQueue.main.async { finish() }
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
                if writeField(id, field, readField(id, field), value) { dirtyFields[id] = nil }
            } else if composingFields[id] == nil && !seeded("field-drops-postponed") {
                composingFields[id] = .some(nil)
            }
        }
        if seeded("field-resets-selection") { field.selectedTextRange = field.textRange(from: field.beginningOfDocument, to: field.beginningOfDocument) }
        if seeded("field-loses-responder") { field.resignFirstResponder() }
    }
    @objc func edit(_ field: UITextField) {
        let id = UInt32(clamping: field.tag)
        guard let snapshot, views[id] === field, let n = snapshot.node(id) else { return }
        let allowed = !snapshot.inert(id) && n.flags & SceneFlag.disabled == 0 && n.flags & SceneFlag.editable != 0
        var target = ExactSceneTarget(revision: snapshot.header.revision, node: id,
                                      generation: seeded("field-target-generation-zero") ? 0 : n.generation)
        guard let session else {
#if DEVELOPMENT
            if allowed && !seeded("field-receipt-needs-session") { textSink?(target) }
#endif
            return
        }
        if !allowed && seeded("field-ignores-disabled") { return }
        worked("field-edit-read", id)
        let delivered = field.text ?? ""
        let marked = field.markedTextRange != nil
        if marked || composingFields[id] != nil {
            let previous = composingFields[id] ?? nil
            let repeated = previous?.utf8.elementsEqual(delivered.utf8) == true
            if !repeated { composingFields[id] = delivered }
            if !marked { textFieldDidChangeSelection(field) }
            if repeated && !seeded("field-repeats-composition-end") { return }
        } else {
            dirtyFields[id] = delivered
        }
        guard allowed else { settleFields(); return }
#if DEVELOPMENT
        textSink?(target)
#if RESIDENT
        hostWitness.delivered()
#endif
#endif
#if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
        if let shown = snapshot.shown(target) { deliverText(shown, delivered) }
#else
        let bytes = Array(delivered.utf8)
        if !bytes.withUnsafeBufferPointer({ exact_session_text(session, &target, $0.baseAddress, $0.count) }) { refuse(sessionError()) }
        runPosted()
#endif
    }
#if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
    func deliverText(_ shown: ShownTarget, _ value: String) {
        guard let session else { return }
        var target = shown.target, queued = false
        let bytes = Array(value.utf8)
        if !bytes.withUnsafeBufferPointer({
            exact_session_text(session, &target, shown.authority.raw, $0.baseAddress, $0.count, &queued)
        }) {
            refuse(sessionError())
        }
        if queued { runPosted(shown: true) }
    }
#endif
}
