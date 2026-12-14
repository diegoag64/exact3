struct MacPointerTarget {
  var down = false
  var motion = false
  var up = false
  var cursor: NSCursor?

  var listens: Bool { down || motion || up }
  var hits: Bool { listens || cursor != nil }
}

func macHasPointerTarget(_ snapshot: Snapshot, _ id: UInt32) -> Bool {
  exact_snapshot_row(snapshot.raw, SceneTable.pointertarget.rawValue, UInt64(id)) != nil
}

@MainActor func applyMacPointerTarget(_ view: NSView, _ snapshot: Snapshot, _ id: UInt32) {
  guard let box = view as? SceneBoxView else { return }
  guard let row: ExactScenePointerTarget = snapshot.row(id, .pointertarget) else {
    box.pointerTarget = MacPointerTarget()
    return
  }
  let name = stringBytes {
    exact_snapshot_side_text(snapshot.raw, SceneTable.pointertarget.rawValue, UInt64(id), $0)
  }
  let cursor: NSCursor?
  switch name {
  case "col-resize", "ew-resize": cursor = .resizeLeftRight
  case "row-resize", "ns-resize": cursor = .resizeUpDown
  case "e-resize": cursor = .resizeRight
  case "w-resize": cursor = .resizeLeft
  case "n-resize": cursor = .resizeUp
  case "s-resize": cursor = .resizeDown
  case "grab": cursor = .openHand
  case "grabbing": cursor = .closedHand
  case "pointer": cursor = .pointingHand
  case "text": cursor = .iBeam
  case "crosshair": cursor = .crosshair
  case "not-allowed": cursor = .operationNotAllowed
  case "copy": cursor = .dragCopy
  case "default": cursor = .arrow
  default: cursor = nil
  }
  box.pointerTarget = MacPointerTarget(
    down: row.down != 0, motion: row.motion != 0, up: row.up != 0, cursor: cursor)
}

@MainActor final class MacPointerInput {
  private final class Contact {
    weak var owner: SceneBoxView?
    let node: UInt32
    let generation: UInt32
    let start: NSPoint
    var last: NSEvent
    var dragged = false

    @MainActor init(_ box: SceneBoxView, _ node: ExactSceneNode, _ event: NSEvent) {
      owner = box
      self.node = node.node
      generation = node.generation
      start = event.locationInWindow
      last = event
    }
  }

  private var held: Contact?
  private var pending: Contact?
  private var frame: CADisplayLink?
  private weak var host: SessionView?

  func cursor(_ hit: NSView?) -> NSCursor? {
    if let held, let host, let box = live(held, host), let cursor = box.pointerTarget.cursor {
      return cursor
    }
    var view = hit
    while let box = view as? SceneBoxView {
      if !box.isDisabled, !box.pointerEventsNone, let cursor = box.pointerTarget.cursor {
        return cursor
      }
      if box.isPressable { break }
      view = box.superview
    }
    return nil
  }

  private func contact(_ host: SessionView, _ event: NSEvent, _ hit: NSView?) -> Contact? {
    guard let snapshot = host.snapshot else { return nil }
    var view = hit
    while let box = view as? SceneBoxView {
      if box.pointerTarget.listens, !box.isDisabled, !box.pointerEventsNone,
        let node = snapshot.node(box.nodeId), !snapshot.inert(box.nodeId)
      {
        return Contact(box, node, event)
      }
      if box.isPressable { break }
      view = box.superview
    }
    return nil
  }

  private func live(_ contact: Contact, _ host: SessionView) -> SceneBoxView? {
    guard let box = contact.owner, host.views[contact.node] === box, box.nodeId == contact.node,
      let snapshot = host.snapshot, snapshot.node(contact.node)?.generation == contact.generation,
      !snapshot.inert(contact.node), !box.isDisabled, !box.pointerEventsNone,
      !box.isHiddenOrHasHiddenAncestor, box.window === host.window
    else { return nil }
    return box
  }

