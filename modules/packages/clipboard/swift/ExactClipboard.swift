// Native Apple (iOS/macOS) session adapter for `@exact/clipboard`
// (LLP 1172.008 E2/E3/E7/E12, LLP 1172.008.000 §3.7, LLP 1209.003 D1).
// Conforms to the generated `ExactClipboardCoreSlice`. HTML and PNG/APNG go through the one
// shared Rust sanitizer over its C ABI (`include/exact_clipboard.h`); this file sanitizes
// nothing itself. Operations run off the main actor (affinity `pool`) and hop to it only to
// touch the pasteboard. Session-scoped, with zero process-wide mutable state (P12).

import ExactClipboardFFI
import ExactModules
import Foundation
import UniformTypeIdentifiers
import os

#if canImport(UIKit)
  import UIKit
#endif
#if canImport(AppKit)
  import AppKit
#endif

/// Runs one shared Rust sanitizer over `input`, answering its bytes or its wire code.
func exactClipboardSanitize(
  _ input: [UInt8],
  with sanitize: (UnsafePointer<UInt8>?, Int, UnsafeMutablePointer<ExactClipboardBuffer>?) ->
    Int32
) -> Result<[UInt8], ExactClipboardRefusal> {
  var buffer = ExactClipboardBuffer(ptr: nil, len: 0)
  let status = input.withUnsafeBufferPointer { raw in
    sanitize(raw.baseAddress, raw.count, &buffer)
  }
  defer { exact_clipboard_buffer_free(&buffer) }
  guard status == 0 else {
    return .failure(
      ExactClipboardRefusal(code: String(cString: exact_clipboard_status_code(status))))
  }
  guard let ptr = buffer.ptr else {
    return .success([])
  }
  return .success(Array(UnsafeBufferPointer(start: ptr, count: buffer.len)))
}

/// A sanitizer refusal, named by the wire code the Rust sanitizer gives it.
struct ExactClipboardRefusal: Error, Sendable, Equatable {
  let code: String
}

/// Session-scoped Apple pasteboard adapter for `@exact/clipboard`.
/// Refuses calls after `destroy(sessionId:)` and unlinks every session temp spill file.
public final class ExactClipboardSession: ExactClipboardCoreSlice {
  public let packageId: String = "@exact/clipboard"
  public let sliceName: String = "core"
  public static let maxClipboardBytes: Int = 64 * 1024 * 1024

  private struct State: Sendable {
    var destroyed: Bool = false
    var tempFiles: [URL: UInt64] = [:]
  }

  private let lock: OSAllocatedUnfairLock<State>

  public init() {
    self.lock = OSAllocatedUnfairLock(initialState: State())
  }

  deinit {
    let urls = lock.withLock { state -> [URL] in
      state.destroyed = true
      let all = Array(state.tempFiles.keys)
      state.tempFiles.removeAll()
      return all
    }
    for url in urls {
      try? FileManager.default.removeItem(at: url)
    }
  }

  public func readText(context: CallContext, args _: ExactClipboard_ReadTextArgs) async throws
    -> ClipboardText
  {
    try admit("readText", context, needsActivation: true)
    #if os(tvOS)
      throw Self.noPasteboard
    #elseif canImport(UIKit)
      let text = await MainActor.run { UIPasteboard.general.string }
    #elseif canImport(AppKit)
      let text = await MainActor.run { NSPasteboard.general.string(forType: .string) }
    #else
      let text: String? = nil
    #endif
    #if !os(tvOS)
      if let text, text.utf8.count > Self.maxClipboardBytes {
        throw Self.tooLarge("clipboard text")
      }
      return ClipboardText(text: text)
    #endif
  }

  public func writeText(context: CallContext, args: ExactClipboard_WriteTextArgs) async throws {
    try admit("writeText", context, needsActivation: false)
    let text = args.text
    if text.utf8.count > Self.maxClipboardBytes {
      throw Self.tooLarge("clipboard text")
    }
    #if os(tvOS)
      throw Self.noPasteboard
    #elseif canImport(UIKit)
      await MainActor.run { UIPasteboard.general.string = text }
    #elseif canImport(AppKit)
      await MainActor.run {
        let pasteboard = NSPasteboard.general
        pasteboard.clearContents()
        pasteboard.setString(text, forType: .string)
      }
    #endif
  }

