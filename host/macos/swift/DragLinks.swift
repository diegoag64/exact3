import AppKit

@MainActor
func bindDragLink(_ view: SceneControlView, _ node: ExactSceneNode?, _ snapshot: Snapshot?) {
  let current = view.gestureRecognizers.first { $0 is LinkDrag } as? LinkDrag
  guard let node, let snapshot,
    snapshot.row(node.node, .dragoffer) as ExactSceneDragOffer? != nil
  else {
    if let current { view.removeGestureRecognizer(current) }
    return
  }
  if let current {
    if current.id == node.node && current.generation == node.generation { return }
    view.removeGestureRecognizer(current)
  }
  view.addGestureRecognizer(LinkDrag(node))
}

@MainActor
final class LinkSource: NSObject, NSDraggingSource {
  let localTransfer: LocalLinkTransfer?
  let item = NSPasteboardItem()

  init?(_ offer: LinkOffer) {
    localTransfer = offer.localTransfer
    super.init()
    guard offer.plain.isEmpty || item.setString(offer.plain, forType: .string),
      offer.html.isEmpty || item.setData(offer.html, forType: .html)
    else { return nil }
  }

  func draggingSession(
    _ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext
  ) -> NSDragOperation { .copy }
}

final class LinkDrag: NSPanGestureRecognizer {
  let id: UInt32
  let generation: UInt32
  private var origin: NSPoint?

  init(_ node: ExactSceneNode) {
    id = node.node
    generation = node.generation
    super.init(target: nil, action: nil)
    target = self
    action = #selector(lift)
  }

  required init?(coder: NSCoder) { nil }

  private func eligible(at point: NSPoint) -> Snapshot? {
    guard let control = view as? SceneControlView, let host = control.enclosingSessionView(),
      !host.retired, host.views[id] === control, let scene = host.snapshot,
      scene.acceptsTarget(id, generation: generation), !scene.inert(id),
      let node = scene.node(id), node.flags & SceneFlag.disabled == 0,
      control.acceptsPointerPress(at: point)
    else { return nil }
    return scene
  }

  func source(at point: NSPoint) -> LinkSource? {
    guard let scene = eligible(at: point), let offer = LinkOffer(scene, id) else { return nil }
    return LinkSource(offer)
  }

  override func mouseDown(with event: NSEvent) {
    let point = event.locationInWindow
    guard eligible(at: point) != nil else {
      state = .failed
      return
    }
    origin = point
    super.mouseDown(with: event)
  }

  override func reset() {
    origin = nil
    super.reset()
  }

  @objc private func lift() {
    if state == .began { beginLift() }
  }

  func beginLift() {
    guard let origin, let control = view as? SceneControlView else { return }
    self.origin = nil
    control.setPressed(false)
    guard eligible(at: origin) != nil else { return }
    func previewRect() -> NSRect {
      guard let window = control.window else { return .zero }
      // An unclipped view can see past its bounds, including behind a toolbar.
      let content = control.convert(window.contentLayoutRect, from: nil)
      return control.bounds.intersection(control.visibleRect).intersection(content)
    }
    let rect = previewRect()
    guard !rect.isEmpty, let bitmap = control.bitmapImageRepForCachingDisplay(in: rect) else {
      return
    }
    control.cacheDisplay(in: rect, to: bitmap)
    let image = NSImage(size: rect.size)
    image.addRepresentation(bitmap)
    // Drawing can run application code. Recheck the original window hit at handoff.
    guard previewRect() == rect, let source = source(at: origin) else { return }
    let item = NSDraggingItem(pasteboardWriter: source.item)
    item.setDraggingFrame(rect, contents: image)
    if #available(macOS 27, *) {
      _ = control.beginDraggingSession(items: [item], gesture: self, source: source)
    } else if let event = NSApp.currentEvent, event.window === control.window,
      event.type == .leftMouseDragged
    {
      control.beginDraggingSession(with: [item], event: event, source: source)
    }
  }
}
