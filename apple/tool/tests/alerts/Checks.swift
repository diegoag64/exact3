import UIKit
final class AlertChecks {
    weak var host: SessionView?
    var stage=0,comparisons=0,failures:[String]=[],ticks=0
    init(_ host:SessionView){
        self.host=host
        DispatchQueue.main.async{self.next()}
    }
    func check(_ value:Bool,_ name:String){comparisons += 1;if !value{failures.append("stage \(stage) \(name)")}}
    func id(_ label:String)->UInt32? {host?.views.first(where:{$0.value is UIControl && $0.value.accessibilityLabel==label})?.key}
    func press(_ label:String){guard let host=host,let id=id(label),let control=host.views[id] as? UIControl else{check(false,"missing \(label)");return};control.sendActions(for:.touchUpInside)}
    func update(_ label:String){guard let host=host,let id=id(label),let target=host.snapshot?.nativeTarget(id) else {check(false,"update target \(label)");return};host.nativeInput(target,.activate)}
    func action(_ label:String){guard let host=host,let id=id(label) else {check(false,"action target \(label)");return};do {check(try host.dialogues.press(id),"platform action \(label)")}catch{check(false,"platform action \(label): \(error)");if let owner=host.snapshot?.all.first(where:{host.dialogues.text($0)=="Remove item?"}){host.dialogues.close(owner)}}}
    func retiredAction() {
        guard let host, let action = id("Keep"),
              let part: ExactSceneDialogPart = host.snapshot?.row(action, .dialogpart),
              let retired = host.dialogues.handlers[action] else {
            check(false, "missing installed alert action")
            return
        }
        host.dialogues.refresh(replaced: [part.owner])
        guard let replacement = host.dialogues.controllers[part.owner] else {
            check(false, "alert controller was not replaced")
            return
        }
        var deliveries = 0
        retired { target, _ in
            deliveries += 1
            return host.nativeInput(target, .activate)
        }
        check(deliveries == 0, "retired alert action dispatched to the replacement")
        check(host.dialogues.controllers[part.owner] === replacement, "retired alert action changed the controller")
    }
    func state(_ expected:String){let actual=host?.views.values.compactMap{($0 as? UILabel)?.text}.first(where:{$0.contains("|")});check(actual==expected,"authored state \(actual ?? "missing") expected \(expected)")}
    func alert()->UIAlertController? {host?.dialogues.controllers.first(where:{host?.dialogues.row($0.key)?.kind==0 && host?.dialogues.text($0.key)=="Remove item?"})?.value as? UIAlertController}
    func compareAlert(){
        guard let actual=alert(),let host=host else{check(false,"missing alert");return}
        let reference=UIAlertController(title:"Remove item?",message:"This cannot be undone.",preferredStyle:.alert)
        for (name,style) in [("Cancel",UIAlertAction.Style.cancel),("Keep",.default),("Remove",.destructive)]{reference.addAction(UIAlertAction(title:name,style:style))}
        let window=UIWindow(windowScene:host.window!.windowScene!);window.rootViewController=UIViewController();window.windowLevel = .init(-1);window.isHidden=false
        window.rootViewController!.present(reference,animated:false)
        defer{window.isHidden=true}
        check(actual.presentingViewController != nil,"alert presented")
        check(actual.title==reference.title,"title");check(actual.message==reference.message,"message")
        check(actual.preferredStyle==reference.preferredStyle,"alert style")
        check(actual.actions.count==reference.actions.count,"action count")
        for (a,b) in zip(actual.actions,reference.actions){check(a.title==b.title,"action title");check(a.style==b.style,"action style");check(a.isEnabled==b.isEnabled,"action enabled")}
    }
    func next(){
        guard let host=host else{return}
        if host.snapshot==nil || host.acknowledgement != nil || host.dialogues.moving {
            ticks += 1;if ticks>100{check(false,"presentation did not settle");finish();return}
            DispatchQueue.main.asyncAfter(deadline:.now()+0.05){self.next()};return
        }
        ticks=0
        switch stage {
        case 0:
            guard let id=id("Remove"),var target=host.snapshot?.nativeTarget(id) else {check(false,"stale target");finish();return}
            target.target.generation += 1
            host.nativeInput(target,.activate)
        case 1:state("none|0");press("Open alert")
        case 2:compareAlert();action("Remove")
        case 3:state("remove|1");check(alert()?.presentingViewController==nil,"action dismissed");retiredAction();press("Open alert")
        case 4:compareAlert();action("Cancel")
        case 5:state("remove|2");press("Open alert")
        case 6:compareAlert();if let id=host.snapshot?.all.first(where:{host.dialogues.text($0)=="Remove item?"}){host.dialogues.requestClose(id)}else{check(false,"request close target")}
        case 7:state("remove|3");check(alert()?.presentingViewController==nil,"request dismissed");press("Open sheet")
        case 8:
            if let controller=host.dialogues.controllers.first(where:{host.dialogues.row($0.key)?.kind==1})?.value {
                let reference=UIViewController();reference.modalPresentationStyle = .pageSheet
                reference.sheetPresentationController?.detents=[.custom(identifier:.init("reference")){_ in 240}]
                check(controller.modalPresentationStyle==reference.modalPresentationStyle,"sheet style")
                check(controller.sheetPresentationController != nil,"sheet controller")
                check(controller.sheetPresentationController?.detents.count==reference.sheetPresentationController?.detents.count,"sheet detent")
                check(controller.presentingViewController != nil,"sheet presented")
                check(controller.view.bounds.height>=240,"content height")
            }else{check(false,"sheet missing")}
            press("Done")
        case 9:
            state("remove|4");check(host.dialogues.controllers.values.allSatisfy{$0.presentingViewController==nil},"sheet dismissed")
            check(host.dialogues.handlerPresentations == [false,false],"dismissal precedes shared handlers \(host.dialogues.handlerPresentations)")
            press("Open guarded")
        case 10:
            if let id=host.snapshot?.all.first(where:{host.dialogues.text($0)=="Guard close?"}) {host.dialogues.requestClose(id)} else {check(false,"guarded target")}
        case 11:
            state("remove|4")
            check(host.views.values.contains{($0 as? UILabel)?.text=="cancels:1"},"authored cancel ran")
            if let id=host.snapshot?.all.first(where:{host.dialogues.text($0)=="Guard close?"}) {check(host.dialogues.controllers[id]?.presentingViewController != nil,"prevented close stays presented");host.dialogues.close(id)}
#if DEVELOPMENT
            press("Open alert")
#else
            finish(); return
#endif
        case 12:update(CommandLine.arguments.contains("--alerts-disabled-update") ? "Disable action" : "Widen actions")
        case 13:
            check(host.failure?.text?.contains("open alert action list changed") == true,"live action update refused by name")
            finish();return
        default:finish();return
        }
        stage += 1;DispatchQueue.main.asyncAfter(deadline:.now()+0.2){self.next()}
    }
    func finish(){
        let path=FileManager.default.urls(for:.documentDirectory,in:.userDomainMask)[0].appendingPathComponent("alerts.json")
        try! JSONSerialization.data(withJSONObject:["comparisons":comparisons,"failures":failures]).write(to:path,options:.atomic)
    }
}
