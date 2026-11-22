import UIKit
// The session clock's one wake (LLP 1172.005 E1). After each turn the engine says its next
// deadline; one DispatchSourceTimer is armed for it, or none when nothing is due. A wake posts
// the clock's reading through the session's queue. No polling and no display link: an idle
// app holds no timer. The leeway is the timers' declared tolerance or a tenth of the wait,
// the tolerance Apple's energy guidance asks of a timer, so the system can coalesce wakes.
func hostNow() -> Double { Double(DispatchTime.now().uptimeNanoseconds) / 1_000_000 }
#if CAPTURED_CLOCK
final class WakeArm {
    let raw: OpaquePointer
    let due: Double
    init(_ raw: OpaquePointer, _ due: Double) { self.raw = raw; self.due = due }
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
        var at = 0.0, leeway = 0.0, raw: OpaquePointer?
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
#if CAPTURED_INPUT_ACCEPTANCE
            if CommandLine.arguments.contains("--relabel-wake"), let current = self.arm, current !== next {
                self.fire(host, current, now: current.due)
                return
            }
#endif
            self.fire(host, next, now: hostNow())
        }
        source.setEventHandler(handler: handler)
#if CAPTURED_INPUT_ACCEPTANCE
        installedHandler = handler
#endif
        arm = next
        timer = source
        source.schedule(deadline: DispatchTime(uptimeNanoseconds: UInt64((max(0, at) * 1_000_000).rounded(.up))),
                        repeating: .never, leeway: .microseconds(Int(leeway * 1000)))
        source.resume()
    }

    func fire(_ host: SessionView, _ token: WakeArm, now: Double) {
        let current = arm === token
#if CAPTURED_INPUT_ACCEPTANCE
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
        timer?.cancel(); timer = nil; arm = nil
#if CAPTURED_INPUT_ACCEPTANCE
        installedHandler = nil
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
        var at = 0.0, leeway = 0.0
        guard exact_session_deadline(session, hostNow(), &at, &leeway) else {
#if DEVELOPMENT
            if host.seeded("keeps-wake") { return }
#endif
            return cancel()
        }
        guard at != armedAt else { return }
        let source = timer ?? DispatchSource.makeTimerSource(queue: .main)
        if timer == nil {
            source.setEventHandler { [weak self, weak host] in if let host = host { self?.fire(host) } }
            source.resume(); timer = source
        }
        armedAt = at
        source.schedule(deadline: DispatchTime(uptimeNanoseconds: UInt64(max(0, at) * 1_000_000)), repeating: .never,
                        leeway: .microseconds(Int(leeway * 1000)))
    }
    func fire(_ host: SessionView) {
        wakes += 1; armedAt = nil
        guard let session = host.session else { return }
        if !exact_session_wake(session, hostNow()) { host.refuse(host.sessionError()) }
        host.take()
    }
    func cancel() { timer?.cancel(); timer = nil; armedAt = nil }
}
#endif
