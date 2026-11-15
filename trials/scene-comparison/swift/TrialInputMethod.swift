#if TESTING
import UIKit

// A deterministic input method exercises UIKit's actual marked range from external taps.
// System keyboard candidate selection is a separate coverage requirement.
final class TrialInputMethod: UIInputView {
    weak var field: UITextField?
    init(field: UITextField) {
        self.field = field
        super.init(frame:CGRect(x:0,y:0,width:390,height:220),inputViewStyle:.keyboard)
        let stack = UIStackView(frame:CGRect(x:20,y:20,width:350,height:160))
        stack.axis = .vertical; stack.distribution = .fillEqually
        for (label, action) in [("Compose",#selector(compose)),("Commit",#selector(commit)),("Key",#selector(key))] {
            let b = UIButton(type:.system); b.setTitle(label,for:.normal)
            b.accessibilityIdentifier = label
            b.addTarget(self,action:action,for:.touchUpInside)
            stack.addArrangedSubview(b)
        }
        addSubview(stack)
    }
    required init?(coder: NSCoder) {fatalError("use field initializer")}
    @objc func compose() {
        guard let f=field else {return}
        f.selectedTextRange=f.textRange(from:f.beginningOfDocument,to:f.endOfDocument)
        f.setMarkedText("にほん",selectedRange:NSRange(location:3,length:0))
        precondition(f.markedTextRange != nil,"UIKit did not establish marked text")
    }
    @objc func commit() {
        guard let f=field else {return}
        f.setMarkedText("日本",selectedRange:NSRange(location:2,length:0))
        f.unmarkText()
        precondition(f.markedTextRange == nil,"UIKit did not commit marked text")
    }
    @objc func key() {
        guard let f=field else {return}
        f.selectedTextRange=f.textRange(from:f.beginningOfDocument,to:f.endOfDocument)
        f.insertText("x")
    }
}
#endif
