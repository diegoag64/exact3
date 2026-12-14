struct ExactSceneDragOffer {
  var plain_end: UInt32 = 3
  var html_end: UInt32 = 11
  var type_end: UInt32 = 15
}
enum SceneTable: UInt32 { case dragoffer }
func exact_snapshot_side_text(_ scene: Snapshot, _ table: UInt32, _ id: UInt64, _ count: inout Int)
  -> UnsafePointer<UInt8>?
{
  precondition(table == SceneTable.dragoffer.rawValue && id == 9)
  count = scene.bytes.length
  return scene.bytes.bytes.assumingMemoryBound(to: UInt8.self)
}

enum SceneFlag { static let disabled: UInt32 = 2 }
enum Table { case href }
struct ExactSceneNode {
  let node: UInt32 = 9
  var generation: UInt32 = 1
  var flags: UInt32 = 0
}
struct ExactSceneHref {
  var springload: UInt32 = 1
  var external: UInt32 = 0
}
final class Snapshot {
  var raw: Snapshot { self }
  var bytes = Data("山<b>A</b>type42".utf8) as NSData
  var offer: ExactSceneDragOffer? = ExactSceneDragOffer()
  func row(_ id: UInt32, _ table: SceneTable) -> ExactSceneDragOffer? { offer }
  var link = ExactSceneHref()
  var published = ExactSceneNode()
  var path = "/first"
  var covered = false
  func row(_ id: UInt32, _ table: Table) -> ExactSceneHref? { link }
  func node(_ id: UInt32) -> ExactSceneNode? { published }
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool {
    id == 9 && generation == published.generation
  }
  func inert(_ id: UInt32) -> Bool { covered }
}
func appHrefValue(_ scene: Snapshot, _ id: UInt32) -> String { scene.path }
final class SessionView: NSView {
  var retired = false
  var views: [UInt32: NSView] = [:]
  var snapshot: Snapshot?
  var finishEditing: (() -> Void)?
  func performAccessiblePress(_ id: UInt32, stillEligible: () -> Bool) -> Bool {
    finishEditing?()
    guard stillEligible(), let snapshot else { return false }
    return followAppHref(self, id, snapshot)
  }
}
class SceneBoxView: NSView {
  var pointerEventsNone = false
  var isDisabled = false
  var expandedHitBounds: NSRect { bounds }
}
class SceneControlView: SceneBoxView {
  let nodeId: UInt32 = 9
  var presses = 0
  func enclosingSessionView() -> SessionView? { superview as? SessionView }
  var pressed = false
  var lifts: [NSRect] = []
  func setPressed(_ value: Bool) { pressed = value }

  @available(macOS 27, *)
  override func beginDraggingSession(
    items: [NSDraggingItem], gesture: NSGestureRecognizer, source: NSDraggingSource
  ) -> NSDraggingSession? {
    precondition(!pressed && items.count == 1 && !items[0].draggingFrame.isEmpty)
    precondition(source is LinkSource)
    lifts.append(convert(items[0].draggingFrame, to: nil))
    return nil
  }
  func resetForRecycle(newId: UInt32) { bindDragLink(self, nil, nil) }
}

@MainActor
func followAppHref(_ host: SessionView, _ id: UInt32, _ scene: Snapshot) -> Bool {
  (host.views[id] as! SceneControlView).presses += 1
  return true
}

