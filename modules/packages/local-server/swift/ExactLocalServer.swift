// Native Apple (iOS/macOS) session adapter for `@exact/local-server`
// (LLP 1172.008 E2/E3/E7/E12, LLP 1209.003 D1).
// Conforms to the generated `ExactLocalServerLoopbackSlice` and binds through the shared Rust
// loopback core over its C ABI (`include/exact_local_server.h`). Each session owns one core
// handle, freed exactly once; nothing is process-wide (P12).

import ExactLocalServerFFI
import ExactModules
import Foundation
import os

/// The C ABI host code of a loopback literal, read without consulting any resolver.
public func exactLoopbackHostCode(_ host: String) throws -> UInt8 {
  switch host {
  case "127.0.0.1":
    return UInt8(EXACT_LOOPBACK_IPV4)
  case "::1":
    return UInt8(EXACT_LOOPBACK_IPV6)
  case "localhost":
    return UInt8(EXACT_LOOPBACK_LOCALHOST)
  default:
    throw ModuleCallError.custom(
      code: "NON_LOOPBACK_REFUSED",
      message: "local-server binds only 127.0.0.1, ::1 or localhost; refused \(host)"
    )
  }
}

/// A listener the core bound: its id, its port, and its address family (4 or 6).
struct ExactBoundListener: Sendable, Equatable {
  let listenerId: UInt64
  let port: UInt16
  let family: UInt8
}

/// One session of the shared Rust loopback core. Every call holds the lock, so the handle
/// is never freed under a call in flight, and `destroy()` frees it once.
final class ExactLocalServerNativeSession: Sendable {
  /// The core handle, read and written only under `slot`'s lock.
  private struct Slot: @unchecked Sendable {
    var handle: OpaquePointer?
  }

  private let slot: OSAllocatedUnfairLock<Slot>

  init() {
    self.slot = OSAllocatedUnfairLock(
      initialState: Slot(handle: exact_local_server_session_create()))
  }

  deinit {
    destroy()
  }

  func bind(host: UInt8, port: UInt16) throws -> ExactBoundListener {
    try slot.withLock { slot in
      guard let handle = slot.handle else {
        throw ExactLocalServerNativeSession.destroyedError
      }
      var record = ExactListenerRecord()
      let status = exact_local_server_bind_loopback(handle, host, port, &record)
      guard status == EXACT_LOCAL_SERVER_OK else {
        throw ExactLocalServerNativeSession.refusal(status)
      }
      return ExactBoundListener(
        listenerId: record.listener_id,
        port: record.port,
        family: record.family
      )
    }
  }

  func close(listenerId: UInt64) throws -> Bool {
    try slot.withLock { slot in
      guard let handle = slot.handle else {
        throw ExactLocalServerNativeSession.destroyedError
      }
      let status = exact_local_server_close_listener(handle, listenerId)
      switch status {
      case EXACT_LOCAL_SERVER_OK:
        return true
      case EXACT_LOCAL_SERVER_UNKNOWN_LISTENER:
        return false
      default:
        throw ExactLocalServerNativeSession.refusal(status)
      }
    }
  }

  /// Frees the core handle and every listener it holds; later calls refuse.
  func destroy() {
    slot.withLock { slot in
      exact_local_server_session_destroy(&slot.handle)
    }
  }

  private static let destroyedError = ModuleCallError.custom(
    code: "SESSION_DESTROYED",
    message: "@exact/local-server session is destroyed"
  )

  private static func refusal(_ status: ExactLocalServerStatus) -> ModuleCallError {
    switch status {
    case EXACT_LOCAL_SERVER_NON_LOOPBACK_HOST:
      return .custom(code: "NON_LOOPBACK_REFUSED", message: "the core refused a non-loopback host")
    case EXACT_LOCAL_SERVER_NULL_HANDLE:
      return destroyedError
    default:
      return .custom(code: "BIND_FAILED", message: "loopback core status \(status)")
    }
  }
}

/// Session-scoped Apple adapter for `@exact/local-server`.
public final class ExactLocalServerSession: ExactLocalServerLoopbackSlice {
  public let packageId: String = "@exact/local-server"
  public let sliceName: String = "loopback"

  private let sessionId: UInt64
  private let native: ExactLocalServerNativeSession

  public init(sessionId: UInt64) {
    self.sessionId = sessionId
    self.native = ExactLocalServerNativeSession()
  }

  public func bindLoopback(
    context: CallContext,
    args: ExactLocalServer_BindLoopbackArgs
  ) async throws -> ListenerInfo {
    try ensureOwnSession(context)
    try args.validate()
    #if os(tvOS)
      throw ModuleCallError.declaredRefusal(reason: "local socket listening is unavailable on tvos")
    #else
      let host = try exactLoopbackHostCode(args.host)
      let bound = try native.bind(host: host, port: UInt16(args.port))
      let origin = bound.family == 6 ? "[::1]" : "127.0.0.1"
      return ListenerInfo(
        listenerId: Int64(bound.listenerId),
        address: "http://\(origin):\(bound.port)"
      )
    #endif
  }

  public func closeListener(
    context: CallContext,
    args: ExactLocalServer_CloseListenerArgs
  ) async throws -> Bool {
    try ensureOwnSession(context)
    try args.validate()
    return try native.close(listenerId: UInt64(args.listenerId))
  }

  /// Frees this session's core handle; a destroy naming another session changes nothing.
  public func destroy(sessionId: UInt64) async {
    guard sessionId == self.sessionId else {
      return
    }
    native.destroy()
  }

  private func ensureOwnSession(_ context: CallContext) throws {
    guard context.sessionId == sessionId else {
      throw ModuleCallError.custom(
        code: "FOREIGN_SESSION",
        message: "a call for session \(context.sessionId) reached session \(sessionId)"
      )
    }
  }
}
