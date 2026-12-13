MainActor.assumeIsolated {
  guard #available(macOS 26, *) else { return }
  NSApplication.shared.setActivationPolicy(.accessory)
  let frame = NSMakeRect(100, 100, 600, 400)
  let window = NSWindow(
    contentRect: frame, styleMask: [.titled, .resizable, .fullSizeContentView],
    backing: .buffered, defer: false)
  let root = NSView(frame: frame)
  window.contentView = root
  let rect = NSMakeRect(20, 110, 310, 200)
  let view = SceneImageView(nodeId: 1, frame: rect)
  root.addSubview(view)
  let bitmap = view.layer!.sublayers!.first!
  view.imageEdges = 9
  let loader = MacImageLoader()
  view.configure(
    source: "star", kind: 2, fit: 3, tint: nil, label: "Star", loader: loader, onNatural: nil)
  let bg = view.subviews.compactMap { $0 as? NSBackgroundExtensionView }.first!
  let photo = bg.contentView!
  for height: CGFloat in [10, 20, 0] {
    root.additionalSafeAreaInsets = NSEdgeInsets(top: height, left: 20, bottom: 12, right: 17)
    root.layoutSubtreeIfNeeded()
    precondition(view.frame == rect && view.convert(photo.bounds, from: photo) == view.bounds)
    let top = root.safeAreaInsets.top
    precondition(top >= height && bg.frame == NSMakeRect(-20, -top, 330, 200 + top))
    precondition(bitmap.superlayer === photo.layer && bitmap.contents != nil)
    precondition(bitmap.contentsGravity == .resizeAspectFill && photo.layer!.masksToBounds)
    precondition(!view.layer!.masksToBounds && view.accessibilityLabel() == "Star")
    precondition(view.hitTest(.zero) == nil)
  }
  let wrapper = NSView(frame: root.bounds)
  let first = NSScrollView(frame: root.bounds)
  let second = NSScrollView(frame: root.bounds)
  root.addSubview(first)
  root.addSubview(second)
  first.additionalSafeAreaInsets = NSEdgeInsets(top: 10, left: 0, bottom: 0, right: 0)
  first.documentView = wrapper
  wrapper.addSubview(view)
  root.layoutSubtreeIfNeeded()
  second.documentView = wrapper
  for height: CGFloat in [30, 50] {
    second.additionalSafeAreaInsets = NSEdgeInsets(top: height, left: 0, bottom: 0, right: 0)
    root.layoutSubtreeIfNeeded()
    let edge = view.subviews.compactMap { $0 as? NSBackgroundExtensionView }.first!
    precondition(
      edge.frame.minY == -second.safeAreaInsets.top && second.safeAreaInsets.top >= height)
    precondition(bitmap.superlayer === edge.contentView?.layer && view.frame == rect)
  }
  view.imageEdges = 0
  precondition(bg.superview == nil && bitmap.superlayer === view.layer && bitmap.contents != nil)
  precondition(view.layer!.masksToBounds)
  view.configure(
    source: "assets/next.png", kind: 1, fit: 3, tint: nil, label: "Next", loader: loader,
    onNatural: nil)
  precondition(bitmap.contents == nil, "previous image survived a source change")
  view.imageEdges = 2
  view.resetForRecycle(newId: 2)
  precondition(view.subviews.isEmpty && bitmap.contents == nil && view.imageEdges == 0)
}
