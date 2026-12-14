import AppKit

// Only committed addresses from this window participate in completion.
private final class RecipientHistory {
  private(set) var addresses: [String] = []

  func remember(_ entries: [String]) {
    for address in entries where address.utf8.count <= 320 && address.contains("@") {
      addresses.removeAll { $0.caseInsensitiveCompare(address) == .orderedSame }
      addresses.insert(address, at: 0)
      if addresses.count > 64 { addresses.removeLast() }
    }
  }
}

final class SceneRecipientField: NSTokenField, NSTokenFieldDelegate, MacDraftEditor {
  let nodeId: UInt32
  private weak var host: SessionView?
  private weak var history: RecipientHistory?
  private var writingSettings = MacWritingSettings(nil) {
    didSet { writingSettings.apply(to: editor, replacing: oldValue) }
  }
  private var authored = ""
  private var published = ""
  private var deferredValue: String?
  private var writing = false
  private var echoes: [String] = []
  var changeOnly = false

  init(nodeId: UInt32, host: SessionView) {
    self.nodeId = nodeId
    self.host = host
    super.init(frame: .zero)
    delegate = self
    target = self
    action = #selector(submitAddresses)
    tokenizingCharacterSet = CharacterSet(charactersIn: ",;\r\n")
    isSelectable = true
    usesSingleLineMode = true
    lineBreakMode = .byClipping
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneRecipientField programmatically")
  }

  private var editor: NSTextView? { currentEditor() as? NSTextView }

  override func becomeFirstResponder() -> Bool {
    let focused = super.becomeFirstResponder()
    if focused {
      writingSettings.apply(to: editor)
      host?.deliverFieldFocus(nodeId: nodeId, focused: true)
    }
    return focused
  }

  func configure(_ snapshot: Snapshot, testId: String?) {
    guard let host else { return }
    let hints = snapshotFieldHints(snapshot, nodeId)
    writingSettings = MacWritingSettings(hints)
    let style: ExactSceneTextStyle? = snapshot.row(nodeId, .textstyle)
    let face = resolveMacFont(
      size: CGFloat(snapshot.font(nodeId) ?? Float(NSFont.systemFontSize)),
      weight: style?.weight ?? 0, slant: 0, numeric: 0)
    if font != face { font = face }
    let placeholder = hints?.placeholder ?? ""
    if placeholderString != placeholder { placeholderString = placeholder }
    let name = snapshot.name(nodeId)
    setAccessibilityLabel(name.isEmpty ? nil : name)
    setAccessibilityIdentifier(testId ?? "")
    // Email defaults to the email content type. autocomplete="off" clears it.
    if let row: ExactSceneFieldHints = snapshot.row(nodeId, .fieldhints), row.content != 0 {
      let recent = host.recipientHistoryStorage as? RecipientHistory ?? RecipientHistory()
      host.recipientHistoryStorage = recent
      history = recent
    } else {
      history = nil
    }
    applyValue(snapshot.text(nodeId))
  }

  private func split(_ value: String) -> [String] {
    value.components(separatedBy: tokenizingCharacterSet)
      .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
  }

  private var entries: [String] { objectValue as? [String] ?? [] }

  private func applyValue(_ value: String) {
    // The worker can echo several earlier drafts while the caret is already
    // inside the next address. Assigning objectValue would tokenize that draft.
    if let seen = echoes.lastIndex(of: value) {
      authored = value
      echoes.removeFirst(seen + 1)
      return
    }
    guard value != authored else { return }
    if editor?.hasMarkedText() == true {
      deferredValue = value
      return
    }
    authored = value
    echoes.removeAll()
    let addresses = split(value)
    published = addresses.joined(separator: ", ")
    writing = true
    objectValue = addresses
    writing = false
  }

  @discardableResult
  func commitDraft(to host: SessionView, id: UInt32) -> Bool {
    guard id == nodeId, host.views[nodeId] === self else { return false }
    let value = entries.flatMap(split).joined(separator: ", ")
    guard value != published else { return true }
    let previous = published
    published = value
    echoes.append(value)
    if echoes.count > 32 { echoes.removeFirst() }
    if host.deliverFieldText(nodeId: nodeId, value: value) { return true }
    if echoes.last == value {
      published = previous
      echoes.removeLast()
    }
    return false
  }

  // NSTokenField consumes Return to finish a pending token before sending its action.
  @objc private func submitAddresses() {
    guard let host, host.views[nodeId] === self else { return }
    host.deliverFieldSubmit(nodeId: nodeId)
  }

  func control(_ control: NSControl, textView: NSTextView, doCommandBy sel: Selector) -> Bool {
    host?.prepareFieldTraversal(sel, editor: textView)
    return false
  }

  func controlTextDidBeginEditing(_ notification: Notification) {
    host?.deliverFieldFocus(nodeId: nodeId, focused: true)
  }

  func controlTextDidChange(_ notification: Notification) {
    guard !writing, editor?.hasMarkedText() != true else { return }
    deferredValue = nil
    if !changeOnly, let host { commitDraft(to: host, id: nodeId) }
  }

  func controlTextDidEndEditing(_ notification: Notification) {
    if let editor, editor.hasMarkedText() {
      writing = true
      editor.finishMacComposition()
      writing = false
    }
    if let deferredValue {
      self.deferredValue = nil
      applyValue(deferredValue)
    } else {
      if let host { commitDraft(to: host, id: nodeId) }
      history?.remember(entries)
    }
    host?.noteFieldBlur(nodeId)
  }

  func tokenField(_ field: NSTokenField, shouldAdd tokens: [Any], at index: Int) -> [Any] {
    let addresses = tokens.compactMap { $0 as? String }.flatMap(split)
    if !writing { history?.remember(addresses) }
    return addresses
  }

  func tokenField(_ field: NSTokenField, editingStringForRepresentedObject object: Any) -> String? {
    object as? String
  }

  func tokenField(
    _ field: NSTokenField, completionsForSubstring substring: String,
    indexOfToken index: Int, indexOfSelectedItem selected: UnsafeMutablePointer<Int>?
  ) -> [Any]? {
    let prefix = substring.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    guard let history, !prefix.isEmpty else { return nil }
    let used = Set(
      entries.enumerated().compactMap { $0.offset == index ? nil : $0.element.lowercased() })
    let matches = history.addresses.filter {
      $0.lowercased().hasPrefix(prefix) && !used.contains($0.lowercased())
    }
    selected?.pointee = -1
    return matches.isEmpty ? nil : matches
  }
}
