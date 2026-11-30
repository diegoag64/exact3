// ExactModules: ABI-stable Swift 6 defining runtime-type boundary for native modules
// (LLP 1172.008 E1, E2, E3, E4, E8, E9, E13).
// Compiled with `-swift-version 6 -enable-library-evolution -emit-module-interface-path`
// so first-party slices and app-local modules share one defining image per runtime namespace
// across supported `swiftc` versions without recompiling this boundary.

import Foundation

public enum CallOrigin: String, Sendable, Equatable, Hashable {
  case app
  case userGesture
  case systemWake
  case `internal`
}

public struct LeaseId: Sendable, Equatable, Hashable {
  public let rawValue: UInt64

  public init(rawValue: UInt64) {
    self.rawValue = rawValue
  }
}

/// Immutable per-call context passed explicitly to every operation (LLP 1172.008 E3, E9).
public struct CallContext: Sendable, Equatable {
  public let sessionId: UInt64
  public let generation: UInt64
  public let owner: UInt64
  public let requestId: UInt64
  public let origin: CallOrigin
  public let userActivation: Bool
  public let foreground: Bool
  public let parentLease: LeaseId?
  public let presentationId: UInt64?

  public init(
    sessionId: UInt64,
    generation: UInt64,
    owner: UInt64,
    requestId: UInt64,
    origin: CallOrigin,
    userActivation: Bool,
    foreground: Bool,
    parentLease: LeaseId? = nil,
    presentationId: UInt64? = nil
  ) {
    self.sessionId = sessionId
    self.generation = generation
    self.owner = owner
    self.requestId = requestId
    self.origin = origin
    self.userActivation = userActivation
    self.foreground = foreground
    self.parentLease = parentLease
    self.presentationId = presentationId
  }
}

/// Mandatory `(session, generation, owner, leaseId)` stamp on outliving platform callbacks (E4, E9).
public struct CallbackAuthority: Sendable, Equatable, Hashable {
  public let sessionId: UInt64
  public let generation: UInt64
  public let owner: UInt64
  public let requestId: UInt64
  public let leaseId: LeaseId?

  public init(
    sessionId: UInt64,
    generation: UInt64,
    owner: UInt64,
    requestId: UInt64,
    leaseId: LeaseId?
  ) {
    self.sessionId = sessionId
    self.generation = generation
    self.owner = owner
    self.requestId = requestId
    self.leaseId = leaseId
  }
}

/// Generation-stamped, runtime-owned shared native object handle (LLP 1172.008 E9).
public struct ModuleHandleRef: Sendable, Equatable, Hashable {
  public let id: UInt64
  public let kind: String
  public let sessionId: UInt64
  public let generation: UInt64

  public init(id: UInt64, kind: String, sessionId: UInt64, generation: UInt64) {
    self.id = id
    self.kind = kind
    self.sessionId = sessionId
    self.generation = generation
  }
}

public enum ViewReplayPolicy: String, Sendable, Equatable {
  case once
  case replaySafe
  case coalesceLatest
}

public struct ViewCommandEnvelope: Sendable, Equatable {
  public let commandSeq: UInt64
  public let viewId: UInt64
  public let incarnation: UInt64
  public let requiredMountRevision: UInt64
  public let commandName: String
  public let replay: ViewReplayPolicy

  public init(
    commandSeq: UInt64,
    viewId: UInt64,
    incarnation: UInt64,
    requiredMountRevision: UInt64,
    commandName: String,
    replay: ViewReplayPolicy
  ) {
    self.commandSeq = commandSeq
    self.viewId = viewId
    self.incarnation = incarnation
    self.requiredMountRevision = requiredMountRevision
    self.commandName = commandName
    self.replay = replay
  }
}

public struct MeasuredSize: Sendable, Equatable {
  public let width: Double
  public let height: Double

  public init(width: Double, height: Double) {
    self.width = width
    self.height = height
  }
}

public enum ModuleCallError: Error, Sendable, Equatable {
  case invalidArgument(field: String, detail: String)
  case busy(resource: String)
  case staleLease(leaseId: UInt64)
  case reentrancyError(detail: String)
  case cancelled(requestId: UInt64)
  case declaredRefusal(reason: String)
  case grantDenied(capability: String)
  case custom(code: String, message: String)
}

/// Base protocol implemented by every generated capability slice (LLP 1172.008 E1, E3, E9).
public protocol ExactModuleSlice: Sendable {
  var packageId: String { get }
  var sliceName: String { get }
}

/// Base protocol for native views exposing snapshot-only synchronous `measure` (LLP 1172.008 E2, E4).
public protocol ExactNativeView: Sendable {
  /// Reads only published snapshot state; never acquires a door reservation.
  func measure(maxWidth: Double, maxHeight: Double) -> MeasuredSize
  @MainActor func apply(command: ViewCommandEnvelope) throws
}
