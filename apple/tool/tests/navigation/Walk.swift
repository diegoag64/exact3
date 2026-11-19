import UIKit
final class WalkKeyboard {
    private var observers = [NSObjectProtocol]()
    private(set) var shows = 0, hides = 0
    init() {
        let center = NotificationCenter.default
        observers = [
            center.addObserver(forName: UIResponder.keyboardDidShowNotification, object: nil, queue: .main) { [weak self] _ in self?.shows += 1 },
            center.addObserver(forName: UIResponder.keyboardWillHideNotification, object: nil, queue: .main) { [weak self] _ in self?.hides += 1 },
        ]
    }
    deinit { observers.forEach(NotificationCenter.default.removeObserver) }
}

#if APPEARANCE && DEVELOPMENT
extension SessionView {
    func observePaintCommit() {
        guard argument("--navigation-walk") != nil,
              let colour = navigation.values.first?.topViewController?.view.backgroundColor else { return }
        operationWork["mounted-backing"] = Int(colour.cgColor.alpha)
    }
}
#endif

// Simulator acceptance calls the handlers below URL delivery and touch dispatch.
extension FrameObserver {
    func navigationWalk(_ controller: ScreenController) -> Bool {
        guard let file = argument("--navigation-walk"), let name = argument("--tree"),
              let h = controller.sessions.first else { return false }
        do {
            let bytes = try Data(contentsOf: Bundle.main.bundleURL.appendingPathComponent(file))
            guard let steps = try JSONSerialization.jsonObject(with: bytes) as? [[String: String]] else {
                throw NSError(domain: "navigation walk needs steps with string values", code: 1)
            }
            guard let window = h.window else { return true }
            if walk.count > walkNext {
                let permit = document("\(name).\(walkNext).advance")
                guard FileManager.default.fileExists(atPath: permit.path) else { return true }
                try FileManager.default.removeItem(at: permit)
                let step = steps[walkNext]
                walkNext += 1
                walkStart = CACurrentMediaTime()
                try drive(step, controller, h, window)
                ticks = 0
                return true
            }
            if steps.contains(where: { $0["focus"] != nil }) {
                if walkKeyboard == nil { walkKeyboard = WalkKeyboard() }
                if walk.count > 0 && CACurrentMediaTime() - walkStart < 0.5 { return true }
                if walk.count > 0 && steps[walk.count - 1]["focus"] != nil,
                   walkKeyboard?.shows == 0 && CACurrentMediaTime() - walkStart < 4 { return true }
            }
            if walk.count > 0 && (steps[walk.count - 1]["retire"] != nil || steps[walk.count - 1]["fill"] != nil || steps[walk.count - 1]["animated-edits"] != nil || steps[walk.count - 1]["reopen-sheet"] != nil) && CACurrentMediaTime() - walkStart < 1.5 { return true }
            if walk.count > 0 && steps[walk.count - 1]["back"] != nil && CACurrentMediaTime() - walkStart < 0.6 { return true }
            if walk.count > 0 && steps[walk.count - 1]["wait-for-clock"] != nil && CACurrentMediaTime() - walkStart < 0.65 { return true }
#if ALERTS
            if h.dialogues.moving || controller.presentedViewController?.isBeingDismissed == true { return true }
#endif
            let labels = h.views.compactMap { id, v -> [String: Any]? in
                guard v is UILabel || v is UIButton else { return nil }
                let text = (v as? UILabel)?.text ?? (v as? UIButton)?.title(for: .normal) ?? ""
                let frame = v.convert(v.bounds, to: window).intersection(window.bounds)
                var at: UIView? = v, shown = v.window === window && !frame.isNull && !frame.isEmpty
                while let a = at { shown = shown && !a.isHidden && a.alpha > 0.01; at = a.superview }
                return ["node": id, "text": text, "frame": rect(frame.isNull ? .zero : frame),
                    "shown": shown, "selected": v.accessibilityTraits.contains(.selected)]
            }
            var reading: [String: Any] = ["labels": labels, "refusal": h.failure?.text ?? "", "milliseconds": (CACurrentMediaTime()-walkStart)*1000]
#if ALERTS
            reading["modal"] = controller.presentedViewController != nil
            reading["alert"] = controller.presentedViewController is UIAlertController
            var modalDepth = 0, modal = controller.presentedViewController
            while let presented = modal { modalDepth += 1; modal = presented.presentedViewController }
            reading["modalDepth"] = modalDepth
            if walk.count > 0, steps[walk.count - 1]["dismiss-sheet"] != nil {
                reading["dismissalPending"] = h.dialogues.pending != nil
            }
            if let snapshot = h.snapshot {
                reading["dialogCoverage"] = snapshot.all.compactMap { id -> [String: Any]? in
                    guard let _: ExactSceneDialog = snapshot.row(id, .dialog) else { return nil }
                    return ["node": id, "parent": snapshot.parent(id), "inert": snapshot.inert(id),
                            "controller": h.dialogues.controllers[id] != nil]
                }
            }
#endif
            if let nav = h.navigation.values.first(where: { $0.view.window === window && !$0.view.isHidden }),
               let parent = nav.view.superview, let top = nav.topViewController?.view {
                let presented = controller.presentedViewController?.view
                reading["stack"] = ["parent": String(describing: type(of: parent)),
                    "frame": rect(top.convert(top.bounds, to: window)),
                    "bar": rect(nav.navigationBar.convert(nav.navigationBar.bounds, to: window)),
                    "barHidden": nav.isNavigationBarHidden,
                    "contentFrame": rect(top.convert(top.safeAreaLayoutGuide.layoutFrame, to: window)),
                    "navigationFrame": rect(nav.view.convert(nav.view.bounds, to: window)),
                    "backing": top.backgroundColor?.resolvedColor(with: top.traitCollection).cgColor.alpha ?? -1,
                    "entryBackings": nav.viewControllers.map { $0.view.backgroundColor?.cgColor.alpha ?? -1 },
                    "opaque": nav.view.isOpaque,
                    "insidePresentedController": presented.map { nav.view.isDescendant(of: $0) } ?? false,
                    "ownedByPresentedController": nav.parent != nil && nav.parent === controller.presentedViewController]
            }
            if let scroll = h.views.values.compactMap({ $0 as? UIScrollView }).first {
                reading["scroll"] = rect(scroll.convert(scroll.bounds, to: window))
            }
            if let field = h.views.values.compactMap({ $0 as? UITextField }).first(where: { $0.window === window }) {
                let owner = h.navigation.first { field.isDescendant(of: $0.value.view) }
                let shows = walkKeyboard?.shows ?? 0, hides = walkKeyboard?.hides ?? 0
                reading["field"] = ["focused": field.isFirstResponder, "outlet": owner?.key ?? 0,
                    "ownerBranch": owner?.value.view.superview.map { String(describing: type(of: $0)) } ?? "",
                    "keyboard": shows > hides, "keyboardShows": shows, "keyboardHides": hides]
            }
#if FIELD
            if let edit = editField(h) {
                reading["edit"] = ["text": edit.text ?? "", "marked": edit.markedTextRange != nil,
                                   "selection": selection(edit), "enabled": edit.isEnabled]
                reading["mirroredEdit"] = h.views.values.first(where: { $0.accessibilityLabel == "Mirror" })
                    .flatMap { ($0 as? UITextField)?.text }
            }
#endif
            reading["hits"] = Dictionary(h.views.values.compactMap { view -> (String, String)? in
                guard let c = view as? UIControl, let name = c.accessibilityLabel, c.window === window else { return nil }
                let r = c.convert(c.bounds, to: window)
                var hit = window.hitTest(CGPoint(x: r.midX, y: r.midY), with: nil)
                while let view = hit, !(view is UIControl) { hit = view.superview }
                return (name, hit?.accessibilityLabel ?? "")
            }, uniquingKeysWith: { first, _ in first })
#if DEVELOPMENT
            reading["work"] = h.operationWork; h.operationWork = [:]
#endif
#if TABS_ACCEPTANCE
            reading["queries"] = Dictionary(uniqueKeysWithValues: h.views.compactMap { id, view -> (String, [String])? in
                guard let label = view as? UILabel, ["first", "second", "detail"].contains(label.text ?? "") else { return nil }
                return (label.text!, (try? h.observedTexts(id)) ?? [])
            })
#endif
            if walk.isEmpty && CommandLine.arguments.contains("--paint-references") {
                reading["paintReferences"] = installPaintReferences(in: window)
            }
            walk.append(reading)
            if walkNext < steps.count {
                write("\(name).\(walkNext)", controller)
                return true
            }
            return false
        } catch {
            h.refuse("navigation walk: \(error)")
            walk.append(["labels": [], "refusal": h.failure?.text ?? String(describing: error)])
            write("\(name).\(walkNext)", controller)
            return false
        }
    }

