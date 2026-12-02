// Included in the fixture's copy of OriginStartup.swift so the probe sees the
// same attempt, lock and queue as the product. No launch argument enables it there.
private final class OriginDispatchProbe: Sendable {
  private let counts = OSAllocatedUnfairLock(
    initialState: (reports: 0, completed: 0, enqueued: 0, pending: 0, maximum: 0))
  private let finished = DispatchSemaphore(value: 0)

  func report() -> Int {
    counts.withLock {
      $0.reports += 1
      return $0.reports
    }
  }

  func completed() {
    counts.withLock { $0.completed += 1 }
    finished.signal()
  }

  func awaitSecondReport() -> Bool {
    let deadline = DispatchTime.now() + .seconds(1)
    while counts.withLock({ $0.completed }) < 2 {
      if finished.wait(timeout: deadline) == .timedOut { return false }
    }
    return true
  }

  func queuedCount() -> Int { counts.withLock { $0.enqueued } }

  func enqueue() {
    counts.withLock {
      $0.enqueued += 1
      $0.pending += 1
      $0.maximum = max($0.maximum, $0.pending)
    }
  }

  func dequeue() { counts.withLock { $0.pending -= 1 } }

  func read() -> [String: Any] {
    counts.withLock {
      [
        "swiftReports": $0.reports, "drains": $0.enqueued, "maxQueued": $0.maximum,
        "pendingDrains": $0.pending,
      ]
    }
  }
}

extension OriginStartup {
  fileprivate func probeReading() -> [String: Any] {
    var store = lastStore
    if let raw = mounted?.session {
      exact_origin_probe_live(raw, &store)
    } else if let start {
      exact_origin_probe_attempt(start, &store)
    }
    var reading = wake.probe.read()
    reading["notifications"] = store.notifications
    reading["writerReports"] = store.settled
    reading["mainStore"] = store.main
    reading["writerStore"] = store.writer
    reading["epoch"] = store.epoch
    reading["strictCommits"] = store.strict
    reading["head"] = store.head
    reading["waitingEdits"] = store.waiting
    reading["blockedEdit"] = store.blocked_edit
    reading["heldReads"] = store.held_reads
    reading["certifications"] = store.certifications
    reading["storeOpen"] = Double(store.opened_ns) / 1_000_000
    reading["certificationBlocked"] = store.blocked != 0
    reading["busyTimers"] = busyTimerFirings
    reading["extraDrain"] = extraDrain
    reading["deadlines"] = deadlineFirings
    reading["stalePumps"] = stalePumps
    reading["attempts"] = starts
    reading["retired"] = attempt < 0 && mounted == nil && start == nil
    return reading
  }

  fileprivate func probeControl(_ control: OriginProbeControl) {
    switch control {
    case .release:
      if let start { exact_origin_probe_hold_open(start, false) }
    case .wake:
      wake.signal(attempt)
    case .holdEdit, .releaseEdit:
      if let raw = mounted?.session { exact_origin_probe_hold_edit(raw, control == .holdEdit) }
    }
  }

  fileprivate func probeWake(_ token: Int) {
    let coalescing = CommandLine.arguments.contains("--origin-coalescing") && extraDrain == nil
    let before = wake.probe.queuedCount()
    woke(token)
    guard coalescing, let start else { return }
    exact_origin_probe_hold_open(start, false)
    guard wake.probe.awaitSecondReport() else {
      extraDrain = -1
      return
    }
    extraDrain = wake.probe.queuedCount() - before
  }

  fileprivate func probeTeardown(_ write: @escaping () -> Void) {
    guard let scene = window?.windowScene else { return }
    let kept = mounted?.session.flatMap { exact_origin_probe_keep($0) }
    let token = attempt
    DispatchQueue.main.async {
      self.pump(token)
      if let kept { exact_origin_probe_finish(kept, &self.lastStore) }
      write()
    }
    sceneDidDisconnect(scene)
  }
}

@MainActor
func originProbeReading(_ startup: OriginStartup) -> [String: Any] { startup.probeReading() }

@MainActor
func originProbeTeardown(_ startup: OriginStartup, _ write: @escaping () -> Void) {
  startup.probeTeardown(write)
}

@MainActor
func originProbeControl(_ startup: OriginStartup, _ control: OriginProbeControl) {
  startup.probeControl(control)
}
