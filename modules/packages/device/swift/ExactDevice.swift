// Native Apple (iOS/macOS) session adapter for `@exact/device`
// (LLP 1172.008 E2/E3/E7/E12, LLP 1209.003 D1).
// Conforms to the generated `ExactDeviceCoreSlice`; session-scoped with zero process-wide
// mutable state (P12). Network reads follow the shared settle rule: the first
// `NWPathMonitor` callback settles the session; before it a read waits up to 500 ms, then
// answers `unknown` with reachability `nil`; once settled, a satisfied path of unknown
// interface (a VPN or Bluetooth link) stays online.

import ExactModules
import Foundation
import os

#if canImport(Network)
  import Network
#endif

/// Session-scoped Apple native adapter for `@exact/device`.
/// Reads sanitized device metadata (never hardware identifiers), monitors `NWPathMonitor`,
/// and cancels the monitor and every waiting read in `destroy(sessionId:)`.
public final class ExactDeviceSession: ExactDeviceCoreSlice {
  public let packageId: String = "@exact/device"
  public let sliceName: String = "core"
  public static let networkSettleBoundMs: UInt64 = 500

  private static let unsettled = NetworkState(
    connection: .unknown,
    isInternetReachable: nil,
    saveData: false
  )

  private struct State: Sendable {
    var destroyed: Bool = false
    /// Set by the monitor's first callback, whatever interface it reports.
    var settled: Bool = false
    var currentNetwork: NetworkState = ExactDeviceSession.unsettled
    var listeners: [UInt64: @Sendable (NetworkState) -> Void] = [:]
    var nextListenerId: UInt64 = 0
    var waiters: [UInt64: CheckedContinuation<NetworkState, any Error>] = [:]
    var nextWaiterId: UInt64 = 0
  }

  private let lock: OSAllocatedUnfairLock<State>
  private let startedAtNs: UInt64
  #if canImport(Network)
    private let monitorQueue: DispatchQueue
    private let pathMonitor: NWPathMonitor
  #endif

  public init(sessionId: UInt64, startMonitor: Bool = true) {
    self.lock = OSAllocatedUnfairLock(initialState: State())
    self.startedAtNs = DispatchTime.now().uptimeNanoseconds
    #if canImport(Network)
      self.monitorQueue = DispatchQueue(
        label: "exact.pkg.device.session.\(sessionId)",
        qos: .utility
      )
      self.pathMonitor = NWPathMonitor()
      if startMonitor {
        self.pathMonitor.pathUpdateHandler = { [weak self] path in
          self?.recordNetworkUpdate(Self.classify(path: path))
        }
        self.pathMonitor.start(queue: self.monitorQueue)
      }
    #endif
  }

  deinit {
    #if canImport(Network)
      pathMonitor.cancel()
    #endif
  }

  public func getInfo(context _: CallContext, args _: ExactDevice_GetInfoArgs) async throws
    -> DeviceInfo
  {
    try ensureAlive()
    let cpus = max(1, Int64(ProcessInfo.processInfo.activeProcessorCount))
    #if arch(arm64)
      let arch = "aarch64"
    #elseif arch(x86_64)
      let arch = "x86_64"
    #else
      let arch = "unknown"
    #endif
    #if os(iOS)
      let osName = "ios"
    #elseif os(macOS)
      let osName = "macos"
    #elseif os(tvOS)
      let osName = "tvos"
    #else
      let osName = "apple"
    #endif
    return DeviceInfo(os: osName, arch: arch, logicalCpus: cpus)
  }

