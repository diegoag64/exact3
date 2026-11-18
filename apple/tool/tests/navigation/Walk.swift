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
            if walk.count > 0 && steps[walk.count - 1]["back"] != nil && CACurrentMediaTime() - walkStart < 0.6 { return true }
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
        if let name = step["press"] {
            guard let c = h.views.values.compactMap({ $0 as? UIControl }).first(where: { $0.accessibilityLabel == name }) else { throw NSError(domain: "walk control absent: \(name)", code: 1) }
            let r = c.convert(c.bounds, to: window)
            guard window.hitTest(CGPoint(x: r.midX, y: r.midY), with: nil) === c else { throw NSError(domain: "walk control covered: \(name)", code: 1) }
            c.sendActions(for: .touchUpInside)
        }
    }
}
