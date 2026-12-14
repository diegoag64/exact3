extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker
    else { fatalError("missing window or wrong owner") }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func text(_ name: String) -> String { find(name).flatMap { host.snapshot?.text($0) } ?? "" }
    func until(_ label: String, timeout: TimeInterval = 4, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(timeout)
      while !ready() {
        if Date() > deadline {
          fatalError(
            "waiting for \(label), received \(text("log")) / \(text("editor-log")) / \(text("query")) / \(text("command")) / \(text("capture-log")), responder \(String(describing: window.firstResponder))"
          )
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    func press(_ name: String, _ state: String, _ value: String) {
      guard let id = find(name), host.performAccessiblePress(id) else { fatalError(name) }
      until(value) { text(state) == value }
    }
    var expected = ""
    func send(_ owner: String, focus: String? = nil) {
      let target = focus.flatMap { find($0) }.flatMap { host.views[$0] }
      guard focus == nil || target != nil, window.makeFirstResponder(target ?? host)
      else { fatalError("cannot focus \(focus ?? "window")") }
      host.keyDown(
        with: NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, characters: "j", charactersIgnoringModifiers: "j", isARepeat: false,
          keyCode: 38)!)
      expected += owner
      until(expected) { text("log").count == expected.count }
    }
    if expectsWorker {
      if !window.isKeyWindow { window.becomeKey() }
      precondition(host.snapshot == nil, "expected the worker to still be opening")
      type("p", 35)
      window.resignKey()
      window.becomeKey()
      type("j", 38)
      type("k", 40)
      type("u", 32, .command)
      type("j", 38)
      expected = "IKP"
      until("input before the first scene", timeout: 20) { text("log") == expected }
      press("show", "palette", "Open")
    }
    until("panes") { find("own") != nil }
    guard let panel = find("panel"), host.views[panel] == nil else {
      fatalError("expected a layout-only key listener")
    }
    if !window.isKeyWindow { window.becomeKey() }
    guard let title = host.views[find("title")!] as? SceneTextField, title.currentEditor() == nil
    else { fatalError("launch focused a field without autofocus") }
    guard window.firstResponder === host else {
      fatalError("missing root responder at launch \(String(describing: window.firstResponder))")
    }
    type("j", 38)
    // AppKit can wait for its text input service on the first background responder change.
    expected += "I"
    until("launch list key", timeout: 15) { text("log") == expected }
    send("S", focus: "search")
    send("B", focus: "own")
    send("I")
    press("flip", "order", "Restore")
    send("S")
    send("I", focus: "inbox")
    func checkElements(_ exposed: Bool) {
      let elements = host.accessibilityChildren() ?? []
      for name in [
        "details", "caption", "decoration", "detail-field", "mark", "flag", "size", "notes",
      ] {
        guard let id = find(name), let view = host.views[id], let snapshot = host.snapshot,
          !view.isHiddenOrHasHiddenAncestor, !snapshot.inert(id)
        else { fatalError("expected a visible, active view for \(name)") }
        let expected = exposed && name != "decoration"
        guard snapshot.isAccessibilityHidden(id) == !expected else {
          fatalError("wrong accessibility ancestry for \(name), exposed \(exposed)")
        }
        let target = macFocusTargetView(view)
        let control = target as? NSControl
        precondition(control?.isEnabled != false)
        let cell = control?.cell
        let found = elements.contains {
          let child = $0 as AnyObject
          return child === target || child === cell || child === view
        }
        if !expected {
          precondition(view.accessibilityChildren()?.isEmpty != false, "exposed child of \(name)")
        }
        guard found == expected else {
          fatalError("stale accessibility for \(name), exposed \(exposed)")
        }
      }
    }
    checkElements(true)
    press("pause", "enabled", "Resume")
    checkElements(false)
    send("I")
    press("pause", "enabled", "Pause")
    checkElements(true)
    send("S")
    press("show", "palette", "Close")
    send("P")
    press("show", "palette", "Open")
    send("S")
    press("flip", "order", "Swap")
    send("I")
    guard text("log") == expected else {
      fatalError("expected key owners \(expected), got \(text("log"))")
    }
    if !window.isKeyWindow { window.becomeKey() }
    precondition(window.makeFirstResponder(host))
    func type(_ value: String, _ code: UInt16, _ flags: NSEvent.ModifierFlags = []) {
      window.sendEvent(
        NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: flags,
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, characters: value, charactersIgnoringModifiers: value, isARepeat: false,
          keyCode: code)!)
    }
    // These events can all be waiting in the same AppKit run-loop turn.
    type("j", 38)
    type("/", 44)
    type("i", 34)
    type("n", 45)
    until("slash followed by immediate typing") {
      text("query") == "in" && text("log") == expected + "I"
    }
    guard text("editor-log") == "KeyIKeyN" else {
      fatalError("field missed typing: \(text("editor-log"))")
    }
    // A fast user can already be composing when the window reaches its first idle editor pass.
    guard let editor = window.firstResponder as? NSTextView else { fatalError("missing editor") }
    editor.setMarkedText(
      "あ", selectedRange: NSRange(location: 1, length: 0),
      replacementRange: NSRange(location: 2, length: 0))
    let marked = editor.markedRange()
    let selection = editor.selectedRange()
    RunLoop.main.run(until: Date().addingTimeInterval(0.15))
    guard window.firstResponder === editor, editor.hasMarkedText(), editor.markedRange() == marked,
      editor.selectedRange() == selection, editor.string == "inあ", text("query") == "in"
    else { fatalError("idle preparation disturbed the active composition") }
    type("\u{f701}", 125)
    until("composing key") { text("editor-log") == "KeyIKeyNM" }
    editor.insertText(
      "愛", replacementRange: NSRange(location: 2, length: editor.string.utf16.count - 2))
    until("committed selection") { text("query") == "in愛" }
    type("\u{f701}", 125)
    until("field arrow") { text("editor-log") == "KeyIKeyNMArrowDown" }
    type("\u{1b}", 53)
    type("j", 38)
    until("immediate list key after Escape") {
      text("editor-log") == "KeyIKeyNMArrowDownEscape" && text("log") == expected + "II"
    }
    guard window.firstResponder === host, text("query") == "in愛" else {
      fatalError("Escape must return focus without reverting the search")
    }
    guard let field = find("query-field").flatMap({ host.views[$0] }),
      window.makeFirstResponder(field)
    else {
      fatalError("cannot refocus search")
    }
    type("\u{f700}", 126)
    type("j", 38)
    until("immediate list key after removing search") {
      find("query-field") == nil && text("log") == expected + "III"
    }
    type("p", 35)
    type("j", 38)
    type("\u{f701}", 125)
    until("palette text and arrow") {
      text("command") == "j" && text("capture-log") == "OKeyJOArrowDown"
    }
    guard let second = find("secondary-field").flatMap({ host.views[$0] }),
      window.makeFirstResponder(second), host.activeFocusedMacNodeId() == find("secondary-field")
    else { fatalError("missing second field") }
    type("k", 40)
    until("capture before target") {
      text("capture-log") == "OKeyJOArrowDownOKeyKT" && text("secondary") == "k"
    }
    type("\u{1b}", 53)
    type("j", 38)
    until("list after palette dismissal") {
      find("capture-panel") == nil && text("log") == expected + "IIII" && text("command") == "j"
    }
    guard text("ran").isEmpty, text("capture-log") == "OKeyJOArrowDownOKeyKTOEscape" else {
      fatalError("dismissal delivered to a removed field: \(text("capture-log"))")
    }
    type("p", 35)
    type("a", 0)
    type("b", 11)
    type("\r", 36)
    type("j", 38)
    until("Return uses the last edit and restores list keys") {
      text("ran") == "ab" && text("log") == expected + "IIIII" && find("command-field") == nil
    }
    print("Checked key owners \(expected), worker=\(macCoreOffMain)")
  }
}