  /// Answers the settled network, or waits for the monitor's first callback up to the bound.
  public func getNetwork(context _: CallContext, args _: ExactDevice_GetNetworkArgs)
    async throws -> NetworkState
  {
    try ensureAlive()
    let elapsedMs = (DispatchTime.now().uptimeNanoseconds - startedAtNs) / 1_000_000
    let remainingMs = Self.networkSettleBoundMs - min(elapsedMs, Self.networkSettleBoundMs)
    return try await withCheckedThrowingContinuation { continuation in
      let waiterId: UInt64? = lock.withLock { state in
        if state.destroyed {
          continuation.resume(throwing: Self.destroyedError)
          return nil
        }
        if state.settled {
          continuation.resume(returning: state.currentNetwork)
          return nil
        }
        if remainingMs == 0 {
          continuation.resume(returning: Self.unsettled)
          return nil
        }
        state.nextWaiterId += 1
        state.waiters[state.nextWaiterId] = continuation
        return state.nextWaiterId
      }
      if let waiterId {
        Task { [weak self] in
          try? await Task.sleep(nanoseconds: remainingMs * 1_000_000)
          self?.expireWaiter(waiterId)
        }
      }
    }
  }

  /// Registers a session-scoped network change observer removed automatically on `destroy`.
  public func subscribeNetworkChanges(
    _ handler: @escaping @Sendable (NetworkState) -> Void
  ) throws -> UInt64 {
    try lock.withLock { state in
      if state.destroyed {
        throw Self.destroyedError
      }
      state.nextListenerId += 1
      let id = state.nextListenerId
      state.listeners[id] = handler
      return id
    }
  }

  public func unsubscribeNetworkChanges(id: UInt64) {
    lock.withLock { state in
      _ = state.listeners.removeValue(forKey: id)
    }
  }

  /// One monitor callback: settles the session, answers waiting reads, and notifies observers.
  public func recordNetworkUpdate(_ snapshot: NetworkState) {
    let (callbacks, waiters) = lock.withLock {
      state -> ([@Sendable (NetworkState) -> Void], [CheckedContinuation<NetworkState, any Error>])
      in
      guard !state.destroyed else { return ([], []) }
      state.settled = true
      state.currentNetwork = snapshot
      let waiting = Array(state.waiters.values)
      state.waiters.removeAll()
      return (Array(state.listeners.values), waiting)
    }
    for waiter in waiters {
      waiter.resume(returning: snapshot)
    }
    for callback in callbacks {
      callback(snapshot)
    }
  }

  public func destroy(sessionId _: UInt64) async {
    let waiters = lock.withLock { state -> [CheckedContinuation<NetworkState, any Error>] in
      state.destroyed = true
      state.listeners.removeAll()
      let waiting = Array(state.waiters.values)
      state.waiters.removeAll()
      return waiting
    }
    #if canImport(Network)
      pathMonitor.cancel()
    #endif
    for waiter in waiters {
      waiter.resume(throwing: Self.destroyedError)
    }
  }

  private static let destroyedError = ModuleCallError.custom(
    code: "SESSION_DESTROYED",
    message: "@exact/device session is destroyed"
  )

  /// The bound passed without a callback: the read answers `unknown`, reachability `nil`.
  private func expireWaiter(_ waiterId: UInt64) {
    let waiter = lock.withLock { $0.waiters.removeValue(forKey: waiterId) }
    waiter?.resume(returning: Self.unsettled)
  }

  private func ensureAlive() throws {
    if lock.withLock({ $0.destroyed }) {
      throw Self.destroyedError
    }
  }

  #if canImport(Network)
    private static func classify(path: NWPath) -> NetworkState {
      guard path.status == .satisfied else {
        return NetworkState(
          connection: .none,
          isInternetReachable: false,
          saveData: path.isConstrained
        )
      }
      let kind: ConnectionKind
      if path.usesInterfaceType(.wifi) {
        kind = .wifi
      } else if path.usesInterfaceType(.cellular) {
        kind = .cellular
      } else if path.usesInterfaceType(.wiredEthernet) {
        kind = .ethernet
      } else {
        kind = .unknown
      }
      return NetworkState(connection: kind, isInternetReachable: true, saveData: path.isConstrained)
    }
  #endif
}
