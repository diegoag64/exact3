import UIKit
// UIKit owns the live presentation. The scene owns its words, actions and invoker targets.
final class DialogHost: NSObject, UIAdaptivePresentationControllerDelegate {
    weak var host: SessionView?
    let storage = UIView()
    var controllers: [UInt32: UIViewController] = [:]
#if DEVELOPMENT
    var handlerPresentations: [Bool] = []
#endif
    var handlers: [UInt32: () -> Void] = [:]
    var actionShapes: [UInt32: [String]] = [:]
    var pending: (UInt64, UInt32)?
    var request: UInt64 = 0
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
    func owner() -> UIViewController? {
        guard let host=host else {return nil}
        var responder: UIResponder?=host
        while responder != nil && !(responder is UIViewController) {responder=responder?.next}
        var owner=responder as? UIViewController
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
                guard let node=s.node(part.node) else {host.refuse("alert action disappeared; publish a whole revision");return nil}
                let target=ExactSceneTarget(revision:s.header.revision,node:part.node,generation:node.generation)
                let handler: () -> Void = { [weak self,weak alert] in
                    guard let self=self,let host=self.host else {return}
#if DEVELOPMENT
                    self.handlerPresentations.append(alert?.presentingViewController != nil)
#endif
                    guard host.snapshot?.node(target.node)?.generation == target.generation else {host.nativeInput(target,.activate);return}
                    if !host.seeded("alert-loses-action") {host.nativeInput(target,.activate)}
                    self.close(part.owner,action:true)
                }
                handlers[part.node]=handler
                let action=UIAlertAction(title:s.name(part.node),style:style) { _ in handler() }
                action.isEnabled = s.node(part.node).map {$0.flags & SceneFlag.disabled == 0} ?? false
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
        let controller=UIViewController();controller.view.backgroundColor = .systemBackground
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
    func refresh() {
        guard let host=host,let s=host.snapshot else {return}
#if NAVIGATION
        let ids=s.all.filter {row($0) != nil && (host.seeded("keeps-inactive-dialog") || !s.inert($0))}
#else
        let ids=s.all.filter {row($0) != nil}
#endif
        handlers=handlers.filter {key,_ in let part:ExactSceneDialogPart?=s.row(key,.dialogpart);return part?.part == 4}
        for id in Array(controllers.keys) where !ids.contains(id) {
#if NAVIGATION
            if pending?.1 == id {pending=nil}
#endif
            controllers.removeValue(forKey:id)?.dismiss(animated:false)
            actionShapes.removeValue(forKey:id)
        }
        for id in ids {
            let shape=(row(id)?.kind == 0 || row(id)?.kind == 2 ? parts(id) : []).filter {$0.part == 4}.map {"\($0.node):\(s.node($0.node)?.generation ?? 0):\(s.node($0.node)?.flags ?? 0):\($0.style):\(s.name($0.node))"}
            if let old=actionShapes[id],old != shape {
                if controllers[id]?.presentingViewController != nil && !host.seeded("alert-keeps-action-update") {host.refuse("open alert action list changed; close the alert before changing its actions");return}
                controllers.removeValue(forKey:id)
            }
            let fresh=controllers[id] == nil
            if fresh {controllers[id]=make(id);actionShapes[id]=shape}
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

            }
            if fresh && row(id)?.commanded == 0 {show(id)}
        }
    }
    func show(_ id: UInt32) {
        guard let controller=controllers[id],controller.presentingViewController == nil,let owner=owner() else {return}
        owner.present(controller,animated:false)
        if !(controller is UIAlertController) {controller.presentationController?.delegate=self}
    }
    func close(_ id: UInt32,action: Bool=false) {
        guard let host=host,let controller=controllers[id] else {return}
        if host.seeded("alert-keeps-open") {return}
        let wasOpen=controller.presentingViewController != nil
        if !controller.isBeingDismissed {controller.dismiss(animated:false)}
        if wasOpen || action {host.nativeInput(id,.close)}
    }
    @discardableResult func activate(_ id: UInt32) -> Bool {
        guard let host=host,let s=host.snapshot else {return false}
        let part: ExactSceneDialogPart?=s.row(id,.dialogpart),invocation: ExactSceneInvocation?=s.row(id,.invocation)
        if let part=part,row(part.owner) == nil,invocation == nil {return false}
        guard part?.part == 4 || invocation != nil else {return false}
        if !host.seeded("alert-loses-action") {host.nativeInput(id,.activate)}
        if let part=part,part.part == 4 {close(part.owner,action:true);return true}
        if let i=invocation {
            switch i.command {
            case 1,4:show(i.target)
            case 2,5:close(i.target)
            case 3:requestClose(i.target)
            case 6: if controllers[i.target]?.presentingViewController == nil {show(i.target)} else {close(i.target)}
            default:host.refuse("unknown invoker command; regenerate scene")
            }
        }
        return true
    }
    func requestClose(_ id: UInt32) {
        guard pending == nil,row(id)?.closedby != 0 else {return}
        request += 1;pending=(request,id);host?.nativeInput(id,.requestclose,request:request)
    }
    func completeRequest() {
        guard let host=host,let session=host.session,let pending=pending else {return}
        var answer=ExactSceneNativeDecision()
        guard exact_session_native_decision(session,&answer),answer.request == pending.0,answer.node == pending.1 else {return}
        self.pending=nil
        guard answer.generation == host.snapshot?.node(pending.1)?.generation else {return}
        if answer.allowed != 0 || host.seeded("cancel-request-ignored") {close(pending.1)}
    }
    func presentationControllerShouldDismiss(_ presentationController: UIPresentationController) -> Bool {false}
    func presentationControllerDidAttemptToDismiss(_ presentationController: UIPresentationController) {
        if let id=controllers.first(where:{$0.value === presentationController.presentedViewController})?.key {requestClose(id)}
    }
#if DEVELOPMENT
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
#if DEVELOPMENT
    func press(_ id: UInt32) throws -> Bool {
        guard let host=host,let part: ExactSceneDialogPart=host.snapshot?.row(id,.dialogpart),part.part == 4,
              let controller=controllers[part.owner],controller.presentingViewController != nil else {return false}
        guard host.snapshot?.node(id).map({$0.flags & SceneFlag.disabled == 0}) == true,
              let handler=handlers[id] else {throw NSError(domain:"alert action is disabled or retired; inspect the presented action",code:1)}
        // UIKit dismisses before invoking its action handler. The session uses that same closure.
        if host.seeded("alert-handler-before-dismiss") || host.seeded("alert-keeps-open") {handler()}
        else {controller.dismiss(animated:false,completion:handler)}
        return true
    }
#endif
}
