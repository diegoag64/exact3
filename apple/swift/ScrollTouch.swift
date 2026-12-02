import UIKit

protocol SceneTapTarget: AnyObject {}

class SceneTapScroll: UIScrollView {
  // https://developer.apple.com/documentation/uikit/uiscrollview/touchesshouldcancel(in:)
  override func touchesShouldCancel(in view: UIView) -> Bool {
    view is SceneTapTarget || super.touchesShouldCancel(in: view)
  }
}
