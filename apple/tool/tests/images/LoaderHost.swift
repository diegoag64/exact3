import UIKit

// The shared registry needs these types to compile its other hooks.
enum ScreenController {}
enum Revision {}
enum ExactSceneNode {}
enum Snapshot {
  func subtree(_: [UInt32]) -> [UInt32] { switch self {} }
}
enum SessionView {
  var snapshot: Snapshot? { switch self {} }
}
