import UIKit

extension SessionView {
  @discardableResult
  func applyFieldCommands(_ owner: UnsafeMutableRawPointer, _ ack: ExactSceneAcknowledgement?)
    -> Bool
  {
    guard session == owner else { return false }
    // Responder changes may reenter the host. Finish borrowing Core first.
    var commands: [(UInt32, UInt32)] = []
    let receive: @convention(c) (UnsafeMutableRawPointer?, UInt32, UInt32) -> Void = {
      context, kind, argument in
      context!.assumingMemoryBound(to: [(UInt32, UInt32)].self).pointee.append((kind, argument))
    }
    _ = withUnsafeMutablePointer(to: &commands) { buffer in
      if var ack {
        return acknowledgeFieldCommands(owner, &ack, buffer, receive)
      }
      return takeFieldCommands(owner, buffer, receive)
    }
    var sharing = shareCommands(self)
    var explicit = false
    for (kind, argument) in commands {
      guard session == owner else { return true }
      if kind == 2 || kind == 3 {
        explicit = true
        applyEditorCommand(kind, argument)
      } else {
        sharing.apply(self, kind, argument)
      }
    }
    return explicit
  }
}

private struct NoShareCommands {
  @inline(__always) func apply(_: SessionView, _: UInt32, _: UInt32) {}
}

@inline(__always) private func shareCommands<T: UIView>(_: T) -> NoShareCommands {
  NoShareCommands()
}

extension SessionView {
  @inline(__always) private func applyEditorCommand<T>(_: T, _: UInt32) {}
}
