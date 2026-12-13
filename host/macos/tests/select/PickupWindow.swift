extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, let scene = host.snapshot,
      let control = host.views.values.compactMap({ $0 as? SceneSelectView }).first,
      let lock = scene.order.first(where: { scene.name($0) == "Lock" }),
      let hours = scene.order.first(where: { scene.name($0) == "Hours" })
    else { fatalError("missing pickup controls") }
    window.layoutIfNeeded()
    let popup = control.popup
    func check(_ row: Int, _ value: String) {
      guard popup.indexOfSelectedItem == row,
        scene.order.contains(where: { scene.text($0) == "Destination " + value })
      else { fatalError("expected selection \(row) and destination \(value)") }
    }
    func choose(_ row: Int) {
      popup.selectItem(at: row)
      precondition(popup.sendAction(popup.action, to: popup.target))
    }
    let titles = ["Library", "Library", "Park closed", "No pickup", "Museum"]
    guard popup.itemTitles == titles else {
      fatalError("expected all pickup locations, got \(popup.itemTitles)")
    }
    check(1, "east")
    guard popup.accessibilityLabel() == "Pickup" else { fatalError("missing pickup label") }
    host.rebuildKeyViewLoopIfNeeded()
    if popup.acceptsFirstResponder && host.nextKeyView !== popup {
      fatalError("the pop-up must be in the key loop")
    }
    precondition(host.performAccessiblePress(lock))
    host.rebuildKeyViewLoopIfNeeded()
    guard host.nextKeyView !== popup, !control.selectValueFromScript("west") else {
      fatalError("disabled pop-up still accepts keyboard navigation or selection")
    }
    precondition(host.performAccessiblePress(lock))
    host.rebuildKeyViewLoopIfNeeded()
    if popup.acceptsFirstResponder && host.nextKeyView !== popup {
      fatalError("missing pop-up after unlocking")
    }
    popup.menu?.update()
    precondition(popup.item(at: 2)?.isEnabled == false)
    precondition(!control.selectValueFromScript("park"))
    precondition(!control.selectValueFromScript("Museum"))
    check(1, "east")
    choose(3)
    check(3, "")
    choose(0)
    check(0, "west")
    choose(1)
    check(1, "east")
    precondition(host.performAccessiblePress(hours))
    guard popup.item(at: 2)?.title == "Park open", popup.item(at: 2)?.isEnabled == true else {
      fatalError("the menu did not follow the new hours")
    }
    guard control.selectValueFromScript("Museum") else { fatalError("museum still disabled") }
    check(4, "Museum")
    choose(2)
    check(2, "park")
    precondition(host.performAccessiblePress(hours))
    precondition(popup.item(at: 2)?.isEnabled == false)
    check(2, "park")
  }
}
