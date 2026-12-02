import UIKit

enum OriginProbeControl {
  case release
  case wake
  case holdEdit
  case releaseEdit
}

// The app's ordinary applier is the source of the mounted UIKit state. Display-link
// timestamps distinguish frames, but aren't compositor traces.
@MainActor
private final class OriginReading: NSObject {
  static func key() -> UnsafeRawPointer {
    UnsafeRawPointer(bitPattern: UInt(bitPattern: ObjectIdentifier(self)))!
  }
  weak var startup: OriginStartup?
  let output: URL
  let args = CommandLine.arguments
  let birth = exact_process_start()
  var observesEdits: Bool { args.contains("--origin-edit") }
  var sequentialEdits: Bool {
    args.contains("--origin-hold-first-add") || args.contains("--origin-covering-read")
  }
  var reading: [String: Any] = [:]
  var link: CADisplayLink?
  struct Committed {
    let time: CFTimeInterval
    let revision: UInt64
    let labels: [String]
    let width: Float?
  }
  var commits: [Committed] = []
  var commitObserver: CFRunLoopObserver?
  var remainingFrames = 3
  var waitingFrames = 0
  var retrySamples: [Int] = []
  var finishingRefusal = false
  var editHistory: [[String: Any]] = []
  var editButtons: Set<ObjectIdentifier> = []
  weak var editDraft: UITextField?
  weak var editScroller: UIScrollView?
  var lastScroll: CGFloat = 0
  var editWriteQueued = false
  var firstAddHeld = false
  var firstAddReleased = false
  var lastAddReports: UInt64?
  var saveRecorded = false
  var doneRecorded = false
  var backgroundNotice: NSObjectProtocol?

  init(_ startup: OriginStartup, _ name: String) {
    self.startup = startup
    output = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
      .appendingPathComponent(name)
    super.init()
    record("connected")
    if args.contains("--origin-waiting") { observeFrames() }
    if args.contains("--origin-background-ack") || args.contains("--origin-background-abort")
      || args.contains("--origin-covering-read")
    {
      // https://developer.apple.com/documentation/uikit/uiapplication/didenterbackgroundnotification
      backgroundNotice = NotificationCenter.default.addObserver(
        forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main
      ) { [weak self] _ in
        MainActor.assumeIsolated {
          guard let self, let app = self.startup?.mounted,
            let revision = app.snapshot?.header.revision
          else { return }
          self.recordEdit("background", time: CACurrentMediaTime(), revision: revision)
          originProbeBackground(app)
        }
      }
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + 5) { [weak self] in self?.write() }
  }

  deinit {
    if let backgroundNotice { NotificationCenter.default.removeObserver(backgroundNotice) }
  }

  func record(_ event: String) {
    if event == "pumped" {
      if observesEdits, let revision = startup?.mounted?.snapshot?.header.revision {
        recordEdit("outcome", time: CACurrentMediaTime(), revision: revision)
      }
      return
    }
    reading[event] = (Date().timeIntervalSince1970 - birth) * 1000
    if event == "ready" {
      reading["readySignals"] = (reading["readySignals"] as? Int ?? 0) + 1
      reading["viewsAtReady"] = startup?.view.subviews.count ?? 0
      if let startup, let certified = originProbeReading(startup)["certifications"] as? UInt64,
        certified == 0
      {
        reading["readyBeforeCertification"] = true
      }
    }
    if event == "refused" { refused() }
    if event == "mounted", (startup?.mounted?.snapshot?.header.revision ?? 0) > 0 {
      let observer = CFRunLoopObserverCreateWithHandler(
        nil, CFRunLoopActivity.beforeWaiting.rawValue, true, CFIndex.max
      ) { [weak self] _, _ in self?.commit() }
      commitObserver = observer
      CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
      if link == nil { observeFrames() }
    }
  }

