import UIKit

// One timer posts the clock reading for the engine's deadline (LLP 1172.005 E1).
// The leeway is the declared tolerance or a tenth of the wait.
func hostNow() -> Double { Double(DispatchTime.now().uptimeNanoseconds) / 1_000_000 }
#if CAPTURED_CLOCK
  final class WakeArm {
    let raw: OpaquePointer
    let due: Double
    init(_ raw: OpaquePointer, _ due: Double) {
      self.raw = raw
      self.due = due
    }
    deinit { exact_armed_deadline_release(raw) }
  }
  final class Wake {
    private(set) var timer: DispatchSourceTimer?
    private(set) var arm: WakeArm?
    #if CAPTURED_INPUT_ACCEPTANCE
      private(set) var installedHandler: (() -> Void)?
    #endif
    var armedAt: Double? { arm?.due }
    private(set) var wakes = 0
    var live = false
    func rearm(_ host: SessionView) {
      guard live, let session = host.session else { return cancel() }
      var at = 0.0
      var leeway = 0.0
      var raw: OpaquePointer?
      guard exact_session_deadline(session, hostNow(), &at, &leeway, &raw), let raw else {
        #if DEVELOPMENT
          if host.seeded("keeps-wake") { return }
        #endif
        return cancel()
      }
      let next = WakeArm(raw, at)
      if let arm, arm.due == at, exact_armed_deadline_same(arm.raw, next.raw) { return }
      cancel()
      let source = DispatchSource.makeTimerSource(queue: .main)
      let handler = { [weak self, weak host] in
        guard let self, let host else { return }
        #if CAPTURED_INPUT_ACCEPTANCE || CANVAS_ACCEPTANCE
          let canvasSeed = CommandLine.arguments.contains("--unscoped-canvas-wake")
          if canvasSeed || CommandLine.arguments.contains("--relabel-wake"), let current = self.arm,
            current !== next
          {
            self.fire(host, current, now: canvasSeed ? max(current.due, hostNow()) : current.due)
            return
          }
        #endif
        self.fire(host, next, now: hostNow())
      }
      source.setEventHandler(handler: handler)
      #if CAPTURED_INPUT_ACCEPTANCE
        installedHandler = handler
      #endif
      #if CANVAS_ACCEPTANCE
        host.canvasPixels.captureWake(handler)
      #endif
      arm = next
      timer = source
      source.schedule(
        deadline: DispatchTime(uptimeNanoseconds: UInt64((max(0, at) * 1_000_000).rounded(.up))),
        repeating: .never, leeway: .microseconds(Int(leeway * 1000)))
      source.resume()
    }
    func fire(_ host: SessionView, _ token: WakeArm, now: Double) {
      let current = arm === token
      #if CAPTURED_INPUT_ACCEPTANCE || CANVAS_ACCEPTANCE
        guard current || CommandLine.arguments.contains("--retired-wake-drains") else { return }
      #else
        guard current else { return }
      #endif
      guard let session = host.session else { return }
      if current { cancel() }
      var ran = false
      if !exact_session_wake(session, token.raw, now, &ran) {
        host.refuse(host.sessionError())
      }
      if ran {
        wakes += 1
        host.take()
      } else if current {
        rearm(host)
      }
    }
    func cancel() {
      timer?.cancel()
      timer = nil
      arm = nil
      #if CAPTURED_INPUT_ACCEPTANCE
        installedHandler = nil
      #endif
    }
    func dispose() {
      cancel()
      #if CANVAS_ACCEPTANCE
        if CommandLine.arguments.contains("--keep-canvas-clock-ownership") { return }
      #endif
      #if CANVAS
        live = false
      #endif
    }
  }
#else
  final class Wake {
    private(set) var timer: DispatchSourceTimer?
    private(set) var armedAt: Double?
    private(set) var wakes = 0
    /// Whether the session clock is the device's; the development host's seek clock never is.
    var live = false
    func rearm(_ host: SessionView) {
      guard live, let session = host.session else { return cancel() }
      var at = 0.0
      var leeway = 0.0
      guard exact_session_deadline(session, hostNow(), &at, &leeway) else {
        #if DEVELOPMENT
          if host.seeded("keeps-wake") { return }
        #endif
        return cancel()
      }
      guard at != armedAt else { return }
      cancel()
      let source = DispatchSource.makeTimerSource(queue: .main)
      let handler = { [weak self, weak host, weak source] in
        guard let self, let host else { return }
        #if CANVAS_ACCEPTANCE
          if CommandLine.arguments.contains("--unscoped-canvas-wake") {
            self.fire(host)
            return
          }
        #endif
        guard let source, self.timer === source, host.session == session else { return }
        self.fire(host)
      }
      source.setEventHandler(handler: handler)
      #if CANVAS_ACCEPTANCE
        host.canvasPixels.captureWake(handler)
      #endif
      timer = source
      armedAt = at
      source.schedule(
        deadline: DispatchTime(uptimeNanoseconds: UInt64(max(0, at) * 1_000_000)),
        repeating: .never,
        leeway: .microseconds(Int(leeway * 1000)))
      source.resume()
    }
    private func fire(_ host: SessionView) {
      guard let session = host.session else { return }
      cancel()
      wakes += 1
      if !exact_session_wake(session, hostNow()) { host.refuse(host.sessionError()) }
      host.take()
    }
    func cancel() {
      timer?.cancel()
      timer = nil
      armedAt = nil
    }
    func dispose() {
      #if CANVAS_ACCEPTANCE
        if CommandLine.arguments.contains("--keep-canvas-clock-ownership") { return cancel() }
      #endif
      cancel()
      live = false
    }
  }
#endif
