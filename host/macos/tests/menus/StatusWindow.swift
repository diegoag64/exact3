extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, let scene = host.snapshot,
      let menus = host.menuHostStorage as? MacMenuHost
    else { fatalError("missing status app") }
    func find(_ name: String) -> UInt32 {
      guard let id = host.testIds.first(where: { $0.value == name })?.key else { fatalError(name) }
      return id
    }
    let pin = find("pin")
    let tray = find("tray")
    let invocation: ExactSceneInvocation? = scene.row(tray, .invocation)
    guard invocation?.target == find("tools") else { fatalError("missing status menu target") }
    guard menus.commands.values.compactMap(\.item).map(\.nodeId) == [pin, tray] else {
      fatalError("lost status buttons \(menus.commands.values)")
    }
    guard let status = menus.statusStorage as? MacStatusItems,
      let pinItem = status.items[pin], let direct = pinItem.button,
      let tools = status.items[tray], let symbol = tools.button
    else { fatalError("no native buttons") }
    func press(_ name: String) {
      guard host.performAccessiblePress(find(name)) else { fatalError("press \(name)") }
    }
    func send(_ row: NSMenuItem) {
      guard let action = row.action, let target = row.target,
        NSApp.sendAction(action, to: target, from: row)
      else { fatalError("no menu action") }
    }
    guard direct.title == "Pin", direct.toolTip == "Toggle pin", pinItem.menu == nil,
      symbol.image?.isTemplate == true, symbol.title.isEmpty, symbol.toolTip == "Tools",
      host.views[pin]?.isHidden == true, host.views[tray]?.isHidden == true
    else {
      fatalError(
        "presentation \(direct.title) \(direct.toolTip ?? "-") \(symbol.title) \(symbol.toolTip ?? "-") \(String(describing: symbol.image))"
      )
    }
    guard let initial = tools.menu,
      initial.items.map(\.title) == ["Mute", "", "Pin message", "Show window"],
      initial.items[1].isSeparatorItem, initial.items[0].state == .off, initial.items[2].isEnabled
    else {
      fatalError(
        "status menu \(String(describing:tools.menu?.items)) rows \(collectAppContextMenuItems(scene,find("tools")))"
      )
    }
    window.performClose(nil)
    guard !applicationShouldTerminateAfterLastWindowClosed(NSApp), !host.retired, !window.isVisible,
      let action = direct.action, let target = direct.target,
      NSApp.sendAction(action, to: target, from: direct),
      status.items[pin] === pinItem, direct.title == "Pinned"
    else { fatalError("direct press while closed \(direct.title)") }
    guard let menu = tools.menu else { fatalError("lost menu") }
    send(menu.items[0])
    guard let updated = tools.menu, updated.items[0].title == "Resume",
      updated.items[0].state == .on, !updated.items[2].isEnabled
    else { fatalError("menu after mute \(String(describing:tools.menu?.items))") }
    send(menu.items[0])
    send(updated.items[2])
    guard direct.title == "Pinned", tools.menu === updated else {
      fatalError("stale or disabled row")
    }
    guard NSApp.delegate?.applicationShouldHandleReopen?(NSApp, hasVisibleWindows: false) == false,
      sessionView === host, status.items[tray] === tools
    else { fatalError("lost status items on reopen") }
    press("hide")
    guard keptWindow.active, let show = tools.menu?.items.last else {
      fatalError("placed item did not keep the window")
    }
    send(show)
    guard !keptWindow.active, sessionView === host, !host.retired,
      NSApp.delegate?.applicationShouldHandleReopen?(NSApp, hasVisibleWindows: false) == true
    else { fatalError("status menu did not restore the window") }
    press("lock")
    _ = NSApp.sendAction(action, to: target, from: direct)
    guard !direct.isEnabled, !symbol.isEnabled, direct.title == "Pinned", tools.menu == nil
    else { fatalError("disabled commands") }
    press("lock")
    guard direct.isEnabled, tools.menu != nil else { fatalError("reactivation") }
    press("toggle")
    guard status.items.isEmpty, !hasMacStatusItems(host), tools.menu == nil
    else { fatalError("removed status items survived") }
    press("hide")
    guard !keptWindow.active else { fatalError("hid the window without a way back") }
    press("toggle")
    _ = NSApp.sendAction(action, to: target, from: direct)
    guard let current = menus.statusStorage as? MacStatusItems,
      let next = current.items[find("pin")], next !== pinItem, next.button?.title == "Pinned"
    else { fatalError("retired action reached a new owner") }
    window.close()
    guard host.retired, current.items.isEmpty else { fatalError("leaked status items") }
  }
}
