// iOS UIKit World Host view over CAMetalLayer (LLP 1187.000 U1-U3).
// Public UIKit and QuartzCore API only; zero process-global state.
import QuartzCore
import UIKit

private final class LifecycleObservers {
  private let tokens: [NSObjectProtocol]

  init(_ tokens: [NSObjectProtocol]) {
    self.tokens = tokens
  }

  deinit {
    let center = NotificationCenter.default
    for token in tokens {
      center.removeObserver(token)
    }
  }
}

private final class WorldWake {
  let source = DispatchSource.makeUserDataAddSource(queue: .main)

  init(_ view: WorldView) {
    source.setEventHandler { [weak view] in
      MainActor.assumeIsolated {
        view?.drainWorldOutputs()
      }
    }
    source.resume()
  }

  deinit {
    source.cancel()
  }
}

/// Projected 3D world-space anchor in logical UIKit view points.
struct WorldAnchor: Equatable {
  let id: UInt32
  let screenX: Float
  let screenY: Float
  let depth: Float
  let visible: Bool
}

/// UIKit canvas host backed directly by a `CAMetalLayer` for mounted 3D game
/// worlds. Binds directly to `exact_world.h`, delivers monotonic-timestamp
/// touches and hardware keyboard presses to the world frame thread, and wakes
/// the main thread via a coalescing `DispatchSource` when a newer
/// `exactSurface` JSON record is ready.
@MainActor
final class WorldView: UIView {
  override class var layerClass: AnyClass { CAMetalLayer.self }

  var metalLayer: CAMetalLayer { layer as! CAMetalLayer }

  var surfaceName: String = "world"
  var onRecord: ((String) -> Void)?
  var onAnchors: (([WorldAnchor]) -> Void)?
  /// Called with each refusal the world reports, after it is logged.
  var onRefusal: ((String) -> Void)?
  /// Why the world could not mount or ended; no mount is tried after it.
  private(set) var failure: String?

  var presentedFrameCount: UInt64 {
    guard let handle else { return 0 }
    return exact_world_frame_count(handle)
  }

  private var handle: OpaquePointer?
  private var lifecycleObservers: LifecycleObservers?
  private var suspended: Bool = false
  private var lastRefusal: String?
  private var recordBuffer = [UInt8](repeating: 0, count: 65_536)
  private var refusalBuffer = [UInt8](repeating: 0, count: 4_096)
  private var anchorBuffer = [ExactWorldAnchor](
    repeating: ExactWorldAnchor(id: 0, screen_x: 0, screen_y: 0, depth: 0, visible: false),
    count: 128
  )
  private var hapticBuffer = [ExactWorldHaptic](
    repeating: ExactWorldHaptic(kind: 0, intensity: 0, sharpness: 0),
    count: 32
  )
  private let lightImpact = UIImpactFeedbackGenerator(style: .light)
  private let mediumImpact = UIImpactFeedbackGenerator(style: .medium)
  private let heavyImpact = UIImpactFeedbackGenerator(style: .heavy)
  private let selectionFeedback = UISelectionFeedbackGenerator()
  private let notificationFeedback = UINotificationFeedbackGenerator()
  private var lastDrawableSize: CGSize = .zero
  private var lastScale: CGFloat = 0

  override init(frame: CGRect) {
    super.init(frame: frame)
    isMultipleTouchEnabled = true
    isOpaque = true
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) {
    fatalError("WorldView is instantiated programmatically")
  }

  deinit {
    if let h = handle {
      exact_world_close(h)
    }
  }

