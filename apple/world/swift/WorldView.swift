// iOS UIKit World Host view over CAMetalLayer (LLP 1187.000 U1-U3).
// Public UIKit and QuartzCore API only; zero process-global state.
import QuartzCore
import UIKit

/// UIKit canvas host backed directly by a `CAMetalLayer` for mounted 3D game
/// worlds. Delivers monotonic-timestamp touches and hardware keyboard presses
/// to the world frame thread and wakes the main thread via a coalescing
/// `DispatchSource` when a newer `exactSurface` JSON record is ready.
@MainActor
final class WorldView: UIView {
  override class var layerClass: AnyClass { CAMetalLayer.self }

  var metalLayer: CAMetalLayer { layer as! CAMetalLayer }

  var surfaceName: String = "world"
  var onRecord: ((String) -> Void)?
  var onPointer: ((UInt8, CGPoint, TimeInterval) -> Void)?
  var onKey: ((String, Bool, TimeInterval) -> Void)?
  var onResize: ((UInt32, UInt32, Float) -> Void)?
  var onVisibility: ((Bool) -> Void)?

  private var wakeSource: DispatchSourceUserDataAdd?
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
    wakeSource?.cancel()
  }

  /// Installs a coalescing main-queue wake source that invokes `drain` at most
  /// once per runloop turn regardless of frame rate.
  func installWake(_ drain: @escaping @MainActor () -> Void) {
    wakeSource?.cancel()
    let source = DispatchSource.makeUserDataAddSource(queue: .main)
    source.setEventHandler {
      MainActor.assumeIsolated {
        drain()
      }
    }
    source.resume()
    wakeSource = source
  }

  /// Thread-safe signal callable from the dedicated world frame thread.
  nonisolated func signalWake() {
    Task { @MainActor [weak self] in
      self?.wakeSource?.add(data: 1)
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
      onResize?(widthPx, heightPx, Float(scale))
    }
  }

  override func didMoveToWindow() {
    super.didMoveToWindow()
    onVisibility?(window != nil)
    if window != nil {
      setNeedsLayout()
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
    guard let handler = onPointer else { return }
    for touch in touches {
      let pt = touch.location(in: self)
      handler(phase, pt, timestamp > 0 ? timestamp : touch.timestamp)
    }
  }

  private func forwardPresses(_ presses: Set<UIPress>, down: Bool, timestamp: TimeInterval) -> Bool
  {
    guard let handler = onKey else { return false }
    var handled = false
    for press in presses {
      guard let key = press.key else { continue }
      let chars = key.charactersIgnoringModifiers
      if !chars.isEmpty {
        handler(chars, down, timestamp)
        handled = true
      }
    }
    return handled
  }
}
