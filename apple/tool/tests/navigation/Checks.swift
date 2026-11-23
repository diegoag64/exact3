import UIKit
final class NavigationChecks {
    weak var host:SessionView?
    var stage=0,ticks=0,comparisons=0,failures:[String]=[],finished=false
    var geometry: [[String: Any]] = []
    var geometryComparisons = 0
    weak var originalEntry: UIViewController?
    weak var retiredScroll: UIScrollView?
    var expandedBarHeight: CGFloat = 0
    var replyDeadline: CFTimeInterval = 0
    var firstLateScrollFrame: (revision: UInt64, containsLoadingLabel: Bool, loadingVisible: Bool, routeChildren: Int?)?
    var visitsBeforeSelectingOther: Set<UInt64>?
    var reselectScroll: Bool?
    let start = CACurrentMediaTime()
    init(_ host:SessionView){self.host=host;DispatchQueue.main.async{self.next()}}
    func check(_ ok:Bool,_ name:String){comparisons += 1;if !ok{failures.append("stage \(stage) \(name)")}}
    func button(_ name:String)->UIControl? {host?.views.values.compactMap{$0 as? UIControl}.first(where:{$0.accessibilityLabel==name})}
    func press(_ name:String){guard let c=button(name),let w=host?.window else{check(false,"control \(name)");return};let r=c.convert(c.bounds,to:w);check(w.hitTest(CGPoint(x:r.midX,y:r.midY),with:nil) === c,"hittable \(name)");c.sendActions(for:.touchUpInside)}
    func readScrollGeometry() {
        guard let host, let window = host.window, let nav = host.navigation.values.first,
              let scroll = nav.topViewController?.contentScrollView(for: .top) else {
            failures.append("stage \(stage) scroll geometry unavailable")
            return
        }
        func expect(_ matches: Bool, _ name: String) {
            geometryComparisons += 1
            if !matches { failures.append("stage \(stage) \(name)") }
        }
        func rect(_ frame: CGRect) -> [CGFloat] {
            [frame.minX, frame.minY, frame.width, frame.height]
        }
        let inset = scroll.adjustedContentInset
        let safeArea = scroll.safeAreaInsets
        if stage == 1 { expect(inset.top == 116, "automatic inset of 116 points") }
        if stage == 3 {
            expect(host.viewportCover && nav.isNavigationBarHidden, "covered viewport with hidden bar")
            expect(scroll.contentInsetAdjustmentBehavior == .never, "covered scroll disables adjustment")
            expect(scroll.convert(.zero as CGPoint, to: window) == window.bounds.origin,
                   "covered scroll content starts at window origin")
        }
        var row: [String: Any] = [
            "stage": stage,
            "cover": host.viewportCover,
            "policy": scroll.contentInsetAdjustmentBehavior.rawValue,
            "insets": [inset.top, inset.left, inset.bottom, inset.right],
            "safeArea": [safeArea.top, safeArea.left, safeArea.bottom, safeArea.right],
            "offset": [scroll.contentOffset.x, scroll.contentOffset.y],
            "scroll": rect(scroll.convert(scroll.bounds, to: window)),
            "bar": rect(nav.navigationBar.convert(nav.navigationBar.bounds, to: window)),
        ]
        let names = stage == 4 || stage == 6 ? ["Details", "External"] : ["Toggle cover", "Change chrome"]
        for name in names {
            guard let control = button(name) else {
                failures.append("stage \(stage) geometry for \(name)")
                continue
            }
            let frame = control.convert(control.bounds, to: window)
            let hit = window.hitTest(CGPoint(x: frame.midX, y: frame.midY), with: nil)
            if stage == 1 || stage == 2 { expect(hit === control, "scroll geometry hit \(name)") }
            row[name] = [
                "frame": rect(frame),
                "hit": hit.map { String(describing: type(of: $0)) } ?? "nil",
                "hitsControl": hit === control,
            ]
        }
        geometry.append(row)
    }
    func url()->String {guard let s=host?.session else{return ""};return stringBytes {exact_session_url(s,$0)}}
    func compare(_ mode:Int,_ covered:Bool) {
        guard let h=host,let nav=h.navigation.values.first,let c=nav.topViewController,let owner=h.superview else{check(false,"navigation controller");return}
        let reference=UIViewController();reference.title=mode==2 ? "" : "Home";reference.navigationItem.largeTitleDisplayMode = mode==2 ? .never : .always
        let scroll=UIScrollView();reference.view.addSubview(scroll);reference.setContentScrollView(scroll,for:.top)
        let expected=UINavigationController(rootViewController:reference);expected.navigationBar.prefersLargeTitles=mode != 2;expected.setNavigationBarHidden(mode==2,animated:false)
        if mode==1{let clear=UINavigationBarAppearance();clear.configureWithTransparentBackground();reference.navigationItem.scrollEdgeAppearance=clear}
        let window=UIWindow(windowScene:h.window!.windowScene!);window.rootViewController=expected;window.windowLevel = .init(-1);window.isHidden=false;window.layoutIfNeeded();defer{window.isHidden=true}
        check(nav.isNavigationBarHidden==expected.isNavigationBarHidden,"bar presence")
        check(nav.navigationBar.prefersLargeTitles==expected.navigationBar.prefersLargeTitles,"large title preference")
        check(c.navigationItem.largeTitleDisplayMode==reference.navigationItem.largeTitleDisplayMode,"large title mode")
        check(c.title==reference.title,"native title")
        let actualScroll=c.contentScrollView(for:.top)
        check(actualScroll != nil && h.views.values.contains(where:{$0 === actualScroll}),"authored navigationScroll")
        check((c.navigationItem.scrollEdgeAppearance != nil)==(reference.navigationItem.scrollEdgeAppearance != nil),"scroll edge appearance")
        let wanted=covered ? owner.bounds : owner.safeAreaLayoutGuide.layoutFrame
        check(h.frame==wanted,"viewport frame \(h.frame) expected \(wanted)")
        if covered {check(h.contentRect==h.bounds,"cover includes safe area")}
    }
    func next(){
        guard let h=host,!finished else{return}
        if let failure=h.failure{check(false,"native refusal: \(failure.text)");finish();return}
        if h.snapshot==nil || h.acknowledgement != nil || h.barsMoving(){ticks += 1;if ticks>140{check(false,"did not settle: \(h.failure?.text ?? "no failure")");finish();return};DispatchQueue.main.asyncAfter(deadline:.now()+0.05){self.next()};return}
        ticks=0
        if argument("--scroll-inset-work") != nil {
            insetWork(h)
            return
        }
        if argument("--scroll-inset-limit") != nil {
            insetLimit(h)
            return
        }
        if argument("--empty-navigation-scroll") != nil {
            emptyFirstScroll(h)
            return
        }
        if argument("--late-navigation-scroll") != nil {
            lateScroll(h)
            return
        }
        if argument("--retained-navigation-scroll") != nil {
            retainedScroll(h)
            return
        }
        if stage <= 4 || stage == 6 { readScrollGeometry() }
        switch stage {
        case 0:compare(0,false);press("Change chrome")
        case 1:compare(1,false);press("Toggle cover")
        case 2:compare(1,true);press("Change chrome")
        case 3:compare(2,true);press("Reset")
        case 4:compare(0,false);press("Details")
        case 5:
            check(url()=="/detail","href route URL \(url())")
            if let nav=h.navigation.values.first{check(nav.viewControllers.count==2,"derived stack");check(nav.topViewController?.title=="Detail","detail title");nav.popViewController(animated:false)}
        case 6:check(url()=="/","Back route URL");compare(0,false);stage += 1;press("External");DispatchQueue.main.asyncAfter(deadline:.now()+3){if !self.finished{self.check(false,"external URL completion");self.finish()}};return
        default:finish();return
        }
        stage += 1;DispatchQueue.main.asyncAfter(deadline:.now()+0.25){self.next()}
    }
    private func insetLimit(_ host: SessionView) {
        if stage >= 2 {
            guard let window = host.window, let nav = host.navigation.values.first,
                  let scroll = nav.topViewController?.contentScrollView(for: .top),
                  let marker = button("Change chrome") else {
                check(false, "padding check needs window, route scroll and marker")
                finish()
                return
            }
            geometry.append([
                "cover": host.viewportCover,
                "barVisible": !nav.isNavigationBarHidden,
                "automatic": scroll.contentInsetAdjustmentBehavior == .automatic,
                "nativeInset": scroll.adjustedContentInset.top,
                "scrollSafeArea": scroll.safeAreaInsets.top,
                "reportedInset": host.viewportInsets.top,
                "marker": marker.convert(marker.bounds, to: scroll).minY,
                "presentedMarker": marker.convert(marker.bounds, to: window).minY,
            ])
        }
        let actions = ["Change chrome", "Toggle cover", "Pad safe area"]
        guard stage < actions.count else { finish(); return }
        press(actions[stage])
        stage += 1
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { self.next() }
    }
    private func insetWorkReading(_ host: SessionView) -> [String: Any] {
        let scrolls = host.views.values.compactMap { $0 as? UIScrollView }.sorted { $0.tag < $1.tag }
        var row: [String: Any] = [
            "milliseconds": (CACurrentMediaTime() - start) * 1_000,
            "revision": host.snapshot?.header.revision ?? 0,
            "refusal": host.failure?.text ?? "",
            "scrolls": scrolls.map { scroll in
                [
                    "node": scroll.tag,
                    "name": scroll.accessibilityLabel ?? "",
                    "policy": scroll.contentInsetAdjustmentBehavior.rawValue,
                ] as [String: Any]
            },
        ]
#if DEVELOPMENT
        row["writes"] = host.operationWork["scroll-inset-writes", default: 0]
        row["originWrites"] = host.operationWork["scroll-origin-writes", default: 0]
        row["aborts"] = host.refusedChanges
#endif
        return row
    }
    private func insetWork(_ host: SessionView) {
        guard let window = host.window else {
            check(false, "inset work needs a window")
            finish()
            return
        }
        geometry.append(insetWorkReading(host))
        let actions = ["Chrome", "Fit", "Chrome", "Fit", "Unrelated", "Fit",
                       "Add", "Chrome", "Add", "Fit", "Both", "Both"]
        guard stage < actions.count else {
            host.open("/absent")
            geometry.append(insetWorkReading(host))
            finish()
            return
        }
        guard let control = button(actions[stage]) else {
            check(false, "missing \(actions[stage])")
            finish()
            return
        }
        let frame = control.convert(control.bounds, to: window)
        guard window.hitTest(CGPoint(x: frame.midX, y: frame.midY), with: nil) === control else {
            check(false, "covered \(actions[stage])")
            finish()
            return
        }
#if DEVELOPMENT
        if stage == actions.count - 1, argument("--scroll-inset-abort") != nil {
            host.seedOverride = "wrong-base"
        }
#endif
        control.sendActions(for: .touchUpInside)
        stage += 1
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { self.next() }
    }
    func externalCompleted(_ url:String,_ opened:Bool){check(url=="https://example.com" && opened,"system opens external href");finish()}
    func finish() {
        guard !finished else { return }
        finished = true
        let path = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("navigation.json")
        var report: [String: Any] = [
            "comparisons": comparisons,
            "geometryComparisons": geometryComparisons,
            "failures": failures,
            "geometry": geometry,
        ]
        if let frame = firstLateScrollFrame {
            report["firstFrame"] = [
                "revision": frame.revision,
                "containsLoadingLabel": frame.containsLoadingLabel,
                "loadingVisible": frame.loadingVisible,
                "routeChildren": frame.routeChildren as Any,
            ]
        }
        try! JSONSerialization.data(withJSONObject: report).write(to: path, options: .atomic)
    }
}
