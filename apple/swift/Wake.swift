import UIKit
// The session clock's one wake (LLP 1172.005 E1). After each turn the engine says its next
// deadline; one DispatchSourceTimer is armed for it, or none when nothing is due. A wake posts
// the clock's reading through the session's queue. No polling and no display link: an idle
// app holds no timer. The leeway is the timers' declared tolerance or a tenth of the wait,
// the tolerance Apple's energy guidance asks of a timer, so the system can coalesce wakes.
func hostNow() -> Double { Double(DispatchTime.now().uptimeNanoseconds) / 1_000_000 }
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
