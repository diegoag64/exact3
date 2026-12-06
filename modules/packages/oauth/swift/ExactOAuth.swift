// Native Apple (iOS/macOS) session adapter for `@exact/oauth`
// (LLP 1209.003 D1 row 2, LLP 1172.008 E2/E3/E7/E12).
// Conforms directly to generated `ExactOauthProtocolSlice`, implements CSPRNG RFC 7636
// PKCE S256 verifier/challenge & CSRF state generation, full verifier redemption handoff,
// constant-time returned state verification, single-flight refresh coalescing fenced by
// monotonic `authEpoch`, redacted Debug output, and deterministic `destroy(sessionId:)`.

import CryptoKit
import ExactModules
import Foundation
import os

#if canImport(Security)
  import Security
#endif

public protocol ExactOAuthTransport: Sendable {
  func signIn(
    issuer: String,
    codeChallenge: String,
    codeVerifier: String,
    state: String
  ) async throws -> (
    bundle: TokenBundle, refreshToken: String?, returnedState: String
  )
  func refresh(issuer: String, refreshToken: String) async throws -> (
    bundle: TokenBundle, refreshToken: String?
  )
  func revoke(issuer: String, token: String) async throws
}

/// Session-scoped Apple OAuth 2.0 / OIDC PKCE adapter conforming to `ExactOauthProtocolSlice`.
public final class ExactOAuthSession:
  ExactOauthProtocolSlice, Sendable, CustomDebugStringConvertible
{
  public let packageId: String = "@exact/oauth"
  public let sliceName: String = "protocol"

  private struct State: Sendable {
    var destroyed: Bool = false
    var issuer: String?
    var refreshToken: String?
    var rotationEpoch: UInt64 = 0
    var authEpoch: UInt64 = 0
    var nextFlightId: UInt64 = 0
    var activeRefreshFlightId: UInt64?
    var inFlightRefresh: Task<TokenBundle, Error>?
  }

  private let lock: OSAllocatedUnfairLock<State>
  private let transport: any ExactOAuthTransport

  public init(transport: any ExactOAuthTransport) {
    self.lock = OSAllocatedUnfairLock(initialState: State())
    self.transport = transport
  }

  deinit {
    clearInternal()
  }

  public var debugDescription: String {
    let summary = lock.withLock { st in
      (st.issuer ?? "<none>", st.rotationEpoch, st.authEpoch, st.destroyed)
    }
    return
      "ExactOAuthSession(issuer: \(summary.0), epoch: \(summary.1), authEpoch: \(summary.2), destroyed: \(summary.3))"
  }

  /// Generates 32 cryptographically random bytes encoded as 43-char base64url (RFC 7636).
  public static func generateRandomToken() throws -> String {
    var bytes = [UInt8](repeating: 0, count: 32)
    #if canImport(Security)
      let status = SecRandomCopyBytes(kSecRandomDefault, bytes.count, &bytes)
      guard status == errSecSuccess else {
        throw ModuleCallError.custom(
          code: "CsprngFailed",
          message: "SecRandomCopyBytes failed with status \(status)"
        )
      }
      return Data(bytes).base64EncodedString()
        .replacingOccurrences(of: "+", with: "-")
        .replacingOccurrences(of: "/", with: "_")
        .replacingOccurrences(of: "=", with: "")
    #else
      let key = SymmetricKey(size: .bits256)
      return key.withUnsafeBytes { raw in
        Data(raw).base64EncodedString()
          .replacingOccurrences(of: "+", with: "-")
          .replacingOccurrences(of: "/", with: "_")
          .replacingOccurrences(of: "=", with: "")
      }
    #endif
  }

  /// Generates a 43-character RFC 7636 unreserved PKCE verifier from OS CSPRNG bytes.
  public static func generatePkceVerifier() throws -> String {
    try generateRandomToken()
  }

  /// Computes RFC 7636 PKCE S256 code challenge (`BASE64URL(SHA256(verifier))`),
  /// strictly enforcing length `43...128` and unreserved ASCII `[A-Za-z0-9\-._~]`.
  public static func pkceS256Challenge(verifier: String) throws -> String {
    let bytes = Array(verifier.utf8)
    guard (43...128).contains(bytes.count) else {
      throw ModuleCallError.invalidArgument(
        field: "codeVerifier",
        detail: "PKCE verifier must be 43..=128 RFC 7636 unreserved ASCII characters"
      )
    }
    for byte in bytes {
      let isUpper = byte >= 0x41 && byte <= 0x5A
      let isLower = byte >= 0x61 && byte <= 0x7A
      let isDigit = byte >= 0x30 && byte <= 0x39
      let isUnreservedPunct = byte == 0x2D || byte == 0x2E || byte == 0x5F || byte == 0x7E
      guard isUpper || isLower || isDigit || isUnreservedPunct else {
        throw ModuleCallError.invalidArgument(
          field: "codeVerifier",
          detail: "PKCE verifier contains non-RFC-7636 character"
        )
      }
    }
    let digest = SHA256.hash(data: Data(bytes))
    return Data(digest).base64EncodedString()
      .replacingOccurrences(of: "+", with: "-")
      .replacingOccurrences(of: "/", with: "_")
      .replacingOccurrences(of: "=", with: "")
  }

  public static func constantTimeEqual(_ lhs: String, _ rhs: String) -> Bool {
    let a = Array(lhs.utf8)
    let b = Array(rhs.utf8)
    guard a.count == b.count else { return false }
    var diff: UInt8 = 0
    for i in 0..<a.count {
      diff |= a[i] ^ b[i]
    }
    return diff == 0
  }

  public func signIn(
    context _: CallContext,
    args: ExactOauth_SignInArgs
  ) async throws -> TokenBundle {
    try args.validate()
    // Starting a sign-in advances `authEpoch` and supersedes any in-flight refresh; the result
    // commits only if no later signIn, signOut or destroy advanced it again.
    let (capturedEpoch, supersededAtStart): (UInt64, Task<TokenBundle, Error>?) =
      try lock.withLock { st in
        if st.destroyed {
          throw ModuleCallError.custom(
            code: "SESSION_DESTROYED",
            message: "@exact/oauth session is destroyed"
          )
        }
        st.authEpoch &+= 1
        let oldRefresh = st.inFlightRefresh
        st.inFlightRefresh = nil
        st.activeRefreshFlightId = nil
        return (st.authEpoch, oldRefresh)
      }
    supersededAtStart?.cancel()
    let verifier = try Self.generatePkceVerifier()
    let challenge = try Self.pkceS256Challenge(verifier: verifier)
    let state = try Self.generateRandomToken()
    let (bundle, refreshToken, returnedState) = try await transport.signIn(
      issuer: args.issuer,
      codeChallenge: challenge,
      codeVerifier: verifier,
      state: state
    )
    guard Self.constantTimeEqual(returnedState, state) else {
      throw ModuleCallError.custom(
        code: "StateMismatch",
        message: "returned OAuth state did not match request state"
      )
    }
    let supersededRefresh: Task<TokenBundle, Error>? = try lock.withLock { st in
      if st.destroyed {
        throw ModuleCallError.custom(
          code: "SESSION_DESTROYED",
          message: "@exact/oauth session is destroyed"
        )
      }
      guard st.authEpoch == capturedEpoch else {
        throw ModuleCallError.custom(
          code: "AuthEpochStale",
          message: "signIn superseded by signOut or a newer signIn"
        )
      }
      // A refresh admitted while this sign-in was pending used the previous token: fence it.
      st.authEpoch &+= 1
      let oldRefresh = st.inFlightRefresh
      st.inFlightRefresh = nil
      st.activeRefreshFlightId = nil
      st.issuer = args.issuer
      st.refreshToken = refreshToken
      st.rotationEpoch &+= 1
      return oldRefresh
    }
    supersededRefresh?.cancel()
    return bundle
  }

  /// Coalesces concurrent refresh calls into a single in-flight rotating exchange fenced by `authEpoch`.
  public func refresh(
    context _: CallContext,
    args: ExactOauth_RefreshArgs
  ) async throws -> TokenBundle {
    try args.validate()
    let task: Task<TokenBundle, Error> = try lock.withLock { st in
      if st.destroyed {
        throw ModuleCallError.custom(
          code: "SESSION_DESTROYED",
          message: "@exact/oauth session is destroyed"
        )
      }
      if let existing = st.inFlightRefresh {
        return existing
      }
      guard let issuer = st.issuer, let rt = st.refreshToken else {
        throw ModuleCallError.custom(
          code: "NoRefreshToken",
          message: "no refresh token stored in session"
        )
      }
      let capturedEpoch = st.authEpoch
      st.nextFlightId &+= 1
      let flightId = st.nextFlightId
      let transport = self.transport
      let created = Task<TokenBundle, Error> { [weak self] in
        defer {
          self?.lock.withLock { s in
            if s.activeRefreshFlightId == flightId {
              s.inFlightRefresh = nil
              s.activeRefreshFlightId = nil
            }
          }
        }
        let (bundle, nextRefresh) = try await transport.refresh(issuer: issuer, refreshToken: rt)
        guard let self else {
          throw ModuleCallError.custom(
            code: "SESSION_DESTROYED",
            message: "@exact/oauth session released"
          )
        }
        try self.lock.withLock { s in
          if s.destroyed {
            throw ModuleCallError.custom(
              code: "SESSION_DESTROYED",
              message: "@exact/oauth session is destroyed"
            )
          }
          guard s.authEpoch == capturedEpoch && s.activeRefreshFlightId == flightId else {
            throw ModuleCallError.custom(
              code: "AuthEpochStale",
              message: "refresh superseded by signOut or new signIn"
            )
          }
          if let nextRefresh {
            s.refreshToken = nextRefresh
          }
          s.rotationEpoch &+= 1
        }
        return bundle
      }
      st.activeRefreshFlightId = flightId
      st.inFlightRefresh = created
      return created
    }
    return try await task.value
  }

  public func signOut() async throws {
    let snapshot: (String?, String?, Task<TokenBundle, Error>?) = try lock.withLock { st in
      if st.destroyed {
        throw ModuleCallError.custom(
          code: "SESSION_DESTROYED",
          message: "@exact/oauth session is destroyed"
        )
      }
      st.authEpoch &+= 1
      let pending = st.inFlightRefresh
      st.inFlightRefresh = nil
      st.activeRefreshFlightId = nil
      let pair = (st.issuer, st.refreshToken, pending)
      st.refreshToken = nil
      return pair
    }
    snapshot.2?.cancel()
    if let issuer = snapshot.0, let token = snapshot.1 {
      try await transport.revoke(issuer: issuer, token: token)
    }
  }

  public func destroy(sessionId _: UInt64) async {
    clearInternal()
  }

  private func clearInternal() {
    let task = lock.withLock { st -> Task<TokenBundle, Error>? in
      st.destroyed = true
      st.authEpoch &+= 1
      st.refreshToken = nil
      st.issuer = nil
      let pending = st.inFlightRefresh
      st.inFlightRefresh = nil
      st.activeRefreshFlightId = nil
      return pending
    }
    task?.cancel()
  }

  private func ensureAlive() throws {
    let destroyed = lock.withLock { $0.destroyed }
    if destroyed {
      throw ModuleCallError.custom(
        code: "SESSION_DESTROYED",
        message: "@exact/oauth session is destroyed"
      )
    }
  }
}