MainActor.assumeIsolated {
  _ = NSApplication.shared
  let frame = NSRect(x: 0, y: 0, width: 400, height: 520)
  let window = NSWindow(
    contentRect: frame, styleMask: .borderless, backing: .buffered, defer: false)
  let host = SessionView(frame: frame)
  window.contentView = host
  let scene = Snapshot()
  host.snapshot = scene
  let link = AppSceneControl(frame: NSRect(x: 20, y: 80, width: 210, height: 110))
  host.addSubview(link)
  host.views[9] = link

  let point = NSPoint(x: 40, y: 90)
  @MainActor func bind() {
    bindSpringLink(link, scene.published, scene)
    bindDragLink(link, scene.published, scene)
  }
  @MainActor func drag() -> LinkDrag {
    let drags = link.gestureRecognizers.compactMap { $0 as? LinkDrag }
    precondition(drags.count == 1)
    return drags[0]
  }
  @MainActor func start() { precondition(link.updateSpring(1, at: point) == .enabled) }
  @MainActor func activate() { link.activateSpring(1, at: point) }
  bind()
  precondition(link.registeredDraggedTypes.contains(.fileURL))
  let child = NSView(frame: link.bounds)
  link.addSubview(child)
  let initial = drag()
  bind()
  precondition(drag() === initial)
  @MainActor func press(_ recognizer: LinkDrag, at point: NSPoint) {
    // A background window can have no event server. Supply the recognition
    // callback and intercept AppKit at the start of its tracking session.
    let down = NSEvent.mouseEvent(
      with: .leftMouseDown, location: point, modifierFlags: [], timestamp: 0,
      windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1,
      pressure: 1)!
    link.setPressed(true)
    recognizer.mouseDown(with: down)
  }
  if #available(macOS 27, *) {
    press(initial, at: point)
    initial.beginLift()
    initial.beginLift()
    precondition(link.lifts.count == 1, "expected one AppKit drag")
    precondition(link.lifts[0] == link.convert(link.bounds, to: nil))
  }
  let retained = initial.source(at: point)!
  precondition(Set(retained.item.types) == [.string, .html])
  precondition(retained.localTransfer?.type == "type" && retained.localTransfer?.data == "42")
  scene.offer = nil
  precondition(initial.source(at: point) == nil)
  bind()
  precondition(link.gestureRecognizers.isEmpty)
  scene.bytes = Data("<b>A</b>".utf8) as NSData
  scene.offer = ExactSceneDragOffer(plain_end: 0, html_end: 8, type_end: 8)
  bind()
  precondition(drag().source(at: point)?.item.types == [.html])
  scene.bytes = Data("new".utf8) as NSData
  scene.offer = ExactSceneDragOffer(plain_end: 3, html_end: 3, type_end: 3)
  bind()
  precondition(initial.source(at: point) == nil)
  let updated = drag().source(at: point)!
  precondition(updated.item.types == [.string] && updated.localTransfer == nil)
  precondition(updated.item.string(forType: .string) == "new")
  scene.published.flags = SceneFlag.disabled
  precondition(drag().source(at: point) == nil)
  scene.published.flags = 0
  let inner = NSButton(frame: link.bounds)
  link.addSubview(inner)
  precondition(drag().source(at: point) == nil)
  inner.removeFromSuperview()
  start()
  link.pointerEventsNone = true
  precondition(drag().source(at: point) == nil)
  precondition(host.hitTest(point) === child)
  activate()
  precondition(link.presses == 0, "a hittable child bypassed the link pointer policy")
  precondition(link.updateSpring(1, at: point).isEmpty)
  link.pointerEventsNone = false
  start()
  bind()
  link.activateSpring(2, at: point)
  precondition(link.presses == 0)
  activate()
  activate()
  let continued = link.updateSpring(1, at: point)
  activate()
  precondition(link.presses == 1, "a stationary hover opened the same link twice")
  precondition(continued.isEmpty)
  precondition(link.updateSpring(1, at: .zero).isEmpty)
  start()
  link.frame.origin.y += 200
  precondition(drag().source(at: point) == nil)
  activate()
  link.frame.origin.y -= 200
  start()
  scene.covered = true
  precondition(drag().source(at: point) == nil)
  activate()
  scene.covered = false
  start()
  scene.published.generation += 1
  precondition(drag().source(at: point) == nil)
  activate()
  bind()
  start()
  scene.path = "/second"
  bind()
  activate()
  start()
  let recycled = drag()
  link.resetForRecycle(newId: 9)
  bind()
  precondition(recycled.source(at: point) == nil)
  precondition(retained.item.string(forType: .string) == "山")
  precondition(retained.item.data(forType: .html) == Data("<b>A</b>".utf8))
  activate()
  precondition(link.presses == 1)
  start()
  host.finishEditing = { scene.path = "/changed-by-edit" }
  activate()
  precondition(link.presses == 1, "composition changed the destination")
  host.finishEditing = nil
  scene.path = "/caf\u{e9}"
  bind()
  start()
  scene.path = "/cafe\u{301}"
  activate()
  precondition(link.presses == 1, "a different UTF-8 path inherited activation")
  scene.path = "/caf\u{e9}"
  bind()
  start()
  scene.path = "/cafe\u{301}"
  bind()
  activate()
  precondition(link.presses == 1, "changing a path must cancel the dwell")
  start()
  scene.link.springload = 0
  bind()
  activate()
  precondition(link.presses == 1 && link.registeredDraggedTypes.isEmpty)
  precondition(link.updateSpring(1, at: point).isEmpty)
  scene.link.springload = 1
  bind()
  start()
  activate()
  precondition(link.updateSpring(1, at: .zero).isEmpty)
  start()
  activate()
  precondition(link.presses == 3, "leaving and returning should permit another activation")
  precondition(link.updateSpring(2, at: point) == .enabled)

  // AppKit can attach a toolbar during the final focus callback, before the
  // scene has moved the link to the new safe edge.
  window.styleMask = [.titled, .fullSizeContentView]
  window.layoutIfNeeded()
  let top = host.bounds.maxY - host.safeAreaInsets.top
  link.frame.origin.y = top - link.bounds.height
  let held = host.convert(NSPoint(x: link.frame.midX, y: top - 4), to: nil)
  precondition(link.updateSpring(3, at: held) == .enabled)
  precondition(drag().source(at: held) != nil)
  let exposed = link.convert(NSPoint(x: link.bounds.midX, y: link.bounds.midY), to: nil)
  if #available(macOS 27, *) { press(drag(), at: exposed) }
  host.finishEditing = { window.toolbar = NSToolbar(identifier: "navigation") }
  link.activateSpring(3, at: held)
  precondition(host.hitTest(host.superview!.convert(held, from: nil)) === child)
  precondition(!window.contentLayoutRect.contains(held))
  precondition(link.presses == 3, "link opened through the toolbar")
  precondition(link.updateSpring(4, at: held).isEmpty)
  precondition(drag().source(at: held) == nil, "drag lifted through the toolbar")
  // Extra safe padding can still contain interactive content.
  host.additionalSafeAreaInsets = NSEdgeInsets(
    top: link.bounds.height, left: 0, bottom: 0, right: 0)
  precondition(window.contentLayoutRect.contains(exposed))
  precondition(!host.safeAreaRect.contains(host.convert(exposed, from: nil)))
  precondition(link.updateSpring(4, at: exposed) == .enabled)
  precondition(drag().source(at: exposed) != nil)
  if #available(macOS 27, *) {
    drag().beginLift()
    precondition(link.lifts.count == 2)
    let frame = link.convert(link.bounds, to: nil)
    let crop = frame.intersection(window.contentLayoutRect)
    precondition(crop.height < frame.height && crop.contains(exposed))
    precondition(link.lifts.last == crop, "preview included the part behind the toolbar")
  }
}