    private func installPaintReferences(in window: UIWindow) -> [[Double]] {
        let points = [CGPoint(x: 16, y: 220), CGPoint(x: 40, y: 220)]
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        for (point, colour) in zip(points, [UIColor.black, .white]) {
            let swatch = CALayer()
            swatch.frame = CGRect(x: point.x - 6, y: point.y - 6, width: 12, height: 12)
            swatch.backgroundColor = colour.cgColor
            swatch.zPosition = 1
            window.layer.addSublayer(swatch)
        }
        if argument("--applier-seed") == "holds-launch-dissolve" {
            let launch = CALayer()
            launch.frame = window.bounds
            launch.backgroundColor = UIColor.systemBackground
                .resolvedColor(with: window.traitCollection).cgColor
            launch.opacity = 0.02
            launch.zPosition = 2
            window.layer.addSublayer(launch)
        }
        return points.map { [Double($0.x), Double($0.y)] }
    }

    private func drive(_ step: [String: String], _ controller: ScreenController, _ h: SessionView, _ window: UIWindow) throws {
        if let url = step["open"] { controller.open(url) }
        if step["back"] != nil {
            guard let nav = h.navigation.values.first, let entering = nav.viewControllers.dropLast().last else {
                throw NSError(domain: "walk Back requires two entries", code: 1)
            }
            walk[walk.count-1]["enteringBacking"] = entering.view.backgroundColor?.cgColor.alpha ?? -1
            nav.popViewController(animated: true)
        }
        if let style = step["appearance"] { window.overrideUserInterfaceStyle = style == "dark" ? .dark : .light }
        if let offset = step["scroll"].flatMap(Double.init),
           let scroll = h.views.values.compactMap({ $0 as? UIScrollView }).first {
            scroll.setContentOffset(CGPoint(x: 0, y: offset), animated: false)
        }
        if let name = step["focus"] {
            guard let field = h.views.values.compactMap({ $0 as? UITextField }).first(where: { $0.accessibilityLabel == name }),
                  field.becomeFirstResponder() else { throw NSError(domain: "walk cannot focus \(name)", code: 1) }
        }
#if NATIVE_HINTS
        if let count = step["fill"].flatMap(Int.init) {
            let useLabel = h.seeded("field-fills-label")
            guard let control = h.views.values.first(where: {
                $0.accessibilityLabel == "Fill queue" && (useLabel ? $0 is UILabel : $0 is UIButton)
            }),
                  let snapshot = h.snapshot, let node = snapshot.node(control.tag), let session = h.session else {
                throw NSError(domain: "queue fill control is absent", code: 1)
            }
            var target = ExactSceneTarget(revision: snapshot.header.revision, node: node.node, generation: node.generation)
            for _ in 0..<count {
                guard postActivation(session, &target) else { throw NSError(domain: h.sessionError(), code: 1) }
            }
            walk[walk.count - 1]["fillTarget"] = ["accepted": count, "button": control is UIButton, "node": node.node]
        }
#endif
#if FIELD
        if let edit = editField(h) {
            if let values = step["edits"] {
                for value in values.split(separator: ",") {
                    edit.text = String(value)
                    edit.sendActions(for: .editingChanged)
                }
            }
            if let value = step["buffer-before-ack"] {
                let checkpoint = walk.count - 1
                DispatchQueue.main.async {
                    self.walk[checkpoint]["ackBeforeBuffer"] = h.acknowledgement != nil
                    self.walk[checkpoint]["textBeforeBuffer"] = edit.text
                    edit.text = value
                }
            }
            if let count = step["animated-edits"].flatMap(Int.init),
               let nav = h.navigation.values.first {
                let frame = h.frame
                _ = h.resize(frame.insetBy(dx: 1, dy: 0))
                let fade = CABasicAnimation(keyPath: "opacity")
                fade.fromValue = 0.4; fade.toValue = 1; fade.duration = 1
                nav.navigationBar.layer.add(fade, forKey: "field-bar-test")
                let checkpoint = walk.count - 1
                for index in 1...count {
                    DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(50 + index * 25)) {
                        if h.acknowledgement != nil && h.barsMoving() {
                            let moving = self.walk[checkpoint]["editsDuringBar"] as? Int ?? 0
                            self.walk[checkpoint]["editsDuringBar"] = moving + 1
                        }
                        edit.text = "Moving \(index)"
                        edit.sendActions(for: .editingChanged)
                        if h.failure?.text?.contains("QueueFull") == true {
                            self.walk[checkpoint]["barRefusal"] = h.failure?.text
                        }
                    }
                }
            }
            if let value = step["candidate"] {
                let action = #selector(SessionView.edit(_:))
                edit.removeTarget(h, action: action, for: .editingChanged)
                edit.setMarkedText(value, selectedRange: NSRange(location: 1, length: 0))
                edit.unmarkText()
                edit.selectedTextRange = edit.textRange(from: edit.endOfDocument, to: edit.endOfDocument)
                edit.addTarget(h, action: action, for: .editingChanged)
                edit.sendActions(for: .editingChanged)
            }
            if let value = step["edit"] {
                guard edit.isFirstResponder || edit.becomeFirstResponder() else {
                    throw NSError(domain: "walk cannot become first responder for an edit", code: 1)
                }
                if let replacement = step["rewrite-reference"] {
                    let reference = UITextField(frame: edit.frame)
                    reference.text = value
                    reference.selectedTextRange = reference.textRange(from: reference.endOfDocument, to: reference.endOfDocument)
                    reference.text = replacement
                    walk[walk.count - 1]["rewriteSelection"] = selection(reference)
                }
                edit.text = value
                edit.selectedTextRange = edit.textRange(from: edit.endOfDocument, to: edit.endOfDocument)
                edit.sendActions(for: .editingChanged)
                if let count = step["fill"].flatMap(Int.init) {
                    let checkpoint = walk.count - 1
                    walk[checkpoint]["afterRefusedEdit"] = edit.text
                    DispatchQueue.main.async {
                        self.walk[checkpoint]["editRefusal"] = h.failure?.text
                        for _ in 0..<count { h.runPosted() }
                    }
                }
            }
            if let value = step["compose"] ?? step["compose-undelivered"] {
                guard edit.becomeFirstResponder() else { throw NSError(domain: "walk cannot compose", code: 1) }
                let action = #selector(SessionView.edit(_:))
                if step["compose-undelivered"] != nil { edit.removeTarget(h, action: action, for: .editingChanged) }
                edit.setMarkedText(value, selectedRange: NSRange(location: 1, length: 0))
                if step["compose-undelivered"] != nil { edit.addTarget(h, action: action, for: .editingChanged) }
            }
            if step["deliver-marked"] != nil { edit.sendActions(for: .editingChanged) }
            if step["unmark"] != nil || step["commit-marked"] != nil {
                // Ending composition need not deliver another edit.
                let action = #selector(SessionView.edit(_:))
                edit.removeTarget(h, action: action, for: .editingChanged)
                edit.unmarkText()
                edit.addTarget(h, action: action, for: .editingChanged)
                if step["commit-marked"] != nil {
                    walk[walk.count - 1]["committedBuffer"] = edit.text
                    edit.sendActions(for: .editingChanged)
                }
            }
            if let value = step["undelivered"] {
                guard edit.markedTextRange == nil else { throw NSError(domain: "walk edit has marked text", code: 1) }
                edit.text = value
            }
        }
#endif
#if CLOCK
        if step["wake"] != nil, let session = h.session {
            // Deliver the deadline now, through the same entry and take as the timer.
            if !exact_session_wake(session, hostNow() + 60_000) { h.refuse(h.sessionError()) }
            h.take()
        }
#endif
#if ALERTS
        if let name = step["show-dialog"] {
            guard let snapshot = h.snapshot,
                  let id = h.dialogues.controllers.keys.first(where: { snapshot.name($0) == name }) else {
                throw NSError(domain: "walk dialog absent: \(name)", code: 1)
            }
            h.dialogues.show(id)
        }
        if let attempt = step["dismiss-sheet"] {
            guard let sheet = h.dialogues.owner(), let presenter = sheet.presentingViewController,
                  let presentation = sheet.presentationController, let session = h.session else {
                throw NSError(domain: "dismissal walk needs a presented session sheet", code: 1)
            }
            let checkpoint = walk.count - 1, previous = h.dialogues.request
            h.dialogues.presentationControllerDidAttemptToDismiss(presentation)
            walk[checkpoint]["dismissalPosted"] = h.dialogues.request == previous ? 0 : h.dialogues.request
            if attempt == "retire" {
                let visit = UInt32(clamping: presenter.view.tag), viewport = h.viewport
                guard h.dialogues.controllers[visit] === presenter else {
                    throw NSError(domain: "dismissal walk needs a visit presenter below the session sheet", code: 1)
                }
                h.open("/second")
                walk[checkpoint]["visitRetired"] = h.dialogues.controllers[visit] == nil
                _ = h.resize(h.frame.insetBy(dx: 12, dy: 0))
                walk[checkpoint]["dismissalResized"] = h.viewport != viewport
                var decision = ExactSceneNativeDecision()
                if exact_session_native_decision(session, &decision) {
                    walk[checkpoint]["decisionAtResize"] = decision.request
                }
            }
        }
#endif
#if ALERTS
        if let source = step["replace-dialog-generation"] {
            guard let held = h.snapshot, let owner = h.dialogues.owner(),
                  owner.presentingViewController != nil, let node = held.node(owner.view.tag),
                  var fixture = try JSONSerialization.jsonObject(with: Data(source.utf8)) as? [String: Any] else {
                throw NSError(domain: "generation check needs a presented dialog", code: 1)
            }
            let header = held.header
            fixture["header"] = ["session": header.session, "revision": header.revision + 1, "base": 0,
                                 "schema": header.schema, "generation": header.generation, "whole": 1,
                                 "tables": header.tables, "roots": 1]
            fixture["nodes"] = [["node": node.node, "generation": node.generation + 1, "kind": node.kind,
                                 "flags": node.flags, "x": node.x, "y": node.y, "width": node.width,
                                 "height": node.height, "children_offset": 1, "children_count": 0]]
            fixture["children"] = [node.node]
            let data = try JSONSerialization.data(withJSONObject: fixture)
            guard let raw = data.withUnsafeBytes({ b in exact_revision_fixture(b.bindMemory(to: UInt8.self).baseAddress, b.count) }) else {
                throw NSError(domain: "replacement generation fixture did not decode", code: 1)
            }
            let replacement = Snapshot()
            try replacement.apply(Revision(raw))
            guard replacement.node(node.node)?.generation == node.generation + 1 else {
                throw NSError(domain: "replacement generation did not apply", code: 1)
            }
            h.snapshot = replacement
            h.dialogues.close(node.node)
            h.snapshot = held
        }
#endif
#if FIELD && ALERTS
        if step["retire"] != nil || step["reopen-sheet"] != nil {
            try retireVisitSheet(reopen: step["reopen-sheet"], h)
        }
#endif
#if FIELD
        if step["dispose-secure-field"] != nil {
            guard let field = editField(h), field.isSecureTextEntry else {
                throw NSError(domain: "dispose check needs a mounted secure field", code: 1)
            }
            field.text = "Pending"
            field.sendActions(for: .editingChanged)
            h.dispose()
            walk[walk.count - 1]["disposedField"] =
                h.session == nil && (field.text ?? "").isEmpty
        }
#endif
        if let name = step["press"] {
            guard let c = h.views.values.compactMap({ $0 as? UIControl }).first(where: { $0.accessibilityLabel == name }) else { throw NSError(domain: "walk control absent: \(name)", code: 1) }
            let r = c.convert(c.bounds, to: window)
            guard window.hitTest(CGPoint(x: r.midX, y: r.midY), with: nil) === c else { throw NSError(domain: "walk control covered: \(name)", code: 1) }
            c.sendActions(for: .touchUpInside)
        }
    }
