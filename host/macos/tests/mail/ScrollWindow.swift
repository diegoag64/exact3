extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView else { fatalError("missing window") }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func expect(_ name: String, _ value: String) {
      let deadline = Date().addingTimeInterval(10)
      while true {
        window.layoutIfNeeded()
        let actual = find(name).flatMap { host.snapshot?.text($0) }
        if actual == value { return }
        if Date() > deadline {
          fatalError("\(name) expected \(value), got \(actual ?? "missing")")
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    func move(_ name: String, _ offset: Double) {
      guard let id = find(name), scriptAppScroll(host, id, offset),
        scriptAppScrollSettle(host, id)
      else { fatalError("cannot scroll \(name)") }
    }
    expect("status", "1:80:0:-")
    precondition(macCoreOffMain == expectsWorker)
    move("rows", 83)
    expect("status", "1:80:1:row:0:83:r2:3")
    move("rows", 83)
    move("rows", 120)
    expect("status", "1:80:2:row:0:120:r3:0")
    move("rows", 3000)
    expect("status", "1:90:3:row:0:3000:r75:0")
    move("rows", 3400)
    expect("status", "1:100:4:row:0:3400:r85:0")
    expect("item-89", "Row 89")
    move("rows", 0)
    expect("status", "2:100:5:row:0:0:r0:0")
    move("strip", 240)
    expect("page", "240:0:240:720:240")
    print("Checked scroll callbacks, repeated offsets, two page loads and horizontal paging")
  }
}