  /// The directory a world keeps its saves in across launches (A14): the
  /// app's Application Support, which the system neither shares nor purges.
  private static func saveDirectory() -> [UInt8]? {
    guard
      let base = try? FileManager.default.url(
        for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
    else {
      NSLog("Exact refused: no Application Support directory; world saves are not kept")
      return nil
    }
    return Array(base.appendingPathComponent("exact-worlds", isDirectory: true).path.utf8)
  }

  /// Mounts the underlying Rust world frame thread onto this view's `CAMetalLayer`.
  func mountIfNeeded() {
    guard handle == nil, failure == nil else { return }
    let scale = max(window?.screen.scale ?? traitCollection.displayScale, 1.0)
    let widthPx = max(UInt32((bounds.width * scale).rounded()), 1)
    let heightPx = max(UInt32((bounds.height * scale).rounded()), 1)
    let wake = Unmanaged.passRetained(WorldWake(self)).toOpaque()
    let layerPtr = Unmanaged.passUnretained(metalLayer).toOpaque()
    let nameBytes = Array(surfaceName.utf8)
    let dirBytes = Self.saveDirectory()
    let mounted = nameBytes.withUnsafeBufferPointer { name in
      (dirBytes ?? []).withUnsafeBufferPointer { dir in
        exact_world_mount(
          name.baseAddress,
          name.count,
          dirBytes == nil ? nil : dir.baseAddress,
          dir.count,
          layerPtr,
          widthPx,
          heightPx,
          Float(scale),
          UInt(bitPattern: wake),
          { token in
            guard let raw = UnsafeRawPointer(bitPattern: token) else { return }
            Unmanaged<WorldWake>.fromOpaque(raw).takeUnretainedValue().source.add(data: 1)
          },
          { token in
            guard let raw = UnsafeRawPointer(bitPattern: token) else { return }
            Unmanaged<WorldWake>.fromOpaque(raw).release()
          }
        )
      }
    }
    if let mounted {
      handle = mounted
      drainWorldOutputs()
    } else {
      fail("the world table names no world \(surfaceName), or its layer could not be configured")
    }
  }

  private func fail(_ reason: String) {
    failure = reason
    NSLog("Exact refused: world %@: %@", surfaceName, reason)
    onRefusal?(reason)
  }

  /// Releases a Contract `postMessage(text, surface)` command to the world thread.
  @discardableResult
  func postMessage(_ text: String) -> Bool {
    guard let handle else { return false }
    let bytes = Array(text.utf8)
    return bytes.withUnsafeBufferPointer { buf in
      exact_world_post_message(handle, buf.baseAddress, buf.count)
    }
  }

  func drainWorldOutputs() {
    drainSurfaceRecord()
    drainAnchors()
    drainHaptics()
    drainRefusals()
  }

  /// Logs each refusal the world reports; a world that ended is closed, and
  /// its last refusal is the failure the view keeps.
  func drainRefusals() {
    guard let handle else { return }
    var reasons: [String] = []
    func collectRefusals() {
      while true {
        let count = refusalBuffer.withUnsafeMutableBufferPointer { buf in
          exact_world_take_refusal(handle, buf.baseAddress, buf.count)
        }
        guard count > 0 else { break }
        let reason = String(decoding: refusalBuffer.prefix(count), as: UTF8.self)
        NSLog("Exact refused: world %@: %@", surfaceName, reason)
        reasons.append(reason)
        lastRefusal = reason
      }
    }
    let endedBefore = exact_world_ended(handle)
    collectRefusals()
    let ended = endedBefore || exact_world_ended(handle)
    if ended {
      // Drain again after observing `ended` so any refusal queued right before
      // the frame thread exited is collected before closing the handle.
      collectRefusals()
      self.handle = nil
      lifecycleObservers = nil
      exact_world_close(handle)
      failure = lastRefusal ?? "the world ended"
    }
    for reason in reasons {
      onRefusal?(reason)
    }
  }

  func drainSurfaceRecord() {
    guard let handle else { return }
    let count = recordBuffer.withUnsafeMutableBufferPointer { buf in
      exact_world_take_record(handle, buf.baseAddress, buf.count)
    }
    if count > 0, let json = String(bytes: recordBuffer.prefix(count), encoding: .utf8) {
      onRecord?(json)
    }
  }

  func drainAnchors() {
    guard let handle else { return }
    let count = anchorBuffer.withUnsafeMutableBufferPointer { buf in
      exact_world_take_anchors(handle, buf.baseAddress, buf.count)
    }
    guard count > 0 else { return }
    let anchors = anchorBuffer.prefix(count).map { raw in
      WorldAnchor(
        id: raw.id,
        screenX: raw.screen_x,
        screenY: raw.screen_y,
        depth: raw.depth,
        visible: raw.visible
      )
    }
    onAnchors?(anchors)
  }

  func drainHaptics() {
    guard let handle else { return }
    let count = hapticBuffer.withUnsafeMutableBufferPointer { buf in
      exact_world_take_haptics(handle, buf.baseAddress, buf.count)
    }
    guard count > 0 else { return }
    for cue in hapticBuffer.prefix(count) {
      let intensity = CGFloat(min(max(cue.intensity, 0), 1))
      switch cue.kind {
      case 0:
        lightImpact.impactOccurred(intensity: intensity)
      case 1:
        mediumImpact.impactOccurred(intensity: intensity)
      case 2:
        heavyImpact.impactOccurred(intensity: intensity)
      case 3:
        selectionFeedback.selectionChanged()
      case 4:
        notificationFeedback.notificationOccurred(.success)
      case 5:
        notificationFeedback.notificationOccurred(.warning)
      default:
        notificationFeedback.notificationOccurred(.error)
      }
    }
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    let scale = max(window?.screen.scale ?? traitCollection.displayScale, 1.0)
    let widthPx = max(UInt32((bounds.width * scale).rounded()), 1)
    let heightPx = max(UInt32((bounds.height * scale).rounded()), 1)
    let nextSize = CGSize(width: CGFloat(widthPx), height: CGFloat(heightPx))
    if nextSize != lastDrawableSize || scale != lastScale {
      lastDrawableSize = nextSize
      lastScale = scale
      metalLayer.contentsScale = scale
      if let handle {
        exact_world_resize(handle, widthPx, heightPx, Float(scale))
      }
    }
  }

  private func setSuspended(_ next: Bool) {
    guard suspended != next else { return }
    suspended = next
    if let handle {
      exact_world_set_suspended(handle, next)
    }
  }

  private func installLifecycleObservers(for window: UIWindow) {
    let center = NotificationCenter.default
    let entries: [(Notification.Name, Any?, Bool)]
    if let scene = window.windowScene {
      entries = [
        (UIScene.willDeactivateNotification, scene, true),
        (UIScene.didEnterBackgroundNotification, scene, true),
        (UIScene.willEnterForegroundNotification, scene, false),
        (UIScene.didActivateNotification, scene, false),
      ]
      if scene.activationState == .background {
        setSuspended(true)
      }
    } else {
      entries = [
        (UIApplication.willResignActiveNotification, nil, true),
        (UIApplication.didEnterBackgroundNotification, nil, true),
        (UIApplication.willEnterForegroundNotification, nil, false),
        (UIApplication.didBecomeActiveNotification, nil, false),
      ]
    }
    let tokens = entries.map { (name, object, shouldSuspend) in
      center.addObserver(forName: name, object: object, queue: .main) { [weak self] _ in
        MainActor.assumeIsolated {
          self?.setSuspended(shouldSuspend)
        }
      }
    }
    lifecycleObservers = LifecycleObservers(tokens)
  }

  override func didMoveToWindow() {
    super.didMoveToWindow()
    lifecycleObservers = nil
    if let window {
      mountIfNeeded()
      if let handle {
        exact_world_set_visible(handle, true)
        if suspended {
          exact_world_set_suspended(handle, true)
        }
      }
      installLifecycleObservers(for: window)
      setNeedsLayout()
    } else if let handle {
      exact_world_set_visible(handle, false)
    }
  }

  override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
    forwardTouches(touches, phase: 0, event: event)
  }

