extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, let bar = NSApp.mainMenu else {
      fatalError("missing command window")
    }
    let standard = bar.items
    let app = standard.first!.submenu!
    let edit = standard.first { $0.submenu?.title == "Edit" }!.submenu!
    let windows = NSApp.windowsMenu!
    let builtIns = [app, edit, windows].map { $0.items }
    func contains(_ menu: NSMenu, _ title: String) -> Bool {
      menu.items.contains { $0.title == title }
    }
    func view(_ name: String) -> NSView? {
      guard let id = host.testIds.first(where: { $0.value == name })?.key else { return nil }
      return host.views[id]
    }
    func checkTitles(_ flagged: Bool) {
      let help = flagged ? nil : "Marquer comme lu : ⌘↩"
      guard let mark = view("mark"), mark.toolTip == help, mark.accessibilityHelp() == help,
        mark.accessibilityLabel() == "Mark read"
      else { fatalError("button lost its title or accessible name") }
      guard let command = edit.items.first(where: { $0.title == "Mark read" }),
        command.toolTip == help
      else { fatalError("wrong menu tooltip") }
      guard let details = view("details"), details.window === window,
        details.toolTip == (flagged ? "Hide details" : "Show details"),
        view("group")?.toolTip == (flagged ? nil : "Action group")
      else { fatalError("ordinary tooltips or their mounted children went stale") }
      guard let strip = view("scope")?.subviews.compactMap({ $0 as? NSSegmentedControl }).first,
        strip.toolTip(forSegment: 0) == nil,
        strip.toolTip(forSegment: 1) == (flagged ? nil : "Show flagged messages")
      else { fatalError("the segmented control lost the tab's title") }
    }
    func settings() -> [NSMenuItem] {
      app.items.filter { $0.keyEquivalent == "," && $0.keyEquivalentModifierMask == .command }
    }
    guard settings().isEmpty else { fatalError("inactive window owns Settings") }
    window.becomeKey()
    checkTitles(false)
    guard contains(app, "Mailboxes"), contains(edit, "Mark read"), contains(windows, "Next message")
    else {
      fatalError(
        "commands missed their standard menus: \(bar.items.map { $0.submenu?.title ?? "" })")
    }
    let menus = bar.items.compactMap(\.submenu)
    precondition(
      menus.dropFirst().map(\.title) == [
        "File", "Edit", "View", "Message", "Move To…", "Window", "Help",
      ])
    precondition(contains(menus[1], "Export") && contains(menus[7], "Commands"))
    let message = menus[4]
    precondition(
      message.items.map { $0.isSeparatorItem ? "-" : $0.title } == [
        "Flag", "Archive", "-", "Forward",
      ])
    precondition(message.items[0].state == .off && menus[5].items[0].state == .off)
    let archive = message.items[1]
    precondition(archive.keyEquivalent == "e" && archive.keyEquivalentModifierMask.isEmpty)
    precondition(archive.isEnabled)
    let mark = edit.items.first { $0.title == "Mark read" }!
    guard mark.keyEquivalent == "\r" && mark.keyEquivalentModifierMask == .command else {
      fatalError("wrong menu shortcut: \(mark.keyEquivalent)")
    }
    let next = windows.items.first { $0.title == "Next message" }!
    let down = String(UnicodeScalar(NSDownArrowFunctionKey)!)
    let f12 = String(UnicodeScalar(NSF12FunctionKey)!)
    guard next.keyEquivalent == down && next.keyEquivalentModifierMask == .option else {
      fatalError("wrong arrow shortcut: \(next.keyEquivalent)")
    }
    let handler = host.menuHostStorage as! MacMenuHost
    let functionKey = NSEvent.keyEvent(
      with: .keyDown, location: .zero, modifierFlags: .function, timestamp: 0,
      windowNumber: window.windowNumber, context: nil, characters: f12,
      charactersIgnoringModifiers: f12, isARepeat: false, keyCode: 111)!
    precondition(MacKeyChord.parse("Meta++") == MacKeyChord.parse("Meta+Plus"))
    precondition(MacKeyChord.parse("Meta+F36") == nil)
    func key(_ value: String, _ flags: NSEvent.ModifierFlags, _ code: UInt16) -> NSEvent {
      NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0,
        windowNumber: window.windowNumber, context: nil, characters: value,
        charactersIgnoringModifiers: value, isARepeat: false, keyCode: code)!
    }
    for (name, value) in [("/", "?"), ("=", "+"), ("1", "!"), ("-", "_"), ("ä", "Ä")] {
      let chord = MacKeyChord.parse("Meta+Shift+\(name)")!
      let event = key(value, [.command, .shift], 40)
      precondition(chord == MacKeyChord.from(event) && chord.key == value)
      precondition(chord != MacKeyChord.parse("Meta+\(name)"))
    }
    precondition(MacKeyChord.parse("Meta+Shift+F12") != MacKeyChord.parse("Meta+F12"))
    let selectAll = edit.items.first { $0.action == #selector(NSText.selectAll(_:)) }!
    guard selectAll.keyEquivalent.isEmpty, message.items.last?.keyEquivalent == "a" else {
      fatalError("Select All shadowed the app's shortcut outside the editor")
    }
    let editor = NSTextView(frame: NSRect(x: 0, y: 0, width: 120, height: 30))
    host.addSubview(editor)
    precondition(window.makeFirstResponder(editor))
    let letter = key("e", [], 14)
    guard !host.performKeyEquivalent(with: letter) else {
      fatalError("a menu command intercepted typing in the editor")
    }
    guard archive.keyEquivalent.isEmpty, handler.validateMenuItem(archive),
      message.items.last?.keyEquivalent == "", selectAll.keyEquivalent == "a",
      mark.keyEquivalent == "\r",
      !bar.performKeyEquivalent(with: letter)
    else {
      fatalError("main menu intercepted typing in the editor")
    }
    for (label, code) in [("a", UInt16(0)), ("c", 8), ("v", 9), ("x", 7)] {
      guard !handler.dispatchKeyEquivalent(key(label, .command, code)) else {
        fatalError("intercepted editor command ⌘\(label)")
      }
    }
    editor.removeFromSuperview()
    precondition(window.makeFirstResponder(host))
    guard archive.keyEquivalent == "e", message.items.last?.keyEquivalent == "a" else {
      fatalError("shortcuts did not return after leaving the text view")
    }
    let field = NSTextField(frame: editor.frame)
    host.addSubview(field)
    guard window.makeFirstResponder(field) else { fatalError("field refused focus") }
    guard window.firstResponder is NSTextView, archive.keyEquivalent.isEmpty,
      !bar.performKeyEquivalent(with: letter)
    else { fatalError("field editor lost typed characters to a menu command") }
    guard window.makeFirstResponder(host) else { fatalError("field retained focus") }
    field.removeFromSuperview()
    guard archive.keyEquivalent == "e", archive.keyEquivalentModifierMask.isEmpty else {
      fatalError("archive failed to reclaim its key after field editing")
    }
    precondition(NSApp.sendAction(mark.action!, to: mark.target, from: mark))
    precondition(host.snapshot!.order.contains { host.snapshot!.text($0) == "Flagged" })
    let view = bar.items.first { $0.submenu?.title == "View" }!.submenu!
    precondition(view.items.first { $0.title == "Show unread" }?.state == .on)
    checkTitles(true)
    let changed = bar.items.compactMap(\.submenu)
    guard changed[4].items[0].state == .on, changed[5].items[0].state == .on else {
      fatalError("pressed or selected menu state missing")
    }
    precondition(!changed[4].items[1].isEnabled && !handler.validateMenuItem(archive))
    precondition(handler.shortcutIndex[MacKeyChord.parse("e")!] == nil)
    precondition(handler.dispatchKeyEquivalent(functionKey))
    checkTitles(false)
    let reset = bar.items.compactMap(\.submenu)
    precondition(reset[4].items[0].state == .off && reset[5].items[0].state == .off)
    precondition(reset[4].items[1].isEnabled)
    precondition(handler.shortcutIndex[MacKeyChord.parse("e")!] != nil)
    precondition(host.snapshot!.order.contains { host.snapshot!.text($0) == "Unflagged" })
    precondition(host.performKeyEquivalent(with: letter))
    precondition(host.snapshot!.order.contains { host.snapshot!.text($0) == "Flagged" })
    precondition(handler.dispatchKeyEquivalent(functionKey))
    guard settings().count == 1, let configure = settings().first,
      configure.title == "Settings…", handler.validateMenuItem(configure)
    else { fatalError("missing the key window's Settings command") }
    precondition(NSApp.sendAction(configure.action!, to: configure.target, from: configure))
    app.update()
    guard settings().count == 1, settings().first?.title == "Preferences…",
      settings().first?.isEnabled == false, !handler.validateMenuItem(configure),
      handler.shortcutIndex[MacKeyChord.parse("Meta+,")!] == nil,
      host.snapshot!.order.contains(where: { host.snapshot!.text($0) == "Flagged" })
    else { fatalError("disabled authored preferences duplicated or lost") }
    precondition(NSApp.sendAction(configure.action!, to: configure.target, from: configure))
    guard host.snapshot!.order.contains(where: { host.snapshot!.text($0) == "Flagged" }) else {
      fatalError("a detached Settings item still acts")
    }
    precondition(handler.dispatchKeyEquivalent(functionKey))
    guard settings().count == 1, settings().first?.title == "Settings…",
      settings().first?.isEnabled == true, !handler.validateMenuItem(configure)
    else { fatalError("Settings failed to remount") }
    guard
      let forward = bar.items.first(where: { $0.submenu?.title == "File" })?.submenu?
        .items.first(where: { $0.title == "Export" }),
      let back = app.items.first(where: { $0.title == "Mailboxes" }),
      forward.keyEquivalent == "}", back.keyEquivalent == "{",
      forward.keyEquivalentModifierMask == .command, back.keyEquivalentModifierMask == .command
    else { fatalError("split navigation lost AppKit's shifted bracket equivalents") }
    let shifted: NSEvent.ModifierFlags = [.command, .shift]
    guard !bar.performKeyEquivalent(with: key("k", .command, 40)),
      !bar.performKeyEquivalent(with: key("]", .command, 30)),
      bar.performKeyEquivalent(with: key("K", shifted, 40))
    else { fatalError("AppKit conflated shifted and plain menu equivalents") }
    checkTitles(true)
    precondition(bar.performKeyEquivalent(with: key("{", shifted, 33)))
    checkTitles(false)
    precondition(host.performKeyEquivalent(with: key("}", shifted, 30)))
    checkTitles(true)
    precondition(host.performKeyEquivalent(with: key("{", shifted, 33)))
    checkTitles(false)
    precondition(!handler.dispatchKeyEquivalent(key("]", .command, 30)))
    precondition(!handler.dispatchKeyEquivalent(key("k", .command, 40)))
    precondition(handler.dispatchKeyEquivalent(key("K", shifted, 40)))
    checkTitles(true)
    precondition(handler.dispatchKeyEquivalent(key("a", .command, 0)))
    checkTitles(false)
    window.resignKey()
    precondition(selectAll.keyEquivalent == "a")
    precondition(settings().isEmpty)
    precondition(bar.items.elementsEqual(standard, by: ===))
    for (menu, original) in zip([app, edit, windows], builtIns) {
      precondition(menu.items.elementsEqual(original, by: ===))
    }
  }
}
