import UIKit
// UIKit owns the live presentation. The scene owns its words, actions and invoker targets.
enum AlertClose { case immediate, afterPostedTurn }
typealias AlertDelivery = (NativeTarget, @escaping (AlertClose) -> Void) -> Bool

final class DialogHost: NSObject, UIAdaptivePresentationControllerDelegate {
    weak var host: SessionView?
    let storage = UIView()
    var controllers: [UInt32: UIViewController] = [:]
#if DEVELOPMENT || ALERTS_ACCEPTANCE
    var handlerPresentations: [Bool] = []
#endif
    var handlers: [UInt32: (AlertDelivery) -> Void] = [:]
#if TEST_IDENTIFIERS
    private var identifierActions: [UInt32: UIAlertAction] = [:]
    func setTestIdentifier(_ node: UInt32, _ identifier: String?) {
        guard host?.seeded("drops-alert-identifier") != true else { return }
        identifierActions[node]?.accessibilityIdentifier = identifier
    }
#endif
    var actionShapes: [UInt32: [String]] = [:]
    var pending: (UInt64, UInt32)?
    var request: UInt64 = 0
    private var deferredRetirements: [NativeTarget] = []
    private var presented: [UInt32: (target: NativeTarget, order: Int)] = [:]
    private var presentationOrder = 0
    private var sheetInvokers: [UInt32: (UInt32, UInt32)] = [:]
    var moving: Bool {controllers.values.contains {$0.isBeingPresented || $0.isBeingDismissed}}
    init(_ host: SessionView) { self.host = host }
    func row(_ id: UInt32) -> ExactSceneDialog? {
        guard let r: ExactSceneDialog = host?.snapshot?.row(id,.dialog), r.commanded != 0 || host?.seeded("steals-inline-dialog") == true else {return nil}
        return r
    }
    func text(_ id: UInt32) -> String { guard let s=host?.snapshot else {return ""}; return stringBytes { exact_snapshot_side_text(s.raw,SceneTable.dialog.rawValue,UInt64(id),$0) } }
    func parts(_ id: UInt32) -> [ExactSceneDialogPart] {
        guard let s=host?.snapshot else {return []}
        return s.all.compactMap { s.row($0,.dialogpart) as ExactSceneDialogPart? }.filter { $0.owner == id }
    }
    func parent(_ id: UInt32) -> UIView? { guard let r=row(id) else {return nil}; return r.kind == 1 || r.kind == 3 ? controllers[id]?.view ?? storage : storage }
    func hostController() -> UIViewController? {
        guard let host=host else {return nil}
        var responder: UIResponder?=host
        while responder != nil && !(responder is UIViewController) {responder=responder?.next}
        return responder as? UIViewController
    }
    func coversAccessibility(of presenter: UIViewController?) -> Bool {
        guard let presented = presenter?.presentedViewController else { return false }
        if host?.seeded("unscoped-dialog-access") == true { return presenter === hostController() }
        guard !presented.isBeingDismissed, let view = presented.viewIfLoaded,
              let id = UInt32(exactly: view.tag), controllers[id] === presented else { return false }
        return presented is UIAlertController || view.accessibilityViewIsModal
    }
    func owner() -> UIViewController? {
        var owner=hostController()
        while let next=owner?.presentedViewController, !next.isBeingDismissed {owner=next}
        return owner
    }
    func make(_ id: UInt32) -> UIViewController? {
        guard let host=host,let s=host.snapshot,let r=row(id) else {return nil}
        if r.kind == 0 || r.kind == 2 {
            let message=parts(id).filter { $0.part == 2 && s.node($0.node)?.kind == SceneKind.text.rawValue }.map {s.text($0.node)}.filter {!$0.isEmpty}.joined(separator:"\n")
            let alert=UIAlertController(title:host.seeded("alert-title") ? "wrong" : text(id),message:host.seeded("alert-message") ? "wrong" : message,preferredStyle:r.kind == 0 ? .alert : .actionSheet)
            for part in parts(id) where part.part == 4 {
                let style=host.seeded("alert-action-style") ? UIAlertAction.Style.default : UIAlertAction.Style(rawValue:Int(part.style))!
                guard let captured = s.nativeTarget(part.node) else {
                    host.refuse("alert action disappeared; publish a whole revision"); return nil
                }
                let target = captured.target
                let handler: (AlertDelivery) -> Void = { [weak self, weak alert] deliver in
                    guard let self, let host = self.host else { return }
                    let current = host.snapshot
                    let validTarget = alert != nil && self.controllers[part.owner] === alert
                        && current?.node(target.node).map {
                            $0.generation == target.generation && $0.flags & SceneFlag.disabled == 0
                        } == true && current?.inert(target.node) == false
#if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
                    let valid = validTarget && current?.authority.map {
                        $0.same(as: captured.authority)
                    } == true
#else
                    let valid = validTarget
#endif
#if ALERTS_ACCEPTANCE
                    guard valid || CommandLine.arguments.contains("--retired-alert-handler") else { return }
#else
                    guard valid else { return }
#endif
#if DEVELOPMENT || ALERTS_ACCEPTANCE
                    self.handlerPresentations.append(alert?.presentingViewController != nil)
#endif
                    let close = { [weak self, weak alert] (timing: AlertClose) in
                        guard let self, let alert, self.controllers[part.owner] === alert else { return }
                        self.close(part.owner, timing: timing)
                    }
                    if host.seeded("alert-loses-action") { close(.immediate) }
                    else { _ = deliver(captured, close) }
                }
                handlers[part.node] = handler
                let action = UIAlertAction(title: s.name(part.node), style: style) { [weak self] _ in
                    handler { target, close in self?.deliverAlert(target, then: close) == true }
                }
                action.isEnabled = s.node(part.node).map {$0.flags & SceneFlag.disabled == 0} ?? false
#if TEST_IDENTIFIERS
                identifierActions[part.node] = action
                setTestIdentifier(part.node, host.testIdentifier(part.node))
#endif
                alert.addAction(action)
            }
#if FIELD
            if let fieldID=s.subtree([id]).first(where:{s.node($0)?.kind == SceneKind.field.rawValue}) {
                alert.addTextField { field in
                    host.adoptPromptField(fieldID,field)
                }
            }
#endif
            alert.popoverPresentationController?.sourceView=host;alert.popoverPresentationController?.sourceRect=host.bounds
            return alert
        }
        let controller=UIViewController()
        let content=SceneContent();content.host=host;content.tag=Int(id)
        content.backgroundColor = .systemBackground
        content.accessibilityViewIsModal = r.kind == 1
        if r.kind == 1 { content.accessibilityLabel = s.name(id) }
        controller.view=content
        controller.modalPresentationStyle = r.kind == 3 ? .popover : host.seeded("sheet-not-sheet") ? .fullScreen : .pageSheet
        if r.kind == 1 {
            controller.sheetPresentationController?.detents=[.custom(identifier:.init("exact.dialog")) { [weak self] context in
                let height=self?.host?.snapshot?.node(id).map {CGFloat($0.height)} ?? context.maximumDetentValue
                return min(max(1,height.rounded(.up)),context.maximumDetentValue)
            }]
        }
        controller.popoverPresentationController?.sourceView=host;controller.popoverPresentationController?.sourceRect=host.bounds
        controller.preferredContentSize=s.node(id).map {CGSize(width:CGFloat($0.width),height:CGFloat($0.height))} ?? .zero
        return controller
    }
    func deliverAlert(_ target: NativeTarget, then close: @escaping (AlertClose) -> Void) -> Bool {
        guard let host else { return false }
        let queued = host.nativeInput(target, .activate)
        // UIKit dismisses before it invokes the alert action. Report that dismissal
        // after the activation in the input queue, including when its commit aborts.
        close(.afterPostedTurn)
        return queued
    }
    func refresh(replaced: Set<UInt32>) {
        guard let host=host,let s=host.snapshot else {return}
#if NAVIGATION
        let ids=s.all.filter {row($0) != nil && (host.seeded("keeps-inactive-dialog") || !s.inert($0))}
#else
        let ids=s.all.filter {row($0) != nil}
#endif
        handlers=handlers.filter {key,_ in
            let part:ExactSceneDialogPart?=s.row(key,.dialogpart)
            let live = part?.part == 4
#if TEST_IDENTIFIERS
            if !live { identifierActions.removeValue(forKey: key) }
#endif
            return live
        }
#if NAVIGATION && DEVELOPMENT
        if host.seeded("dialog-retirement-extra-work") {
            for id in controllers.keys { _ = s.inert(id); host.worked("dialog-retirement", id) }
        }
#endif
        let active = Set(ids).subtracting(replaced)
        let retired = controllers.keys.filter { !active.contains($0) }
        let closing = Dictionary(uniqueKeysWithValues: retired.compactMap { id -> (UInt32, NativeTarget)? in
            guard let controller = controllers[id], let target = presented[id]?.target,
                  controller.presentingViewController != nil, !controller.isBeingDismissed else { return nil }
            return (id, target)
        })
        for id in retired.sorted(by: { (presented[$0]?.order ?? 0) > (presented[$1]?.order ?? 0) }) {
            if pending?.1 == id { pending = nil }
            let controller = controllers.removeValue(forKey: id)!
            presented[id] = nil
            host.worked("dialog-retirement", id)
#if DIALOG_ACCESS_FIXTURE
            if closing[id] != nil { auditDialogTree("detached", host) }
#endif
            dismiss(id, controller, throughPresenter: true)
            if let target = closing[id] { retire(target) }
            actionShapes[id] = nil
        }
        for id in ids {
            let shape=(row(id)?.kind == 0 || row(id)?.kind == 2 ? parts(id) : []).filter {$0.part == 4}.map {"\($0.node):\(s.node($0.node)?.generation ?? 0):\(s.node($0.node)?.flags ?? 0):\($0.style):\(s.name($0.node))"}
            if let old=actionShapes[id],old != shape {
                if controllers[id]?.presentingViewController != nil && !host.seeded("alert-keeps-action-update") {host.refuse("open alert action list changed; close the alert before changing its actions");return}
                controllers.removeValue(forKey:id)
            }
            let fresh=controllers[id] == nil
            if fresh {controllers[id]=make(id);actionShapes[id]=shape}
            if let held = presented[id], let target = s.nativeTarget(id),
               target.target.generation == held.target.target.generation {
                presented[id] = (target, held.order)
            }
            if let root=host.views[id],let parent=parent(id),root.superview !== parent {
#if NAVIGATION
                for (outlet, nav) in host.navigation where nav.view.isDescendant(of: root) {
                    if let target = nav.view.superview, let owner = controllers[id], nav.parent !== owner { host.worked("navigation-insert", outlet); host.attachStack(nav, to: target, owner: owner) }
                }
#endif
                root.removeFromSuperview();parent.addSubview(root);root.frame.origin = .zero
            }
            if let alert=controllers[id] as? UIAlertController {
                alert.title=host.seeded("alert-title") ? "wrong" : text(id)
                alert.message=host.seeded("alert-message") ? "wrong" : parts(id).filter {$0.part == 2 && s.node($0.node)?.kind == SceneKind.text.rawValue}.map {s.text($0.node)}.filter {!$0.isEmpty}.joined(separator:"\n")
            } else if row(id)?.kind == 1 {
                controllers[id]?.viewIfLoaded?.accessibilityLabel = s.name(id)
            }
            if fresh && row(id)?.commanded == 0 {show(id)}
        }
    }
    func show(_ id: UInt32, invoker: UInt32? = nil) {
        guard var controller = controllers[id], controller.presentingViewController == nil,
              let owner = owner(), let presentedTarget = host?.snapshot?.nativeTarget(id) else { return }
        if controller is UIAlertController, let replacement = make(id) {
            controllers[id] = replacement
            controller = replacement
        }
        controller.view.tag = Int(id)
        if row(id)?.kind == 1 {
            let target = invoker.flatMap { node in host?.snapshot?.node(node).map { (node, $0.generation) } }
            owner.present(controller, animated: false) { [weak self, weak controller, weak owner] in
                guard let self, let controller, self.controllers[id] === controller,
                      controller.presentingViewController != nil, !controller.isBeingDismissed else { return }
                self.sheetInvokers[id] = target
                self.focusSheet("show", controller.view)
#if DIALOG_ACCESS_FIXTURE
                if let content = owner?.viewIfLoaded as? SceneContent { auditDialogTree("inner-cover", content) }
#endif
            }
        } else { owner.present(controller, animated: false) }
        if controller.presentingViewController != nil {
            presentationOrder += 1
            presented[id] = (presentedTarget, presentationOrder)
        }
        if !(controller is UIAlertController) {controller.presentationController?.delegate=self}
    }
    private func focusSheet(_ phase: String, _ target: UIView?) {
        guard host?.seeded("skips-native-sheet-focus") != true else { return }
        UIAccessibility.post(notification: .screenChanged, argument: target)
#if DIALOG_ACCESS_FIXTURE
        dialogAccessAudit(phase, target?.accessibilityLabel.map { [$0] } ?? [])
#endif
    }
    private func dismiss(_ id: UInt32, _ controller: UIViewController, throughPresenter: Bool = false) {
        let invoker = sheetInvokers.removeValue(forKey: id)
        guard !controller.isBeingDismissed,
              let dismisser = throughPresenter ? controller.presentingViewController : controller else { return }
        if controller.viewIfLoaded is SceneContent, controller.viewIfLoaded?.accessibilityViewIsModal == true,
           controller.presentingViewController != nil {
            dismisser.dismiss(animated: false) { [weak self] in
                let target = invoker.flatMap { (node, generation) -> UIView? in
                    guard let host = self?.host, host.snapshot?.node(node)?.generation == generation,
                          let view = host.views[node], view.window != nil else { return nil }
                    return view
                }
                self?.focusSheet("close", target)
            }
        } else { dismisser.dismiss(animated: false) }
    }
    func close(_ id: UInt32, timing: AlertClose = .immediate) {
        guard let host=host,let controller=controllers[id] else {return}
        if host.seeded("alert-keeps-open") {return}
        let target = presented.removeValue(forKey: id)?.target
        dismiss(id, controller)
        if let target {
            let captured = host.seeded("dialog-reuses-current-generation")
                ? host.snapshot?.nativeTarget(id) ?? target : target
            if timing == .afterPostedTurn && !host.seeded("alert-drops-full-close") {
                // The scheduled input run frees a slot before Close posts, even if
                // Activate took the last slot. Keep the dismissed dialog's target.
                DispatchQueue.main.async { [weak host] in
                    host?.nativeInput(captured, .close)
                }
            } else {
                host.nativeInput(captured, .close)
            }
        }
    }
    @discardableResult func activate(_ id: UInt32) -> Bool {
        guard let host=host,let s=host.snapshot else {return false}
        let part: ExactSceneDialogPart?=s.row(id,.dialogpart),invocation: ExactSceneInvocation?=s.row(id,.invocation)
        if let part=part,row(part.owner) == nil,invocation == nil {return false}
        guard part?.part == 4 || invocation != nil else {return false}
        if let part, part.part == 4, let owner = row(part.owner), owner.kind == 0 || owner.kind == 2 {
            handlers[id]? { [weak self] target, close in self?.deliverAlert(target, then: close) == true }
            return true
        }
        guard let captured = s.nativeTarget(id) else { return false }
        if !host.seeded("alert-loses-action") { host.nativeInput(captured, .activate) }
        if let part, part.part == 4 {close(part.owner);return true}
        if let i=invocation {
            switch i.command {
            case 1,4:show(i.target, invoker:id)
            case 2,5:close(i.target)
            case 3:requestClose(i.target)
            case 6: if controllers[i.target]?.presentingViewController == nil {show(i.target, invoker:id)} else {close(i.target)}
            default:host.refuse("unknown invoker command; regenerate scene")
            }
        }
        return true
    }
    func requestClose(_ id: UInt32) {
        guard let target = presented[id]?.target else { return }
        requestClose(target)
    }
    func requestClose(_ target: NativeTarget) {
        let id = target.target.node
        guard pending == nil,row(id)?.closedby != 0 else {return}
        let next = request + 1
        if host?.nativeInput(target, .requestclose, request: next) == true {
            request = next
            pending = (next, id)
            DispatchQueue.main.async { [weak self] in self?.completeRequest(next) }
        }
    }
    private func retire(_ target: NativeTarget) {
        if pending != nil {
            host?.worked("dialog-retirement-deferred", target.target.node)
            deferredRetirements.append(target)
        } else {
            postRetirement(target)
        }
    }
    private func postRetirement(_ captured: NativeTarget) {
        guard let host else { return }
        host.worked("dialog-retirement-post", captured.target.node)
        let reportsRefusal = host.seeded("dialog-labels-retirement-refusal")
#if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
        // A retained generation can still receive Close after the publication advances.
        let address = captured.target
        guard reportsRefusal || (host.snapshot?.node(address.node)?.generation == address.generation
                                  && host.snapshot?.inert(address.node) == false) else { return }
#endif
        host.nativeInput(captured, .close, reportError: reportsRefusal)
    }
    private func flushRetirements() {
        guard pending == nil, !deferredRetirements.isEmpty else { return }
        for target in deferredRetirements
            where presented[target.target.node]?.target.target.generation != target.target.generation {
            postRetirement(target)
            if host?.seeded("dialog-repeats-retirement-post") == true { postRetirement(target) }
        }
        deferredRetirements.removeAll()
    }
    func resetRequests() {
        pending = nil
        deferredRetirements.removeAll()
    }
    private func completeRequest(_ completed: UInt64) {
        guard let pending, pending.0 == completed else { return }
        let answer = decision(pending.0, pending.1)
        if answer == nil && host?.seeded("dialog-keeps-stale-request") == true { return }
        self.pending = nil
        defer { flushRetirements() }
        guard let host, let answer,
              answer.generation == presented[pending.1]?.target.target.generation else { return }
        if answer.allowed != 0 || host.seeded("cancel-request-ignored") {close(pending.1)}
    }
    private func decision(_ request: UInt64, _ node: UInt32) -> ExactSceneNativeDecision? {
        guard let session = host?.session else { return nil }
        var answer=ExactSceneNativeDecision()
        guard exact_session_native_decision(session,&answer),answer.request == request,answer.node == node
        else { return nil }
        return answer
    }
    func presentationControllerShouldDismiss(_ presentationController: UIPresentationController) -> Bool {false}
    func presentationControllerDidAttemptToDismiss(_ presentationController: UIPresentationController) {
        if let id=controllers.first(where:{$0.value === presentationController.presentedViewController})?.key {requestClose(id)}
    }
#if DEVELOPMENT || ALERTS_ACCEPTANCE
    func texts(_ id:UInt32) -> [String]? {
        if let alert=controllers[id] as? UIAlertController {
            guard alert.presentingViewController != nil else {return []}
            return [alert.title,alert.message].compactMap {$0}.filter {!$0.isEmpty} + alert.actions.compactMap {$0.title}
        }
        if let part:ExactSceneDialogPart=host?.snapshot?.row(id,.dialogpart),
           let alert=controllers[part.owner] as? UIAlertController {
            guard alert.presentingViewController != nil else {return []}
            let actions=parts(part.owner).filter {$0.part == 4}
            if let index=actions.firstIndex(where:{$0.node == id}),index<alert.actions.count {return [alert.actions[index].title ?? ""]}
        }
        return nil
    }
#endif
#if DEVELOPMENT || ALERTS_ACCEPTANCE || NATIVE_CALLBACK_ACCEPTANCE
    func press(_ id: UInt32, deliver: AlertDelivery? = nil, finished: @escaping () -> Void = {}) throws -> Bool {
        guard let host=host,let part: ExactSceneDialogPart=host.snapshot?.row(id,.dialogpart),part.part == 4,
              let controller=controllers[part.owner], controller.presentingViewController != nil, owner() === controller else {return false}
        guard controller is UIAlertController else {
            if argument("--host-seed") == "sheet-through-alert" {
                throw NSError(domain:"alert action is disabled or retired; inspect the presented action",code:1)
            }
            return false
        }
        guard host.snapshot?.node(id).map({$0.flags & SceneFlag.disabled == 0}) == true,
              let handler=handlers[id] else {throw NSError(domain:"alert action is disabled or retired; inspect the presented action",code:1)}
        // UIKit dismisses before invoking its action handler. The session uses that same closure.
        let action = { [weak self] in
            handler(deliver ?? { target, close in self?.deliverAlert(target, then: close) == true })
            finished()
        }
        if host.seeded("alert-handler-before-dismiss") || host.seeded("alert-keeps-open") {action()}
        else {controller.dismiss(animated:false,completion:action)}
        return true
    }
#endif
}