  /// Sanitizes through the shared Rust sanitizer and writes the result, answering it.
  public func writeHtml(context: CallContext, args: ExactClipboard_WriteHtmlArgs) async throws
    -> String
  {
    try admit("writeHtml", context, needsActivation: false)
    let raw = Array(args.html.utf8)
    if raw.count > Self.maxClipboardBytes {
      throw Self.tooLarge("clipboard HTML")
    }
    let clean: String
    switch exactClipboardSanitize(raw, with: exact_clipboard_sanitize_html) {
    case .success(let bytes):
      clean = String(decoding: bytes, as: UTF8.self)
    case .failure(let refusal) where refusal.code == "PAYLOAD_TOO_LARGE":
      throw Self.tooLarge("clipboard HTML")
    case .failure(let refusal):
      throw ModuleCallError.custom(code: "SANITIZE_FAILED", message: refusal.code)
    }
    #if os(tvOS)
      throw Self.noPasteboard
    #elseif canImport(UIKit)
      let data = Data(clean.utf8)
      await MainActor.run {
        UIPasteboard.general.setData(data, forPasteboardType: UTType.html.identifier)
      }
    #elseif canImport(AppKit)
      await MainActor.run {
        let pasteboard = NSPasteboard.general
        pasteboard.clearContents()
        pasteboard.setString(clean, forType: .html)
      }
    #endif
    #if !os(tvOS)
      return clean
    #endif
  }

  /// Sanitizes a PNG/APNG through the shared Rust sanitizer and writes the kept chunks.
  public func writePng(context: CallContext, args: ExactClipboard_WritePngArgs) async throws {
    try admit("writePng", context, needsActivation: false)
    if args.png.count > Self.maxClipboardBytes {
      throw Self.tooLarge("clipboard PNG")
    }
    let clean: Data
    switch exactClipboardSanitize(args.png, with: exact_clipboard_sanitize_png) {
    case .success(let bytes):
      clean = Data(bytes)
    case .failure(let refusal) where refusal.code == "PAYLOAD_TOO_LARGE":
      throw Self.tooLarge("clipboard PNG")
    case .failure(let refusal):
      throw ModuleCallError.custom(code: "INVALID_PNG", message: refusal.code)
    }
    #if os(tvOS)
      throw Self.noPasteboard
    #elseif canImport(UIKit)
      await MainActor.run {
        UIPasteboard.general.setData(clean, forPasteboardType: UTType.png.identifier)
      }
    #elseif canImport(AppKit)
      await MainActor.run {
        let pasteboard = NSPasteboard.general
        pasteboard.clearContents()
        pasteboard.setData(clean, forType: .png)
      }
    #endif
  }

  /// Tracks a session-scoped temporary spill file for TTL and `destroy` cleanup.
  public func trackTempFile(url: URL, expiresAtMs: UInt64) throws {
    try lock.withLock { state in
      if state.destroyed {
        throw Self.destroyedError
      }
      state.tempFiles[url] = expiresAtMs
    }
  }

  public func sweepExpiredTempFiles(nowMs: UInt64) -> Int {
    let expired: [URL] = lock.withLock { state in
      let urls = state.tempFiles.compactMap { $0.value <= nowMs ? $0.key : nil }
      for url in urls {
        state.tempFiles.removeValue(forKey: url)
      }
      return urls
    }
    for url in expired {
      try? FileManager.default.removeItem(at: url)
    }
    return expired.count
  }

  public func destroy(sessionId _: UInt64) async {
    let urls = lock.withLock { state -> [URL] in
      state.destroyed = true
      let all = Array(state.tempFiles.keys)
      state.tempFiles.removeAll()
      return all
    }
    for url in urls {
      try? FileManager.default.removeItem(at: url)
    }
  }

  /// The door's order: a destroyed session, user activation, then foreground.
  private func admit(_ operation: String, _ context: CallContext, needsActivation: Bool) throws {
    if lock.withLock({ $0.destroyed }) {
      throw Self.destroyedError
    }
    if needsActivation && !context.userActivation {
      throw ModuleCallError.custom(
        code: "USER_ACTIVATION_REQUIRED",
        message: "\(operation) requires an active user gesture"
      )
    }
    if !context.foreground {
      throw ModuleCallError.custom(
        code: "FOREGROUND_REQUIRED",
        message: "\(operation) requires foreground session state"
      )
    }
  }

  private static func tooLarge(_ what: String) -> ModuleCallError {
    .custom(code: "PAYLOAD_TOO_LARGE", message: "\(what) exceeds the 64 MiB cap")
  }

  private static let noPasteboard = ModuleCallError.declaredRefusal(
    reason: "tvOS has no system pasteboard"
  )

  private static let destroyedError = ModuleCallError.custom(
    code: "SESSION_DESTROYED",
    message: "@exact/clipboard session is destroyed"
  )
}
