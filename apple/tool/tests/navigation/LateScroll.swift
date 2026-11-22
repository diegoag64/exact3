import UIKit

extension NavigationChecks {
    private func routeLabel(_ text: String, in controller: UIViewController, on host: SessionView) -> UILabel? {
        guard let view = controller.viewIfLoaded else { return nil }
        return host.views.values.compactMap { $0 as? UILabel }.first {
            $0.text == text && $0.isDescendant(of: view)
        }
    }

    func captureFirstLateScrollFrame() {
        guard firstLateScrollFrame == nil, argument("--late-navigation-scroll") != nil,
              let host, let snapshot = host.snapshot else { return }
        host.window?.layoutIfNeeded()
        let controller = host.navigation.values.first {
            $0.viewIfLoaded?.window != nil && $0.viewIfLoaded?.isHidden == false
        }?.topViewController
        let loading = "Loading document"
#if DEVELOPMENT
        if let controller, host.seeded("late-scroll-covered-first-frame"),
           let label = routeLabel(loading, in: controller, on: host), let parent = label.superview {
            let cover = UIView(frame: label.convert(label.bounds, to: parent))
            cover.backgroundColor = .black
            parent.insertSubview(cover, aboveSubview: label)
            DispatchQueue.main.async { cover.removeFromSuperview() }
        }
        if let view = controller?.viewIfLoaded, host.seeded("late-scroll-empty-first-frame") {
            let content = view.subviews
            for child in content { child.removeFromSuperview() }
            DispatchQueue.main.async {
                for child in content { view.addSubview(child) }
            }
        }
#endif
        let label = controller.flatMap { routeLabel(loading, in: $0, on: host) }
        firstLateScrollFrame = (snapshot.header.revision, label != nil, label.flatMap { visibleCentre($0) } != nil)
    }

    private func visible(_ text: String, in controller: UIViewController, on host: SessionView) -> Bool {
        routeLabel(text, in: controller, on: host).flatMap { visibleCentre($0) } != nil
    }

    func lateScroll(_ host: SessionView) {
        let visibleNav = host.navigation.values.filter { $0.viewIfLoaded?.window != nil }
        guard let nav = visibleNav.first(where: { $0.viewIfLoaded?.isHidden == false }),
              let controller = nav.topViewController, let window = host.window else {
            check(false, "no visible navigation controller")
            finish()
            return
        }
        window.layoutIfNeeded()
        if [1, 6, 9].contains(stage), !visible("Document ready", in: controller, on: host), CACurrentMediaTime() < replyDeadline {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.next() }
            return
        }
        let followed = controller.contentScrollView(for: .top)
        let target = host.chrome(UInt32(controller.view.tag))?.scroll
        let body = host.views.values.compactMap { $0 as? UIScrollView }.first {
            $0.accessibilityLabel == "Document body" && $0.window === window
        }
        let height = nav.navigationBar.bounds.height
#if DEVELOPMENT
        let eagerTab = stage == 0 && host.seeded("late-scroll-eager-tab")
        if eagerTab { host.controllers[UInt64.max] = UIViewController() }
        defer { if eagerTab { host.controllers.removeValue(forKey: UInt64.max) } }
#endif
        geometry.append(["url": url(), "stack": nav.viewControllers.count,
                         "controllers": host.controllers.count,
                         "height": height, "follows": followed != nil,
                         "revision": host.snapshot?.header.revision ?? 0,
                         "milliseconds": (CACurrentMediaTime() - start) * 1_000])
        switch stage {
        case 0, 3, 5, 8:
            let path = stage == 5 ? "/detail" : stage == 8 ? "/other" : "/"
            check(url() == path, "loading route \(path)")
            check(visible("Loading document", in: controller, on: host), "loading text is visible in its route")
            check(target == 0 && followed == nil, "loading controller follows no scroll view")
            if stage == 0 {
                check(firstLateScrollFrame?.revision == 1 && firstLateScrollFrame?.loadingVisible == true,
                      "first presented revision shows the loading label in its route")
                originalEntry = controller
                check(host.navigation.count == 1, "unvisited tab has no navigation stack")
                check(host.controllers.count == 1 && host.controllers.values.first === controller,
                      "unvisited tab has no page controller")
            }
            if stage == 3 {
                check(controller === originalEntry, "reload keeps the same entry controller")
                check(retiredScroll == nil, "unmounted scroll view was released")
            }
            if stage == 5 {
                check(nav.viewControllers.count == 2, "loading detail was pushed")
            }
            if stage == 8 {
                let selected = host.snapshot?.entries.first { $0.node == UInt32(controller.view.tag) }
                let created = selected.map {
                    visitsBeforeSelectingOther?.contains($0.visit) == false
                        && host.controllers[$0.visit] === controller
                }
                check(created == true, "first tab selection creates the displayed page controller")
            }
            let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
            do {
                try Data().write(to: documents.appendingPathComponent("late-scroll-\(stage)"), options: .atomic)
            } catch {
                check(false, "publish loading checkpoint: \(error)")
                finish()
                return
            }
            replyDeadline = CACurrentMediaTime() + 6
        case 1, 6, 9:
            check(visible("Document ready", in: controller, on: host), "loaded text is visible in its route")
            check(body != nil && followed === body, "follows mounted document scroller")
            check(body.map { UInt32($0.tag) } == target && target != nil, "scene names the mounted scroll view")
            if stage == 1 {
                check(controller === originalEntry, "resource settlement keeps the same entry controller")
                retiredScroll = body
                expandedBarHeight = height
                if let body {
                    body.setContentOffset(CGPoint(x: 0, y: 250), animated: false)
                }
            }
            if stage == 9 { finish(); return }
        case 2:
            check(height < expandedBarHeight, "scrolling collapses the large title (\(height), \(expandedBarHeight))")
            press("Reload")
        case 4:
            press("Open detail")
        case 7:
            check(host.controllers.count == 2 && host.controllers.values.contains { $0 === originalEntry }
                    && host.controllers.values.contains { $0 === controller },
                  "only visited page controllers exist before selecting the other tab")
            visitsBeforeSelectingOther = Set(host.controllers.keys)
            press("Other")
        default:
            finish()
            return
        }
        stage += 1
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) { self.next() }
    }
}
