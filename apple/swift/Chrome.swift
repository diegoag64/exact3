import UIKit
extension SessionView {
    func chrome(_ id:UInt32)->ExactSceneChrome? {snapshot?.row(id,.chrome)}
    func chromeTitle(_ id:UInt32)->String {guard let s=snapshot else{return ""};return stringBytes {exact_snapshot_side_text(s.raw,SceneTable.chrome.rawValue,UInt64(id),$0)}}
    func chromeRect(_ entry:ExactSceneEntry)->CGRect {
        guard let c=controllers[entry.visit] else{return bounds}
#if VIEWPORT
        if viewportCover{return c.view.bounds}
#endif
        return chrome(entry.node)?.mode == 2 ? c.view.bounds : c.view.safeAreaLayoutGuide.layoutFrame
    }
    var nativeContentRect:CGRect? {
        guard let s=snapshot,let outlet=navigation.keys.sorted().first,let e=entryGroups()[outlet]?.last,let c=controllers[e.visit] else{return nil}
        return c.view.convert(chromeRect(e),to:self)
    }
    func applyNavigationChrome() {
        guard let s=snapshot else{return}
        for (outlet,group) in entryGroups() {
            guard let nav=navigation[outlet] else{continue}
            nav.navigationBar.prefersLargeTitles = !seeded("chrome-large") && group.contains {chrome($0.node)?.large == 1}
            for entry in group {
                guard let c=controllers[entry.visit] else{continue}
                let r=chrome(entry.node)
                c.title=chromeTitle(entry.node)
                c.navigationItem.largeTitleDisplayMode = r?.large == 1 && !seeded("chrome-large") ? .always : .never
                let scroll=r.flatMap {views[$0.scroll] as? UIScrollView}
                c.setContentScrollView(seeded("chrome-scroll") ? nil : scroll,for:.top)
                if r?.mode == 2 {
                    let clear=UINavigationBarAppearance();clear.configureWithTransparentBackground()
                    c.navigationItem.scrollEdgeAppearance=clear;c.navigationItem.compactScrollEdgeAppearance=clear
                }else{c.navigationItem.scrollEdgeAppearance=nil;c.navigationItem.compactScrollEdgeAppearance=nil}
            }
            let hidden=group.last.flatMap {chrome($0.node)}.map {$0.bar==2} ?? (group.count<=1)
            nav.setNavigationBarHidden(seeded("chrome-bar") ? !hidden : hidden,animated:false)
            nav.view.layoutIfNeeded()
        }
        for id in s.all {let r:ExactSceneCovered?=s.row(id,.covered);views[id]?.isHidden=r?.whole == 1}
    }
}
