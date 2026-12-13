import UIKit

extension SessionView {
  @discardableResult
  func focusEditor(_ id: UInt32) -> Bool {
    guard window?.isKeyWindow == true, let snapshot, let node = snapshot.node(id),
      node.flags & SceneFlag.disabled == 0, !snapshot.fieldInert(id),
      let field = views[id] as? any TextInputView, field.textInputHost === self,
      field.textInputIsEnabled, field.isDescendant(of: self), field.canBecomeFirstResponder
    else { return false }
    var ancestor: UIView? = field
    while let view = ancestor, !view.isHidden, view.isUserInteractionEnabled {
      ancestor = view.superview
    }
    return ancestor == nil && field.becomeFirstResponder()
  }
}
