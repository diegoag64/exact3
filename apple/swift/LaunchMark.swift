import UIKit

// An observed device build's report of one launch. No other build compiles this file.
enum LaunchMark {
  // A first revision is there to mark: applied, not refused, and with text in the window.
  static func presents(revision: UInt64, views: [UIView], refused: Bool) -> Bool {
    revision > 0 && !refused && views.contains(where: shows)
  }
  // A label with text is in a window's hierarchy, with an area inside that window.
  static func shows(_ view: UIView) -> Bool {
    guard let label = view as? UILabel, let text = label.text, !text.isEmpty,
      let window = label.window
    else { return false }
    let frame = label.convert(label.bounds, to: window)
    return !frame.isEmpty && window.bounds.contains(frame)
  }
  // Prints the mark as one line, and returns the status the app ends itself with. A launch
  // that presented nothing prints no mark and ends with an error.
  static func report(_ mark: [String: Any]?, on console: FileHandle) -> Int32 {
    guard let mark else { return EXIT_FAILURE }
    do {
      let bytes = try JSONSerialization.data(
        withJSONObject: mark, options: [.sortedKeys, .withoutEscapingSlashes])
      try console.write(contentsOf: Data("exact-launch-mark ".utf8) + bytes + Data("\n".utf8))
      return EXIT_SUCCESS
    } catch { return EXIT_FAILURE }
  }
}
