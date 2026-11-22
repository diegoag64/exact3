import UIKit
extension SessionView: UINavigationControllerDelegate {
    func entryGroups() -> [UInt32: [ExactSceneEntry]] {
#if NATIVE_HINTS
        let entries = snapshot?.entries ?? []
        let tabbed = entries.contains { $0.presented_stack != 0 }
        var groups: [UInt32: [ExactSceneEntry]] = [:]
        for entry in entries where entry.outlet != 0 && (!tabbed || entry.presented_stack != 0) {
            groups[entry.outlet, default: []].append(entry)
        }
#if DEVELOPMENT
        if seeded("appends-unbound-tab"), let outlet = groups.keys.sorted().first {
            groups[outlet]! += (snapshot?.entries ?? []).filter { $0.node == 0 && $0.outlet == 0 }
        }
#endif
        return groups
#else
        var outlet: UInt32 = 0, groups: [UInt32: [ExactSceneEntry]] = [:]
        for entry in snapshot?.entries ?? [] {
            if entry.node != 0 { outlet = entry.outlet }
            groups[outlet, default: []].append(entry)
        }
        return groups
#endif
    }
    func entriesForPop(_ outlet: UInt32) -> [ExactSceneEntry] {
#if DEVELOPMENT
        if seed == "mixes-outlets" { return snapshot!.entries.filter { $0.outlet == navigation.keys.min() || $0.node == 0 } }
#endif
        return entryGroups()[outlet] ?? []
    }
    func entryContent(_ entry: ExactSceneEntry) -> CGRect {
#if NAV_CHROME
        return chromeRect(entry)
#else
        return navigation[entry.outlet]?.topViewController?.view.safeAreaLayoutGuide.layoutFrame ?? bounds
#endif
    }
    func presentEntries() throws {
        guard let snapshot = snapshot else { return }
        let entries = snapshot.entries
#if NATIVE_HINTS
        // A realised visit can keep content while its stack is off screen.
        // Its controller holds that content outside the presented hierarchy.
        for entry in entries where entry.node != 0 && entry.presented_stack == 0 && controllers[entry.visit] == nil {
            _ = entryController(entry)
        }
#endif
        installing = true
        defer { installing = false }
        var stacks: [UInt32: [UIViewController]] = [:]
        for (outlet, group) in entryGroups() {
#if DEVELOPMENT
          let resets = seeded("resets-tab-stack") && group.count > 1 && group.last.flatMap { controllers[$0.visit] }.map { c in navigation[outlet]?.viewControllers.contains(c) == false } == true
#endif
          for entry in group {
#if NATIVE_HINTS
            let controller = entryController(entry)
#else
            let controller = controllers[entry.visit] ?? UIViewController()
            if controllers[entry.visit] == nil {
                let content = SceneContent(); content.host = self; content.tag = Int(entry.node); controller.view = content
                controller.view.backgroundColor = .systemBackground
                if seeded("forces-back-title") { controller.navigationItem.backButtonTitle = "Back" }
            }
            controller.view.tag = Int(entry.node)
            controllers[entry.visit] = controller
#endif
            stacks[outlet, default: []].append(controller)
          }
#if DEVELOPMENT
          if resets { stacks[outlet]?.removeLast() }
          if seeded("blank-tab-top") { stacks[outlet, default: []].append(UIViewController()) }
#endif
        }
        for (outlet, nav) in navigation {
            let retained = nav.viewControllers.filter { c in stacks[outlet]?.contains(where: { $0 === c }) == true }
            if retained != nav.viewControllers {
#if NATIVE_HINTS && DEVELOPMENT
                worked("navigation-stack", outlet)
#endif
                nav.setViewControllers(retained, animated: false)
            }
        }
        for outlet in Array(navigation.keys) where stacks[outlet] == nil {
#if DEVELOPMENT
            if seed == "keeps-outlet" { continue }
#endif
            let nav = navigation.removeValue(forKey: outlet)!
#if ROUTED_PAINT
            navigationAncestors.removeValue(forKey: outlet)
#endif
            worked("navigation-remove",outlet); nav.willMove(toParent: nil); nav.view.removeFromSuperview(); nav.removeFromParent()
        }
        for (outlet, stack) in stacks.sorted(by: { (snapshot.all.firstIndex(of:$0.key) ?? 0) < (snapshot.all.firstIndex(of:$1.key) ?? 0) }) {
            let nav = navigation[outlet] ?? UINavigationController()
            if navigation[outlet] == nil {
                nav.delegate = self; nav.interactivePopGestureRecognizer?.isEnabled = false
                var responder: UIResponder? = self
                while responder != nil && !(responder is UIViewController) { responder = responder?.next }
                if let owner = responder as? UIViewController { owner.addChild(nav) }
                worked("navigation-insert",outlet); addSubview(nav.view); nav.view.frame = bounds; nav.didMove(toParent: nav.parent)
                navigation[outlet] = nav
            }
            if nav.viewControllers != stack {
#if NATIVE_HINTS && DEVELOPMENT
                worked("navigation-stack", outlet)
#endif
                nav.setViewControllers(stack, animated: false)
            }
            nav.view.layoutIfNeeded()
        }
        layoutEntries()
        for visit in Array(controllers.keys) where !entries.contains(where: { $0.visit == visit }) { controllers.removeValue(forKey: visit) }
    }
#if NATIVE_HINTS
    private func entryController(_ entry: ExactSceneEntry) -> UIViewController {
        if let controller = controllers[entry.visit] {
            controller.view.tag = Int(entry.node)
            return controller
        }
        let controller = UIViewController()
        let content = SceneContent(); content.host = self; content.tag = Int(entry.node)
        content.backgroundColor = .systemBackground
        controller.view = content
        if seeded("forces-back-title") { controller.navigationItem.backButtonTitle = "Back" }
        controllers[entry.visit] = controller
        return controller
    }
#endif
    func layoutEntries() {
#if DEVELOPMENT && OBSERVATION
        let countCoverWork = argument("--viewport-cover-work") != nil
#if VIEWPORT
        func readCover() -> Bool {
            if countCoverWork { operationWork["cover-flag-reads", default: 0] += 1 }
            return viewportCover
        }
#endif
#endif
#if NATIVE_HINTS
        let tabbedDelta = snapshot?.header.whole == 0 && snapshot?.entries.contains { $0.presented_stack != 0 } == true
        var orderParents: Set<ObjectIdentifier> = []
#endif
        for (outlet, nav) in navigation {
            let placed = snapshot?.entries.contains(where: { $0.node == outlet }) == true && !seeded("stack-in-own-entry") ? nil : placement(outlet)
            var frame = bounds
            if let (parent, rect) = placed {
                frame = parent.convert(rect, to: self); frame.size.width = min(frame.width, max(0, bounds.maxX-frame.minX))
#if DEVELOPMENT && OBSERVATION
                if countCoverWork { operationWork["placed-outlets", default: 0] += 1 }
#endif
#if VIEWPORT
#if DEVELOPMENT && OBSERVATION
                let cover = readCover()
                if countCoverWork && seeded("repeats-cover-read") { _ = readCover() }
#else
                let cover = viewportCover
#endif
                let chrome = cover && !seeded("measure-caltrain-home-hidden-bar") ? 0 :
                    nav.navigationBar.frame.maxY + nav.view.safeAreaInsets.bottom
                frame.size.height = min(frame.height + chrome, max(0, bounds.maxY - frame.minY))
#else
                frame.size.height = min(frame.height + nav.navigationBar.frame.maxY + nav.view.safeAreaInsets.bottom, max(0, bounds.maxY-frame.minY))
#endif
            }
#if ROUTED_PAINT
            if installing && !seeded("installs-fallback-parent") {
                if let parent = nav.view.superview { nav.view.frame = convert(frame, to: parent) }
                nav.view.layoutIfNeeded()
                continue
            }
            var target = seeded("lifts-stack-outside-wrapper") ? self : placed?.0 ?? self
            if installing || navigationAncestors[outlet] == nil {
                var backing: UIView?
                if !installing, let snapshot = snapshot {
                    var ancestors = Set<UInt32>()
                    for _ in 0..<(seeded("root-paint-excess-work") ? 16 : 1) {
                        var at = Int64(nav.topViewController?.view.tag ?? 0)
                        while at >= 0 {
                            let id = UInt32(at); ancestors.insert(id); at = navigationParent(snapshot, id)
                            guard at >= 0, backing == nil,
                                  !seeded("lifts-stack-outside-wrapper"),
                                  let view = views[UInt32(at)], layers[UInt32(at)] != nil, !view.isDescendant(of: nav.view),
                                  view.convert(view.bounds, to: target).contains(placed?.1 ?? bounds),
                                  target.isDescendant(of: view) || view.isDescendant(of: target) else { continue }
                            backing = view
                            if !seeded("root-paint-in-front") && (view.isDescendant(of: target) || seeded("root-paint-lifts-scroll")) { target = view }
                        }
                    }
                    navigationAncestors[outlet] = ancestors
                }
                let clear = backing.flatMap { layers[UInt32($0.tag)]?.backgroundColor?.alpha } == 1 || (backing != nil && seeded("root-paint-clears-nonfill"))
                for entry in nav.viewControllers where entry === nav.topViewController || !seeded("keeps-covered-backing") {
                    let content = entry.view!, clear = clear && entry === nav.topViewController
                    let background: UIColor = clear ? .clear : .systemBackground
                    if content.backgroundColor != background { content.backgroundColor = background }
                    if content.isOpaque == clear { content.isOpaque = !clear }
                }
                if seeded("root-paint-dropped"), let backing = backing { layers[UInt32(backing.tag)]?.isHidden = true }
            } else {
                target = nav.view.superview ?? target
            }
#else
            let target = seeded("lifts-stack-outside-wrapper") ? self : placed?.0 ?? self
#endif
            if nav.view.superview !== target {
                worked("navigation-insert", outlet)
#if NATIVE_HINTS
                orderParents.insert(ObjectIdentifier(target))
#endif
#if ALERTS
                attachStack(nav, to: target)
#else
                target.addSubview(nav.view)
#endif
            }
            nav.view.frame = convert(frame, to:target); nav.view.layoutIfNeeded()
        }
#if NATIVE_HINTS
        if tabbedDelta && orderParents.isEmpty { return }
#endif
        if !seeded("skips-order"), let snapshot = snapshot {
            for id in mountOrder(snapshot.all) {
#if NATIVE_HINTS
                if tabbedDelta {
                    let parents = [navigation[id]?.view.superview, views[id]?.superview]
                    guard parents.compactMap({ $0.map(ObjectIdentifier.init) }).contains(where: orderParents.contains) else { continue }
                }
#endif
#if DEVELOPMENT
                if navigation[id]?.view.superview != nil { worked("ordered", id) }
                if views[id]?.superview != nil { worked("ordered", id) }
#endif
                if let view = navigation[id]?.view { view.superview?.bringSubviewToFront(view) }
                if let view = views[id] {
                    view.superview?.bringSubviewToFront(view)
#if APPEARANCE
                    if let layer = layers[id], !seeded("leaves-loose-paint-behind") { view.layer.superlayer?.insertSublayer(layer,below:view.layer) }
#endif
                }
            }
        }
    }
#if ALERTS
    func attachStack(_ nav: UINavigationController, to target: UIView, owner: UIViewController? = nil) {
        let controller = owner ?? (sequence(first: target as UIResponder, next: { $0.next }).first { $0 is UIViewController } as? UIViewController)
        guard let controller = controller, nav.parent !== controller else { target.addSubview(nav.view); return }
        nav.willMove(toParent: nil); nav.view.removeFromSuperview()
        nav.removeFromParent(); controller.addChild(nav)
        target.addSubview(nav.view); nav.didMove(toParent: controller)
    }
#endif
#if ROUTED_PAINT
    private func navigationParent(_ snapshot: Snapshot, _ id: UInt32) -> Int64 {
#if DEVELOPMENT
        if argument("--navigation-walk") != nil { operationWork["root-ancestors", default: 0] += 1 }
#endif
        return snapshot.parent(id)
    }
#endif
    // Standing animations do not postpone publication.
    func barsMoving() -> Bool {
        func moving(_ l: CALayer) -> Bool {
            let keys = l.animationKeys() ?? [], standing = !keys.isEmpty && keys.allSatisfy { l.animation(forKey: $0)?.duration == .infinity }
            if !standing, let p = l.presentation(), p.opacity != l.opacity || p.position != l.position || p.bounds != l.bounds || !CATransform3DEqualToTransform(p.transform, l.transform) { return true }
            return l.sublayers?.contains(where: moving) ?? false
        }
        return navigation.values.contains { moving($0.navigationBar.layer) }
    }
    func navigationController(_ navigationController: UINavigationController, didShow viewController: UIViewController, animated: Bool) {
        guard !installing,
              let outlet = navigation.first(where: { $0.value === navigationController || seeded("ignores-pop-outlet") })?.key else { return }
        let entries = entriesForPop(outlet)
        // Compare the shown platform destination with the entries; the native array is never the stack.
        guard let top = entries.last, controllers[top.visit] !== viewController else { return }
        guard entries.dropLast().last.map({ controllers[$0.visit] === viewController }) == true else {
            refuse("pop destination differs from the previous scene entry; request a whole snapshot"); return
        }
#if RESIDENT
        hostWitness.delivered()
#endif
#if DEVELOPMENT
        if let session = session { navigationTrace.append(["phase": "didShow", "url": stringBytes { exact_session_url(session, $0) }]) }
        if let sink = backSink { sink(seed == "wrong-pop-outlet" ? outlet &+ 1 : outlet); return }
#endif
        guard let session = session else { refuse("pop needs an event sink; attach a session"); return }
        if !exact_session_back(session) { refuse(sessionError()) }
        runPosted()
    }
}
