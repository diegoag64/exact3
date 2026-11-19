import UIKit

func fieldAcceptance(_ host: SessionView, _ id: UInt32, _ complete: @escaping ([String]) -> Void) {
    host.seedOverride = argument("--applier-seed") ?? ""
    guard let field = host.views[id] as? UITextField else { complete(["field: native UITextField missing"]); return }
    var failures: [String] = []
    var stage = "accepted input", finished = false, width = Float(host.viewport.width)
    func finish() { guard !finished else { return }; finished = true; host.afterPresentation = nil; complete(failures) }
    DispatchQueue.main.asyncAfter(deadline: .now() + 12) { if !finished { failures.append("field: timed out at " + stage); finish() } }
    func check(_ condition: Bool, _ message: String) { if !condition { failures.append("field: " + message) } }
    func selection() -> [Int] {
        guard let range = field.selectedTextRange else { return [] }
        return [field.offset(from: field.beginningOfDocument, to: range.start), field.offset(from: field.beginningOfDocument, to: range.end)]
    }
    func inspect() -> [String: Any] {
        let bytes = Array("{\"inspect\":true}".utf8)
        let text = bytes.withUnsafeBufferPointer { b in stringBytes { exact_session_drive(host.session!, b.baseAddress, b.count, $0) } }
        return try! JSONSerialization.jsonObject(with: Data(text.utf8)) as! [String: Any]
    }
    func settled(_ body: @escaping () -> Void) { host.afterPresentation = { host.afterPresentation = nil; body() } }
    func revise() { width += 1; check(exact_session_resize(host.session!, width, Float(host.viewport.height), host.font), "revision refused"); host.take() }
    check(field.becomeFirstResponder(), "platform refused first responder")
    let shown = host.snapshot!.header.revision, generation = host.snapshot!.node(id)!.generation
    field.text = "Accepted"; settled {
        check(host.snapshot!.text(id) == "Accepted" && field.text == "Accepted", "accepted Text does not show the engine publication")
        let turns = inspect()["turns"] as! [[String: Any]]
        let event = turns.compactMap { (($0["cause"] as? [String: Any])?["Event"] as? [String: Any])?["Shown"] as? [String: Any] }.last!
        check((event["revision"] as? NSNumber)?.uint64Value == shown && (event["generation"] as? NSNumber)?.uint32Value == generation && ((event["input"] as? [String: Any])?["Text"] as? [String: Any])?["text"] as? String == "Accepted", "Text does not carry the displayed target and value")
        let priorSeed = host.seedOverride
        stage = "rejected input"
        field.text = "Rejected"; settled {
            check(field.text == "Accepted" && host.snapshot!.text(id) == "Accepted", "engine-refused keystroke stays in the field")
            check((inspect()["turns"] as! [[String: Any]]).last?["verdict"] as? String == "Dropped", "rejection did not reach the engine")
            let start = field.position(from: field.beginningOfDocument, offset: 1)!, end = field.position(from: field.beginningOfDocument, offset: 3)!
            field.selectedTextRange = field.textRange(from: start, to: end)
            let before = selection()
            stage = "retained selection"
            settled {
                check(field.isFirstResponder && host.views[id] === field, "retained node loses first responder")
                check(selection() == before, "unchanged text revision moves caret")
                field.setMarkedText("compose", selectedRange: NSRange(location: 2, length: 1))
                let marked = field.markedTextRange.map { field.text(in: $0) ?? "" }, selected = selection()
                stage = "retained composition"
                settled {
                    check(field.markedTextRange.map { field.text(in: $0) ?? "" } == marked && marked != nil, "unchanged text revision drops marked text")
                    check(selection() == selected, "composition revision moves caret")
                    field.unmarkText(); field.sendActions(for: .editingChanged)
                    stage = "composition commit"
                    // Opening the list destroys this incarnation, even while the keyboard is up.
                    settled {
                        stage = "destroyed responder"
                        settled {
                            check(host.snapshot!.node(id) == nil && !field.isFirstResponder && field.superview == nil, "destroyed node keeps first responder")
                            finish()
                        }
                        host.open("/")
                    }
                }
                revise()
            }
            revise()
        }
        host.seedOverride = "field-target-generation-zero"
        field.sendActions(for: .editingChanged)
        host.seedOverride = priorSeed
    }
    field.sendActions(for: .editingChanged)
}