  private func post(_ host: SessionView, _ c: Contact, _ kind: SceneNativeEvent) {
    guard let box = live(c, host), let snapshot = host.snapshot, let session = host.session else {
      return
    }
    let event = c.last
    let offset = box.convert(event.locationInWindow, from: nil)
    let point = host.convert(event.locationInWindow, from: nil)
    let flags = event.modifierFlags
    var modifiers = 0
    if flags.contains(.shift) { modifiers |= 1 }
    if flags.contains(.control) { modifiers |= 2 }
    if flags.contains(.option) { modifiers |= 4 }
    if flags.contains(.command) { modifiers |= 8 }
    let pressed = kind != .pointerup && event.type != .mouseMoved
    let pressure = pressed ? (event.pressure > 0 ? min(event.pressure, 1) : 0.5) : 0
    let payload =
      "\(offset.x),\(offset.y),\(point.x),\(point.y),\(pressure),\(pressed ? 1 : 0),\(modifiers)"
    let target = ExactSceneTarget(
      revision: snapshot.header.revision, node: c.node, generation: c.generation)
    if postAppNativeEvent(session, target, kind.rawValue, payload, snapshot) { host.take() }
  }

  // Keep only the latest position per display frame. A hidden view has no display callbacks.
  private func schedule(_ host: SessionView, _ c: Contact) {
    let waiting = pending != nil
    pending = c
    guard !waiting else { return }
    self.host = host
    if host.window?.occlusionState.contains(.visible) == true {
      if let frame {
        frame.isPaused = false
        return
      }
      let link = host.displayLink(target: self, selector: #selector(step))
      link.add(to: .main, forMode: .common)
      frame = link
    } else {
      DispatchQueue.main.async { [weak self] in self?.step() }
    }
  }

  @objc private func step() {
    if held != nil {
      frame?.isPaused = true
    } else {
      frame?.invalidate()
      frame = nil
    }
    guard let c = pending, let host else { return }
    pending = nil
    post(host, c, .pointermove)
  }

  func cancel() {
    frame?.invalidate()
    frame = nil
    pending = nil
    (held?.owner as? SceneControlView)?.setPressed(false)
    held = nil
  }

  func end(_ host: SessionView, release: NSEvent? = nil) {
    if pending != nil { step() }
    guard let c = held else { return }
    cancel()
    if let release { c.last = release }
    if c.owner?.pointerTarget.up == true { post(host, c, .pointerup) }
  }

  func moved(_ host: SessionView, _ event: NSEvent, _ hit: NSView?) {
    if held == nil, let c = contact(host, event, hit), c.owner?.pointerTarget.motion == true {
      schedule(host, c)
    }
  }

  func route(_ host: SessionView, _ event: NSEvent) -> Bool {
    guard event.window == nil || event.window === host.window else { return false }
    switch event.type {
    case .leftMouseDown:
      if pending != nil || held != nil { end(host) }
      let hit = host.contentHit(at: event.locationInWindow)
      guard let c = contact(host, event, hit), let box = c.owner else { return false }
      host.flushPendingFocusOut()
      self.host = host
      held = c
      (box as? SceneControlView)?.setPressed(true)
      if box.pointerTarget.down { post(host, c, .pointerdown) }
    case .leftMouseDragged, .leftMouseUp:
      guard let c = held else { return false }
      let p = event.locationInWindow
      if hypot(p.x - c.start.x, p.y - c.start.y) > 4 { c.dragged = true }
      if event.type == .leftMouseUp {
        end(host, release: event)
        if !c.dragged, let box = live(c, host), box.isPressable,
          box.acceptsPointerPress(at: p)
        {
          _ = host.performAccessiblePress(c.node)
        }
      } else {
        c.last = event
        if c.owner?.pointerTarget.motion == true { schedule(host, c) }
      }
    default: return false
    }
    return true
  }
}
