import UIKit
final class NavigationChecks {
    weak var host:SessionView?
    var stage=0,ticks=0,comparisons=0,failures:[String]=[],finished=false
    init(_ host:SessionView){self.host=host;DispatchQueue.main.async{self.next()}}
    func check(_ ok:Bool,_ name:String){comparisons += 1;if !ok{failures.append("stage \(stage) \(name)")}}
    func button(_ name:String)->UIControl? {host?.views.values.compactMap{$0 as? UIControl}.first(where:{$0.accessibilityLabel==name})}
    func press(_ name:String){guard let c=button(name),let w=host?.window else{check(false,"control \(name)");return};let r=c.convert(c.bounds,to:w);check(w.hitTest(CGPoint(x:r.midX,y:r.midY),with:nil) === c,"hittable \(name)");c.sendActions(for:.touchUpInside)}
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
    func externalCompleted(_ url:String,_ opened:Bool){check(url=="https://example.com" && opened,"system opens external href");finish()}
    func finish(){guard !finished else{return};finished=true;let path=FileManager.default.urls(for:.documentDirectory,in:.userDomainMask)[0].appendingPathComponent("navigation.json");try! JSONSerialization.data(withJSONObject:["comparisons":comparisons,"failures":failures]).write(to:path,options:.atomic)}
}