  override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
    forwardTouches(touches, phase: 1, event: event)
  }

  override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
    forwardTouches(touches, phase: 2, event: event)
  }

  override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
    forwardTouches(touches, phase: 3, event: event)
  }

  override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
    if !forwardPresses(presses, down: true, timestamp: event?.timestamp ?? 0) {
      super.pressesBegan(presses, with: event)
    }
  }

  override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
    if !forwardPresses(presses, down: false, timestamp: event?.timestamp ?? 0) {
      super.pressesEnded(presses, with: event)
    }
  }

  override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
    if !forwardPresses(presses, down: false, timestamp: event?.timestamp ?? 0) {
      super.pressesCancelled(presses, with: event)
    }
  }

  private func forwardTouches(_ touches: Set<UITouch>, phase: UInt8, event: UIEvent?) {
    guard let handle else { return }
    for touch in touches {
      let samples = event?.coalescedTouches(for: touch) ?? [touch]
      for sample in samples {
        let pt = sample.location(in: self)
        let timestamp = sample.timestamp > 0 ? sample.timestamp : (event?.timestamp ?? 0)
        exact_world_pointer(handle, phase, Double(pt.x), Double(pt.y), timestamp)
      }
    }
  }

  private func forwardPresses(_ presses: Set<UIPress>, down: Bool, timestamp: TimeInterval) -> Bool
  {
    guard let handle else { return false }
    var handled = false
    for press in presses {
      guard let key = press.key else { continue }
      let chars = key.charactersIgnoringModifiers
      if !chars.isEmpty {
        let bytes = Array(chars.utf8)
        bytes.withUnsafeBufferPointer { buf in
          exact_world_key(handle, buf.baseAddress, buf.count, down, timestamp)
        }
        handled = true
      }
    }
    return handled
  }
}
