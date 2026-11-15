#if TESTING
import UIKit

// A supplemental in-process run, never a substitute for the outside-process test.
final class Smoke {
    weak var applier: Applier?
    var step = 0
    var failures: [String] = []
    var observations: [String:Any] = [:]
    init(_ applier: Applier) { self.applier = applier }
    func check(_ ok: Bool, _ name: String) {if !ok {failures.append(name)}}
    func advance(_ action: String) {
        guard let a=applier, let s=a.store else {return}
        switch step {
        case 0:
            step=1
            observations["listRetained"]=s.retained
            a.tableView(a.table,didSelectRowAt:IndexPath(row:0,section:0))
        case 1:
            guard s.state.depth==2 else {return}
            observations["detailRetained"]=s.retained
            check(s.state.url=="/notes/1","row URL")
            step=2
            a.field.becomeFirstResponder()
        case 2:
            guard a.field.isFirstResponder else {return}
            check(s.state.focused==1,"focus observed by engine facts")
            step=3
            (a.field.inputView as! TrialInputMethod).compose()
        case 3:
            guard action=="key" else {return}
            check(a.field.markedTextRange != nil && s.state.marked==1,"marked range")
            check(s.kind(KINDS_FIELD).value==a.field.text,"marked engine agreement")
            step=4
            (a.field.inputView as! TrialInputMethod).commit()
        case 4:
            guard action=="key" else {return}
            check(a.field.markedTextRange==nil && s.state.marked==0,"unmarked range")
            check(s.kind(KINDS_FIELD).value=="日本" && a.field.text=="日本","committed agreement")
            step=5
            (a.field.inputView as! TrialInputMethod).key()
        case 5:
            guard action=="key" else {return}
            check(s.kind(KINDS_FIELD).value=="x" && a.field.text=="x","key agreement")
            step=6
            a.saved()
        case 6:
            guard !a.field.isFirstResponder && s.state.focused==0 else {return}
            step=7
            DispatchQueue.main.asyncAfter(deadline:.now()+0.5) {
                _ = a.popViewController(animated:false)
            }
        case 7:
            guard action=="back" else {return}
            check(s.state.url=="/" && s.state.depth==1,"completed programmatic Back")
            check(s.listRows[0].name=="x","Save refreshes list")
            step=8
            a.table.setContentOffset(CGPoint(x:0,y:200),animated:false)
            check(a.scrollObserved,"native scroll observation")
            check(a.disagreement==0,"per-turn engine agreement")
            observations["failures"]=failures
            observations["samples"]=a.samples
            observations["checked"]=a.turnsChecked
            observations["qualifiedOutsideProcess"]=false
            let data=try! JSONSerialization.data(withJSONObject:observations,options:[.prettyPrinted,.sortedKeys])
            let file=FileManager.default.urls(for:.documentDirectory,in:.userDomainMask)[0].appendingPathComponent("smoke.json")
            try! data.write(to:file,options:.atomic)
        default:break
        }
    }
}
#endif
