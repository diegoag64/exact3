// Native Apple (iOS) session adapter for `@exact/keyboard`
// (LLP 1172.008 E2/E3/E7/E12, LLP 1209.003 D1).
// Conforms to the generated `ExactKeyboardCoreSlice`. Each session observes the keyboard
// notifications for one window: the reported height is the part of the keyboard's end
// frame inside that window, and `dismiss` ends editing in that window only. Every
// observer token is removed in `destroy(sessionId:)` and `deinit` (zero globals, P12).

import CoreGraphics
import ExactModules
import Foundation
import os

#if canImport(UIKit)
  import UIKit
#endif

/// Height in points of `keyboardFrame` inside `windowBounds`, both in the window's
/// coordinate space; zero when the keyboard frame lies outside the window.
public func exactKeyboardOverlap(keyboardFrame: CGRect, windowBounds: CGRect) -> Int64 {
  let overlap = keyboardFrame.intersection(windowBounds)
  if overlap.isNull || overlap.isEmpty {
    return 0
  }
  return max(0, min(4096, Int64(overlap.height.rounded())))
}

/// Session-scoped Apple keyboard observer and dismiss controller for `@exact/keyboard`.
public final class ExactKeyboardSession: ExactKeyboardCoreSlice {
  public let packageId: String = "@exact/keyboard"
  public let sliceName: String = "core"

  #if canImport(UIKit)
    /// The window this session's keyboard metrics and `dismiss` are bound to.
    public typealias WindowProvider = @MainActor @Sendable () -> UIWindow?
  #endif

  private struct ObserverBox: @unchecked Sendable {
    let token: NSObjectProtocol
  }

  private struct State: Sendable {
    var destroyed: Bool = false
    var latestMetrics = KeyboardMetrics(visible: false, heightPx: 0, durationMs: 0)
    var accessoryItems: [String] = []
    var listeners: [UInt64: @Sendable (KeyboardMetrics) -> Void] = [:]
    var nextListenerId: UInt64 = 0
    var observerTokens: [ObserverBox] = []
  }

  private let lock: OSAllocatedUnfairLock<State>
  private let notificationCenter: NotificationCenter
  #if canImport(UIKit)
    private let windowProvider: WindowProvider

    public init(
      window windowProvider: @escaping WindowProvider,
      notificationCenter: NotificationCenter = .default,
      registerSystemObservers: Bool = true
    ) {
      self.lock = OSAllocatedUnfairLock(initialState: State())
      self.notificationCenter = notificationCenter
      self.windowProvider = windowProvider
      if registerSystemObservers {
        installObservers()
      }
    }
  #else
    public init(notificationCenter: NotificationCenter = .default) {
      self.lock = OSAllocatedUnfairLock(initialState: State())
      self.notificationCenter = notificationCenter
    }
  #endif

  deinit {
    for box in teardown() {
      notificationCenter.removeObserver(box.token)
    }
  }

  @MainActor
  public func dismiss(context: CallContext, args _: ExactKeyboard_DismissArgs) async throws {
    try ensureAlive()
    guard context.foreground else {
      throw ModuleCallError.custom(
        code: "FOREGROUND_REQUIRED",
        message: "dismiss requires foreground session state"
      )
    }
    #if os(iOS) && canImport(UIKit)
      guard let window = windowProvider() else {
        return
      }
      if window.endEditing(true) {
        publish(metrics: KeyboardMetrics(visible: false, heightPx: 0, durationMs: 0))
      }
    #else
      throw ModuleCallError.declaredRefusal(
        reason: "macOS and tvOS do not expose an iOS IME overlay keyboard"
      )
    #endif
  }

  public func setAccessoryItems(_ items: [String]) throws {
    try lock.withLock { state in
      if state.destroyed {
        throw Self.destroyedError
      }
      state.accessoryItems = items
    }
  }

  public func subscribeMetrics(
    _ handler: @escaping @Sendable (KeyboardMetrics) -> Void
  ) throws -> UInt64 {
    try lock.withLock { state in
      if state.destroyed {
        throw Self.destroyedError
      }
      state.nextListenerId += 1
      let id = state.nextListenerId
      state.listeners[id] = handler
      return id
    }
  }

  public func unsubscribeMetrics(id: UInt64) {
    lock.withLock { state in
      _ = state.listeners.removeValue(forKey: id)
    }
  }

  public func currentMetrics() throws -> KeyboardMetrics {
    try lock.withLock { state in
      if state.destroyed {
        throw Self.destroyedError
      }
      return state.latestMetrics
    }
  }

  public func destroy(sessionId _: UInt64) async {
    for box in teardown() {
      notificationCenter.removeObserver(box.token)
    }
  }

  private static let destroyedError = ModuleCallError.custom(
    code: "SESSION_DESTROYED",
    message: "@exact/keyboard session is destroyed"
  )

  private func teardown() -> [ObserverBox] {
    lock.withLock { state -> [ObserverBox] in
      state.destroyed = true
      state.listeners.removeAll()
      state.accessoryItems.removeAll()
      let all = state.observerTokens
      state.observerTokens.removeAll()
      return all
    }
  }

  private func ensureAlive() throws {
    if lock.withLock({ $0.destroyed }) {
      throw Self.destroyedError
    }
  }

  private func publish(metrics: KeyboardMetrics) {
    let callbacks: [@Sendable (KeyboardMetrics) -> Void] = lock.withLock { state in
      guard !state.destroyed else { return [] }
      state.latestMetrics = metrics
      return Array(state.listeners.values)
    }
    for callback in callbacks {
      callback(metrics)
    }
  }

  #if canImport(UIKit)
    private func installObservers() {
      #if os(iOS)
        let names: [Notification.Name] = [
          UIResponder.keyboardWillChangeFrameNotification,
          UIResponder.keyboardWillShowNotification,
          UIResponder.keyboardWillHideNotification,
        ]
        let provider = windowProvider
        var installed: [ObserverBox] = []
        for name in names {
          let token = notificationCenter.addObserver(
            forName: name,
            object: nil,
            queue: .main
          ) { [weak self] notification in
            let info = notification.userInfo
            let screenFrame = info?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect
            let seconds = info?[UIResponder.keyboardAnimationDurationUserInfoKey] as? Double
            let heightPx = MainActor.assumeIsolated { () -> Int64 in
              guard let window = provider(), let screenFrame else { return 0 }
              let frame = window.convert(screenFrame, from: window.screen.coordinateSpace)
              return exactKeyboardOverlap(keyboardFrame: frame, windowBounds: window.bounds)
            }
            let durationMs = max(0, min(2000, Int64(((seconds ?? 0) * 1000).rounded())))
            self?.publish(
              metrics: KeyboardMetrics(
                visible: heightPx > 0,
                heightPx: heightPx,
                durationMs: durationMs
              )
            )
          }
          installed.append(ObserverBox(token: token))
        }
        let tokens = installed
        lock.withLock { state in
          state.observerTokens.append(contentsOf: tokens)
        }
      #endif
    }
  #endif
}
