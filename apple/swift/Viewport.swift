import UIKit
extension SessionView {
    var viewportCover:Bool {
        let r:ExactSceneViewportFit?=snapshot?.all.compactMap {snapshot?.row($0,.viewportfit) as ExactSceneViewportFit?}.first
        let cover=r?.cover == 1
        return seeded("viewport-cover") ? !cover : cover
    }
    func fitViewport() {
        var at:UIResponder?=self
        while at != nil && !(at is ScreenController){at=at?.next}
        (at as? ScreenController)?.nativeViewportLayout()
    }
}
