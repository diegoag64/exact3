import UIKit

/// Instance-owned Apple multi-window host (`LLP 1212.000` D1, D3, D4; `P12`).
@MainActor
final class WindowHost {
  static let restoreActivityType = "exact.window.restore"
  var webpageOrigin: URL? =
    (Bundle.main.object(forInfoDictionaryKey: "ExactWebpageOrigin") as? String)
    .flatMap(URL.init(string:))
  var committedWebpageURL: String?
  var committedTargetId: String?
  private var originSynced = false

  private func decodeUTF8(_ ptr: UnsafePointer<UInt8>?, _ len: Int) -> String? {
    guard let ptr, len > 0 else { return nil }
    return String(decoding: UnsafeBufferPointer(start: ptr, count: len), as: UTF8.self)
  }

  func publishActivity(_ view: SessionView) {
    guard let session = view.session else { return }
    if !originSynced {
      originSynced = true
      webpageOrigin?.absoluteString.utf8.withContiguousStorageIfAvailable {
        exact_session_set_webpage_origin(session, $0.baseAddress, $0.count)
      }
    }
    let canonical = view.stringBytes { exact_session_url(session, $0) }
    let targetId = view.stringBytes { exact_session_target_id(session, $0) }
    let target = targetId.isEmpty ? nil : targetId
    guard !canonical.isEmpty, canonical != committedWebpageURL || target != committedTargetId
    else { return }
    committedWebpageURL = canonical
    committedTargetId = target
    if let scene = view.window?.windowScene {
      let conditions = UISceneActivationConditions()
      if let target {
        conditions.prefersToActivateForTargetContentIdentifierPredicate = NSPredicate(
          format: "self == %@", target)
      }
      scene.activationConditions = conditions
    }
    guard let url = URL(string: canonical, relativeTo: webpageOrigin)?.absoluteURL,
      let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https"
    else { return }
    let activity = NSUserActivity(activityType: NSUserActivityTypeBrowsingWeb)
    activity.webpageURL = url
    if let target { activity.targetContentIdentifier = target }
    (view.hostViewController() ?? view).userActivity = activity
  }

  func drainIntents(_ view: SessionView) {
    guard let session = view.session else { return }
    while true {
      var uPtr: UnsafePointer<UInt8>?
      var tPtr: UnsafePointer<UInt8>?
      var uLen = 0
      var tLen = 0
      var flag = false
      var epoch: UInt64 = 0
      let kind = exact_session_take_window_intent(
        session, &uPtr, &uLen, &tPtr, &tLen, &flag, &epoch)
      if kind == 0 { break }
      if kind == 1, let url = decodeUTF8(uPtr, uLen) {
        if UIApplication.shared.supportsMultipleScenes {
          let activity = NSUserActivity(activityType: NSUserActivityTypeBrowsingWeb)
          activity.userInfo = ["exactUrl": url, "reuse": flag, "epoch": epoch]
          activity.webpageURL = URL(string: url, relativeTo: webpageOrigin)?.absoluteURL
          if flag, let target = decodeUTF8(tPtr, tLen) { activity.targetContentIdentifier = target }
          UIApplication.shared.requestSceneSessionActivation(
            nil, userActivity: activity, options: nil, errorHandler: nil)
        } else {
          url.utf8.withContiguousStorageIfAvailable {
            _ = exact_session_open(session, $0.baseAddress, $0.count)
          }
          view.take()
        }
      } else if kind == 2, UIApplication.shared.supportsMultipleScenes,
        let sceneSession = view.window?.windowScene?.session
      {
        UIApplication.shared.requestSceneSessionDestruction(
          sceneSession, options: nil, errorHandler: nil)
      }
    }
  }

  func syncAuthFence(_ view: SessionView) {
    guard let session = view.session, exact_session_sync_auth_fence(session) else { return }
    drainIntents(view)
    view.take()
  }

  func exportRestorationActivity(_ view: SessionView) -> NSUserActivity? {
    guard let session = view.session else { return nil }
    var len = 0
    guard let ptr = exact_session_export_nav(session, &len), len > 0 else { return nil }
    let activity = NSUserActivity(activityType: Self.restoreActivityType)
    activity.userInfo = ["nav": Data(bytes: ptr, count: len)]
    if let target = committedTargetId { activity.targetContentIdentifier = target }
    return activity
  }

  func restoreActivity(_ view: SessionView, _ activity: NSUserActivity) -> Bool {
    guard let session = view.session,
      let data = activity.userInfo?["nav"] as? Data, !data.isEmpty
    else { return false }
    let ok = data.withUnsafeBytes {
      guard let base = $0.bindMemory(to: UInt8.self).baseAddress else { return false }
      return exact_session_restore_nav(session, base, data.count)
    }
    if ok { view.take() }
    return ok
  }
}