  func refused() {
    guard let startup else { return }
    func descendants(_ view: UIView) -> [UIView] { [view] + view.subviews.flatMap(descendants) }
    let visible = descendants(startup.view).filter { !$0.isHidden && $0.window != nil }
    reading["refusal"] = visible.compactMap { ($0 as? UILabel)?.text }.first
    let button = visible.compactMap { $0 as? UIButton }.first {
      $0.currentTitle == "Retry" && $0.isEnabled && $0.isUserInteractionEnabled
    }
    var handlers = 0
    button?.enumerateEventHandlers { action, _, events, _ in
      if action != nil && events.contains(.touchUpInside) { handlers += 1 }
    }
    retrySamples.append(handlers)
    reading["retryActions"] = retrySamples
    reading["refusalCount"] = retrySamples.count
    let busyWake = args.contains("--origin-busy-wake")
    if busyWake && retrySamples.count == 1 {
      originProbeControl(startup, .wake)
    }
    let userRetry =
      (args.contains("--origin-later") && retrySamples.count == 1)
      || (busyWake && retrySamples.count == 2)
    if userRetry, let button {
      DispatchQueue.main.async { button.sendActions(for: .touchUpInside) }
    }
    let waitFor =
      busyWake ? 3 : (args.contains("--origin-busy") || args.contains("--origin-later") ? 2 : 1)
    if retrySamples.count >= waitFor && !finishingRefusal {
      finishingRefusal = true
      DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(340)) { [weak self] in
        self?.write()
      }
    }
  }

  func observeFrames() {
    let link = CADisplayLink(target: self, selector: #selector(frame(_:)))
    self.link = link
    link.add(to: .main, forMode: .common)
  }

  func waiting(_ startup: OriginStartup) {
    guard waitingFrames < 2, originProbeReading(startup)["certificationBlocked"] as? Bool == true,
      let window = startup.window, window.isKeyWindow
    else { return }
    let previous = reading["waitingSubviews"] as? Int ?? 0
    reading["waitingSubviews"] = max(previous, startup.view.subviews.count)
    reading["waitingBackground"] = startup.view.backgroundColor == .systemBackground
    waitingFrames += 1
    reading["waitingFrames"] = waitingFrames
    guard waitingFrames == 2 else { return }
    let area = startup.view.safeAreaLayoutGuide
    reading["beforeWidth"] = area.layoutFrame.width
    var frame = window.frame
    frame.size.width -= 80
    window.frame = frame
    window.layoutIfNeeded()
    if area.layoutFrame.width == reading["beforeWidth"] as? CGFloat {
      startup.view.frame.size.width -= 80
    }
    startup.view.layoutIfNeeded()
    reading["resizedWidth"] = area.layoutFrame.width
    originProbeControl(startup, .release)
  }

  func commit() {
    guard let app = startup?.mounted, let snapshot = app.snapshot else { return }
    if observesEdits { observeTouchUp(app) }
    guard commits.last?.revision != snapshot.header.revision else { return }
    let labels = liveLabels(app)
    let root = snapshot.all.first { snapshot.parent($0) < 0 }
    commits.append(
      Committed(
        time: CACurrentMediaTime(), revision: snapshot.header.revision, labels: labels,
        width: root.flatMap { snapshot.node($0)?.width }))
  }

  private func liveLabels(_ app: SessionView) -> [String] {
    app.views.values.compactMap { view -> String? in
      guard view.window != nil, !view.isHidden else { return nil }
      return (view as? UILabel)?.text
    }.sorted()
  }

  func applied(_ app: SessionView, _ revision: UInt64) {
    guard observesEdits else { return }
    recordEdit("applied", time: CACurrentMediaTime(), revision: revision, labels: liveLabels(app))
  }

  @available(iOS 17.0, *)
  func automationIDs(_ app: SessionView) -> [String] {
    var visited = Set<ObjectIdentifier>()
    var identifiers = Set<String>()
    func visit(_ object: NSObject) {
      guard visited.insert(ObjectIdentifier(object)).inserted else { return }
      if let view = object as? UIView, view.window == nil || view.isHidden { return }
      let name =
        (object as? UIView)?.accessibilityIdentifier
        ?? (object as? UIAccessibilityElement)?.accessibilityIdentifier
      if let name { identifiers.insert(name) }
      if let children = object.automationElements, !children.isEmpty {
        children.compactMap { $0 as? NSObject }.forEach(visit)
      } else if let view = object as? UIView {
        view.subviews.forEach(visit)
      }
    }
    visit(app)
    return identifiers.sorted()
  }

  @objc func frame(_ link: CADisplayLink) {
    guard let startup else { return link.invalidate() }
    guard let app = startup.mounted else {
      if args.contains("--origin-waiting") { waiting(startup) }
      return
    }
    guard let shown = commits.lastIndex(where: { $0.time <= link.timestamp }) else { return }
    commits.removeFirst(shown)
    let frame = commits[0]
    let ms = (link.timestamp + Date().timeIntervalSince1970 - CACurrentMediaTime() - birth) * 1000
    if reading["firstFrame"] == nil {
      reading["firstFrame"] = ms
      reading["firstRevision"] = frame.revision
      reading["firstLabels"] = frame.labels
      reading["firstWidth"] = frame.width
    }
    reading["labels"] = frame.labels
    if frame.labels.contains("note 0") && reading["rows"] == nil {
      reading["rows"] = ms
      reading["rowRevision"] = frame.revision
    }
    if observesEdits {
      recordEdit("frame", time: link.timestamp, revision: frame.revision, labels: frame.labels)
      editCheckpoint(app, frame)
      if let scroll = editScroller, scroll.contentOffset.y != lastScroll {
        lastScroll = scroll.contentOffset.y
        recordEdit("scroll", time: link.timestamp, revision: frame.revision, offset: lastScroll)
      }
      return
    }
    if #available(iOS 17.0, *) {
      reading["identifiers"] = automationIDs(app)
    }
    #if TEST_IDENTIFIERS
      reading["certifiedIdentifiers"] = app.testIdentifiers.names.values.map(\.value).sorted()
    #endif
    if !args.contains("--origin-rows") || reading["rows"] != nil { remainingFrames -= 1 }
    if remainingFrames == 0 {
      if args.contains("--origin-teardown") {
        self.link?.invalidate()
        self.link = nil
        originProbeTeardown(startup) { self.write() }
      } else {
        write()
      }
    }
  }

  private func editCheckpoint(_ app: SessionView, _ frame: Committed) {
    guard let startup else { return }
    if firstAddHeld && !firstAddReleased,
      FileManager.default.fileExists(atPath: output.appendingPathExtension("release").path)
    {
      firstAddReleased = true
      originProbeControl(startup, .releaseEdit)
    }
    #if TEST_IDENTIFIERS
      let background = args.contains("--origin-background-ack")
      guard sequentialEdits || background else { return }
      let sample = originProbeReading(startup)
      let button = { (name: String) in
        app.testIdentifiers.names.first(where: { $0.value.value == name })
          .flatMap { app.views[$0.key] as? UIButton }
      }
      let head = sample["head"] as? UInt64 ?? 0
      let waiting = sample["waitingEdits"] as? UInt64 ?? 0
      if sequentialEdits, let add = button("add") {
        let held = sample["heldReads"] as? UInt64 ?? 0
        let reports = sample["writerReports"] as? UInt64 ?? 0
        let covered = lastAddReports.map { reports >= $0 + 2 } ?? false
        add.accessibilityValue = "\(head)/\(waiting)/\(held)/\(covered ? "covered" : "uncovered")"
      }
      guard background, head == 2, waiting == 0 else { return }
      if !saveRecorded, frame.labels.contains("ack"), !frame.labels.contains("Saving…"),
        let save = button("save")
      {
        recordEdit("save-frame", time: frame.time, revision: frame.revision, labels: frame.labels)
        reading["edits"] = editHistory
        saveRecorded = write()
        if saveRecorded { save.accessibilityValue = "save recorded" }
      }
      if saveRecorded, !doneRecorded, frame.labels.contains("Add note"), let add = button("add") {
        recordEdit("done-frame", time: frame.time, revision: frame.revision, labels: frame.labels)
        reading["edits"] = editHistory
        doneRecorded = write()
        if doneRecorded { add.accessibilityValue = "done recorded" }
      }
    #endif
  }

  private func observeTouchUp(_ app: SessionView) {
    #if TEST_IDENTIFIERS
      for (id, name) in app.testIdentifiers.names {
        if name.value == "notes", let list = app.views[id] as? UIScrollView {
          editScroller = list
        }
        if name.value == "draft", let draft = app.views[id] as? UITextField, editDraft !== draft {
          editDraft = draft
          originProbeDraft(app, draft)
        }
        guard ["add", "save", "done"].contains(name.value) else { continue }
        guard let button = app.views[id] as? UIButton,
          editButtons.insert(ObjectIdentifier(button)).inserted
        else { continue }
        // https://developer.apple.com/documentation/uikit/uicontrol/addaction(_:for:)
        button.addAction(
          UIAction { [weak self, weak app] _ in
            guard let self, let app, let revision = app.snapshot?.header.revision else { return }
            let time = CACurrentMediaTime()
            if name.value == "add", self.sequentialEdits, let startup = self.startup {
              self.lastAddReports = originProbeReading(startup)["writerReports"] as? UInt64
              if self.args.contains("--origin-hold-first-add"), !self.firstAddHeld {
                self.firstAddHeld = true
                originProbeControl(startup, .holdEdit)
              }
            }
            originProbeTouch(app, name.value)
            self.recordEdit(name.value, time: time, revision: revision)
          }, for: .touchUpInside)
      }
    #endif
  }

  private func recordEdit(
    _ kind: String, time: CFTimeInterval, revision: UInt64, labels: [String]? = nil,
    offset: CGFloat? = nil
  ) {
    guard let startup else { return }
    var sample = originProbeReading(startup)
    let counters = [
      "head", "waitingEdits", "strictCommits", "writerReports", "mainStore", "blockedEdit",
    ]
    .map { sample[$0] as? UInt64 ?? 0 }
    let signature = [kind == "frame" ? revision : 0] + counters
    let first = kind == "frame" ? "editFrame" : "editOutcome"
    if kind == "frame" || kind == "outcome" {
      guard reading[first] as? [UInt64] != signature else { return }
      reading[first] = signature
    }
    sample["time"] = time * 1000
    sample["event"] = kind
    sample["revision"] = revision
    sample["labels"] = labels
    sample["offset"] = offset
    editHistory.append(sample)
    if kind == "background" {
      reading["edits"] = editHistory
      write()
      return
    }
    guard !editWriteQueued else { return }
    editWriteQueued = true
    DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(80)) { [weak self] in
      guard let self else { return }
      self.editWriteQueued = false
      self.reading["edits"] = self.editHistory
      self.write()
    }
  }

  @discardableResult
  func write() -> Bool {
    if let startup {
      reading.merge(originProbeReading(startup)) { _, new in new }
      if let app = startup.mounted {
        reading["revision"] = app.snapshot?.header.revision ?? 0
      }
    }
    do {
      let bytes = try JSONSerialization.data(withJSONObject: reading, options: [.sortedKeys])
      try bytes.write(to: output, options: .atomic)
    } catch {
      NSLog("Origin observation refused: %@", error.localizedDescription)
      return false
    }
    guard !observesEdits else { return true }
    link?.invalidate()
    link = nil
    if let commitObserver { CFRunLoopObserverInvalidate(commitObserver) }
    commitObserver = nil
    return true
  }
}

@MainActor
func originEditApplied(_ app: SessionView, _ revision: UInt64) {
  guard let startup = app.window?.rootViewController as? OriginStartup,
    let reading = objc_getAssociatedObject(startup, OriginReading.key()) as? OriginReading
  else { return }
  reading.applied(app, revision)
}

@MainActor
func originStartupWitness(_ startup: OriginStartup, _ event: String) {
  guard let name = argument("--tree"), !name.contains("/") else { return }
  if event == "connected" {
    let reading = OriginReading(startup, name)
    objc_setAssociatedObject(
      startup, OriginReading.key(), reading, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  } else {
    let reading = objc_getAssociatedObject(startup, OriginReading.key()) as? OriginReading
    reading?.record(event)
  }
}
