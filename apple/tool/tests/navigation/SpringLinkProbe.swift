import UIKit
import UniformTypeIdentifiers

struct ExactSceneDragOffer {
  var plain_end: UInt32 = 3
  var html_end: UInt32 = 11
  var type_end: UInt32 = 15
}
enum SceneTable: UInt32 { case dragoffer }
func exact_snapshot_side_text(_ scene: Snapshot, _ table: UInt32, _ id: UInt64, _ count: inout Int)
  -> UnsafePointer<UInt8>?
{
  precondition(table == SceneTable.dragoffer.rawValue && id == 9)
  count = scene.bytes.length
  return scene.bytes.bytes.assumingMemoryBound(to: UInt8.self)
}

enum SceneFlag { static let disabled: UInt32 = 2 }
enum Table { case href }
struct ExactSceneNode {
  let node: UInt32 = 9
  var generation: UInt32 = 1
  var flags: UInt32 = 0
}
struct ExactSceneHref {
  var springload: UInt32 = 1
  var external: UInt32 = 0
}
final class Snapshot {
  var raw: Snapshot { self }
  var bytes = Data("山<b>A</b>type42".utf8) as NSData
  var offer: ExactSceneDragOffer? = ExactSceneDragOffer()
  func row(_ id: UInt32, _ table: SceneTable) -> ExactSceneDragOffer? { offer }
  var link = ExactSceneHref()
  var published = ExactSceneNode()
  var path = "/first"
  var covered = false
  func row(_ id: UInt32, _ table: Table) -> ExactSceneHref? { link }
  func node(_ id: UInt32) -> ExactSceneNode? { published }
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool {
    id == published.node && generation == published.generation
  }
  func inert(_ id: UInt32) -> Bool { covered }
  func hrefValue(_ id: UInt32) -> String { path }
}
final class SessionView: UIView {
  var snapshot: Snapshot?
  var views: [UInt32: UIView] = [:]
  var presses = 0
  func followHref(_ id: UInt32) -> Bool {
    precondition(id == 9)
    presses += 1
    return true
  }
}

@main
enum Probe {
  @MainActor static func main() {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 350, height: 600))
    let host = SessionView(frame: window.bounds)
    window.addSubview(host)
    window.isHidden = false
    let scroll = UIScrollView(frame: host.bounds.insetBy(dx: 0, dy: 60))
    scroll.contentSize = CGSize(width: 350, height: 1000)
    host.addSubview(scroll)
    let control = UIControl(frame: CGRect(x: 20, y: 40, width: 200, height: 80))
    let scene = Snapshot()
    host.snapshot = scene
    host.views[9] = control
    scroll.addSubview(control)
    let unrelated = UISpringLoadedInteraction { _, _ in }
    control.addInteraction(unrelated)
    func bind() { bindSpringLink(host, control, scene.published) }
    func installed() -> UISpringLoadedInteraction? {
      control.interactions.compactMap { $0 as? UISpringLoadedInteraction }
        .first { $0.interactionBehavior is SpringLink }
    }
    bind()
    let interaction = installed()!
    let behavior = interaction.interactionBehavior as! SpringLink
    bind()
    precondition(installed() === interaction)
    let point = CGPoint(x: 70, y: 140)
    func activate() { behavior.activate(interaction, at: point) }
    activate()
    precondition(host.presses == 1)
    control.isUserInteractionEnabled = false
    activate()
    control.isUserInteractionEnabled = true
    scroll.contentOffset.y = 120
    activate()
    scroll.contentOffset.y = 0
    let overlay = UIView(frame: host.bounds)
    host.addSubview(overlay)
    activate()
    overlay.removeFromSuperview()
    scene.covered = true
    activate()
    scene.covered = false
    scene.published.flags = SceneFlag.disabled
    activate()
    scene.published.flags = 0
    scene.published.generation += 1
    activate()
    scene.published.generation -= 1
    scene.path = "/second"
    activate()
    bind()
    precondition(installed() !== interaction)
    scene.path = "/first"
    activate()
    precondition(host.presses == 1)
    scene.path = "/caf\u{e9}"
    bind()
    let first = installed()!
    let firstBinding = first.interactionBehavior as! SpringLink
    scene.path = "/cafe\u{301}"
    firstBinding.activate(first, at: point)
    precondition(host.presses == 1, "a different UTF-8 path inherited activation")
    bind()
    precondition(installed() !== first)
    scene.link.springload = 0
    bind()
    precondition(installed() == nil)
    scene.link.springload = 1
    bind()
    precondition(installed() != nil)
    bindSpringLink(host, control, nil)
    precondition(installed() == nil && unrelated.view === control)
    func bindLift() { bindDragLink(host, control, scene.published) }
    bindLift()
    let lift = control.interactions.compactMap { $0 as? UIDragInteraction }.first!
    bindLift()
    precondition(lift.isEnabled && lift.view === control)
    func item() -> UIDragItem? { host.linkDragItem(lift, at: point) }
    let held = item()!
    scene.covered = true
    precondition(item() == nil)
    scene.covered = false
    scene.offer?.html_end = 99
    precondition(item() == nil)
    scene.offer = ExactSceneDragOffer()
    scroll.contentOffset.y = 120
    precondition(item() == nil)
    scroll.contentOffset.y = 0
    scene.published.generation += 1
    precondition(item() == nil)
    bindLift()
    precondition(lift.view == nil)
    scene.offer = nil
    scene.bytes = NSData()
    bindLift()
    precondition(!control.interactions.contains { $0 is UIDragInteraction })
    precondition((held.localObject as? LocalLinkTransfer)?.data == "42")
    let provider = held.itemProvider
    precondition(provider.hasItemConformingToTypeIdentifier(UTType.plainText.identifier))
    precondition(!provider.registeredTypeIdentifiers.contains("type"))
    var received: Data?
    provider.loadDataRepresentation(forTypeIdentifier: UTType.html.identifier) { bytes, _ in
      DispatchQueue.main.async { received = bytes }
    }
    let deadline = Date(timeIntervalSinceNow: 3)
    while received == nil && Date() < deadline {
      RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01))
    }
    precondition(received == Data("<b>A</b>".utf8))
    print("Spring link passed")
  }
}
