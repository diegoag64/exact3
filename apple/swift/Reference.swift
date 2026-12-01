import UIKit

final class SessionView: UIView {
  let identity: UInt64
  let label = UILabel()
  private var laidOut: CGFloat = 0
  init(frame: CGRect, identity: UInt64, openAtCreation: Bool = true) {
    self.identity = identity
    super.init(frame: frame)
    backgroundColor = .systemBackground
    label.font = .preferredFont(forTextStyle: .body)
    label.adjustsFontForContentSizeCategory = true
    label.textColor = .label
    label.numberOfLines = 0
    label.text = "Hello world"
    layOut()
    addSubview(label)
  }
  required init?(coder: NSCoder) { fatalError("create a reference view with a viewport") }
  func open(_ location: String, launching: Bool = false) {}
  func dispose() { label.removeFromSuperview() }
  // A hand-built screen lays its label out again when its size or text size changes.
  func resize(_ frame: CGRect) -> Bool {
    guard frame != self.frame || label.font.pointSize != laidOut else { return false }
    self.frame = frame
    layOut()
    return true
  }
  private func layOut() {
    laidOut = label.font.pointSize
    let size = label.sizeThatFits(bounds.size)
    label.frame = CGRect(x: 0, y: 0, width: bounds.width, height: ceil(size.height))
  }
  #if OBSERVATION
    func observation() -> [String: Any] {
      [
        "session": identity, "revision": 1, "viewport": rect(frame),
        "nodes": [
          [
            "class": "UILabel", "frame": rect(label.frame), "text": label.text ?? "",
            "fontSize": label.font.pointSize,
          ]
        ],
      ]
    }
  #endif
}