#if NATIVE_HINTS
    private func postActivation(_ session: UnsafeMutableRawPointer, _ target: inout ExactSceneTarget) -> Bool {
        var empty: UInt8 = 0
        return exact_session_native(session, &target, SceneNativeEvent.activate.rawValue, 0, &empty, 0)
    }
#endif
#if FIELD && ALERTS
    private func retireVisitSheet(reopen draft: String?, _ h: SessionView) throws {
        guard let session = h.session, let snapshot = h.snapshot, let field = editField(h),
              let node = snapshot.node(field.tag), let sheet = h.dialogues.owner(),
              sheet.presentingViewController != nil, let dialog = snapshot.node(sheet.view.tag) else {
            throw NSError(domain: "reopen check needs a presented sheet with a draft", code: 1)
        }
        var target = ExactSceneTarget(revision: snapshot.header.revision, node: node.node, generation: node.generation)
        for _ in 0..<16 {
            guard postActivation(session, &target) else {
                throw NSError(domain: h.sessionError(), code: 1)
            }
        }
        // Hold the real queue until the tab switch, or until the sheet is presented again.
        let checkpoint = walk.count - 1
        walk[checkpoint]["fullAtRetirement"] = !postActivation(session, &target) && h.sessionError().contains("QueueFull")
        h.open("/second")
        walk[checkpoint]["retirementRefusal"] = h.failure?.text
        guard draft != nil else {
            for _ in 0..<16 { h.runPosted() }
            return
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(400)) {
            h.open("/")
            self.walk[checkpoint]["sameSheet"] = h.snapshot?.node(dialog.node)?.generation == dialog.generation
            var probe = ExactSceneTarget(revision: snapshot.header.revision, node: node.node, generation: node.generation)
            self.walk[checkpoint]["fullAtReopen"] = !self.postActivation(session, &probe) && h.sessionError().contains("QueueFull")
            h.dialogues.show(dialog.node)
            self.walk[checkpoint]["reopened"] = h.dialogues.controllers[dialog.node]?.presentingViewController != nil
            for _ in 0..<16 { h.runPosted() }
#if DEVELOPMENT
            if h.seeded("dialog-retries-refused-retirement") {
                let retired = ExactSceneTarget(revision: snapshot.header.revision, node: dialog.node, generation: dialog.generation)
                DispatchQueue.main.async { h.nativeInput(retired, .close) }
            }
#endif
        }
    }
#endif
#if FIELD
    private func editField(_ host: SessionView) -> UITextField? {
        host.views.values.first { $0.accessibilityLabel == "Edit" } as? UITextField
    }
    private func selection(_ field: UITextField) -> [Int] {
        guard let range = field.selectedTextRange else { return [] }
        return [field.offset(from: field.beginningOfDocument, to: range.start),
                field.offset(from: field.beginningOfDocument, to: range.end)]
    }
#endif
}
