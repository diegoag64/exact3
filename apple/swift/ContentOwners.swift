import UIKit

extension SessionView {
  private func ownerKeyboardDepth(_ content: UIView) -> CGFloat {
    // Test docking against the window host before intersecting a narrow pane.
    guard let window = content.window else { return 0 }
    let host = superview.flatMap { $0.window === window ? $0 : nil } ?? window
    guard let rect = dockedKeyboardFrame(in: host) else { return 0 }
    return content.bounds.intersection(content.convert(rect, from: host)).height
  }

  // UIKit may call both layout and safe-area callbacks during apply. Resolve the
  // mount again on the next main-loop turn, after the snapshot is acknowledged.
  func scheduleOwnerReport(_ content: SceneContent) {
    guard let node = UInt32(exactly: content.tag), let entry = entryByNode[node],
      acceptsOwner(self, entry.route), let generation = snapshot?.node(node)?.generation
    else { return }
    DispatchQueue.main.async { [weak self, weak content] in
      guard let self, let content, let session = self.session,
        content.window != nil, content.tag == Int(node),
        self.controllers[entry.visit]?.viewIfLoaded === content,
        self.entryByNode[node]?.visit == entry.visit,
        self.snapshot?.node(node)?.generation == generation
      else { return }
      self.reportContentOwner(
        content, rect: self.entryContent(entry), node: node, generation: generation,
        session: session)
    }
  }

  func reportContentOwner(
    _ content: UIView, rect: CGRect, node: UInt32, generation: UInt32,
    session: UnsafeMutableRawPointer
  ) {
    let bounds = content.bounds
    guard bounds.width > 0, bounds.height > 0, rect.width > 0, rect.height > 0 else { return }
    let cover = self.viewportCover || rect == bounds
    let safe =
      cover
      ? content.safeAreaInsets
      : UIEdgeInsets(
        top: max(0, rect.minY - bounds.minY), left: max(0, rect.minX - bounds.minX),
        bottom: max(0, bounds.maxY - rect.maxY), right: max(0, bounds.maxX - rect.maxX))
    guard safe.top + safe.bottom < bounds.height, safe.left + safe.right < bounds.width else {
      return
    }
    let id = ExactContentOwnerId(node: node, generation: generation)
    var report = ExactOwnerSample(
      width: Float(bounds.width), height: Float(bounds.height),
      safe_area: ExactSafeAreaInsets(
        top: Float(safe.top), right: Float(safe.right), bottom: Float(safe.bottom),
        left: Float(safe.left)), cover: cover ? 1 : 0)
    let result: Int32
    if usesOwnerKeyboard(self) {
      let depth = self.ownerKeyboardDepth(content)
      result = exact_session_update_owner_with_keyboard(session, id, &report, Float(depth))
    } else {
      result = exact_session_update_owner(session, id, &report)
    }
    if result < 0 { self.refuse(self.sessionError()) }
    if result > 0 { self.take() }
    // Cover can change only the inset terms, with no new scene to take.
    if result == 0 { refreshScrollTerms(self) }
  }
}

@inline(__always) private func usesOwnerKeyboard<T: UIView>(_: T) -> Bool { false }
