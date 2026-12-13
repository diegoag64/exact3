extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView else { fatalError("missing list") }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func check(_ index: Int) {
      let deadline = Date().addingTimeInterval(15)
      while find("square-\(index)") == nil {
        precondition(Date() < deadline, "missing font row")
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
      window.layoutIfNeeded()
      for (prefix, name) in [
        ("square", "FlowSquare-Regular"), ("serif", "Georgia-BoldItalic"),
        ("mono", "Menlo-Regular"),
        ("fixed", resolveMacFont(size: 18, weight: 400, slant: 0, numeric: 0, family: 6).fontName),
        ("round", resolveMacFont(size: 18, weight: 425, slant: 0, numeric: 0, family: 7).fontName),
        ("book", resolveMacFont(size: 21, weight: 500, slant: 1, numeric: 0, family: 4).fontName),
        ("digits", resolveMacFont(size: 18, weight: 400, slant: 0, numeric: 1).fontName),
        ("fallback", "FlowSquare-Regular"),
      ] {
        guard let id = find("\(prefix)-\(index)"), let node = host.snapshot?.node(id),
          let label = (host.views[id] as? SceneTextView)?.label
        else { fatalError("missing label \(prefix)") }
        guard label.font.fontName == name else {
          fatalError("expected \(name), drew \(label.font.fontName)")
        }
        let line = CTLineCreateWithAttributedString(
          NSAttributedString(string: label.text, attributes: [.font: label.font]))
        if prefix == "fallback" {
          let runs = CTLineGetGlyphRuns(line) as! [CTRun]
          let attrs = CTRunGetAttributes(runs.last!) as NSDictionary
          let last = attrs[kCTFontAttributeName] as! CTFont
          precondition(CTFontCopyPostScriptName(last) as String == "Menlo-Regular")
        }
        let width = Float(ceil(CTLineGetTypographicBounds(line, nil, nil, nil)))
        if prefix == "digits" {
          let nines = CTLineCreateWithAttributedString(
            NSAttributedString(string: "9999999", attributes: [.font: label.font]))
          precondition(width == Float(ceil(CTLineGetTypographicBounds(nines, nil, nil, nil))))
        }
        guard abs(node.width - width) < 0.01 else {
          fatalError("\(name) expected \(width), got \(node.width)")
        }
      }
    }
    check(0)
    let list = find("rows")!
    let scroll = host.views[list] as! SceneScrollView
    precondition(scriptAppScroll(host, list, scroll.mainAxis().maximum))
    precondition(scriptAppScrollSettle(host, list))
    check(79)
    precondition(find("square-0") == nil)
    precondition(macCoreOffMain == expectsWorker)
    print("Checked bundled, installed and fallback fonts on original and recycled rows")
  }
}
