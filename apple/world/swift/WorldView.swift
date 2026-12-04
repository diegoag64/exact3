// iOS UIKit World Host view over CAMetalLayer (LLP 1187.000 U1-U3).
// Public UIKit and QuartzCore API only; zero process-global state.
import QuartzCore
import UIKit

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

  var presentedFrameCount: UInt64 {
    guard let handle else { return 0 }
    return exact_world_frame_count(handle)
  }

  private var handle: OpaquePointer?
  private var recordBuffer = [UInt8](repeating: 0, count: 65_536)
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
    metalLayer.pixelFormat = .bgra8Unorm
    metalLayer.framebufferOnly = true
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

  /// Mounts the underlying Rust world frame thread onto this view's `CAMetalLayer`.
  func mountIfNeeded() {
    guard handle == nil else { return }
    let scale = max(window?.screen.scale ?? traitCollection.displayScale, 1.0)
    let widthPx = max(UInt32((bounds.width * scale).rounded()), 1)
    let heightPx = max(UInt32((bounds.height * scale).rounded()), 1)
    let wake = Unmanaged.passRetained(WorldWake(self)).toOpaque()
    let layerPtr = Unmanaged.passUnretained(metalLayer).toOpaque()
    let nameBytes = Array(surfaceName.utf8)
    let mounted = nameBytes.withUnsafeBufferPointer { buf in
      exact_world_mount(
        buf.baseAddress,
        buf.count,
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
    if let mounted {
      handle = mounted
      drainWorldOutputs()
    }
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
      metalLayer.drawableSize = nextSize
      if let handle {
        exact_world_resize(handle, widthPx, heightPx, Float(scale))
      }
    }
  }

  override func didMoveToWindow() {
    super.didMoveToWindow()
    if window != nil {
      mountIfNeeded()
      if let handle {
        exact_world_set_visible(handle, true)
      }
      setNeedsLayout()
    } else if let handle {
      exact_world_set_visible(handle, false)
    }
  }

  override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
    forwardTouches(touches, phase: 0, timestamp: event?.timestamp ?? 0)
  }

  override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
    forwardTouches(touches, phase: 1, timestamp: event?.timestamp ?? 0)
  }

  override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
    forwardTouches(touches, phase: 2, timestamp: event?.timestamp ?? 0)
  }

  override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
    forwardTouches(touches, phase: 3, timestamp: event?.timestamp ?? 0)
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

  private func forwardTouches(_ touches: Set<UITouch>, phase: UInt8, timestamp: TimeInterval) {
    guard let handle else { return }
    for touch in touches {
      let pt = touch.location(in: self)
      exact_world_pointer(
        handle,
        phase,
        Double(pt.x),
        Double(pt.y),
        timestamp > 0 ? timestamp : touch.timestamp
      )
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
