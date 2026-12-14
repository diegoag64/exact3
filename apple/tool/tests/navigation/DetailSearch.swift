import UIKit

struct ExactSceneEntry {
  var node: UInt32 = 10
  var visit: UInt64 = 1
  var column: UInt32 = 0
  let outlet: UInt32 = 1
  let modal_group = 0
}

struct ExactContentOwnerId {
  let node: UInt32
  let generation: UInt32
}

struct ExactSceneChrome { let header: UInt32 = 11 }
struct ExactSceneChromeItem {
  let route: UInt32 = 10
  let flags = 4
  let results: UInt32
}
enum Table { case chrome, chromeitem }
final class Snapshot {
  var entries = [ExactSceneEntry()]
  var target: UInt32 = 20
  var generation: UInt32 = 1
  func children(_ id: UInt32) -> [UInt32] { [12] }
  func node(_ id: UInt32) -> ExactContentOwnerId? {
    ExactContentOwnerId(node: id, generation: generation)
  }
  func row<T>(_ id: UInt32, _ table: Table) -> T? {
    if table == .chrome { return ExactSceneChrome() as? T }
    return ExactSceneChromeItem(results: target) as? T
  }
}

enum FoldHost {
  static func columnFrames(session: UnsafeMutableRawPointer?, activeCols: [UInt32], height: CGFloat)
    -> [CGRect]
  {
    if height > 700 { return [] }
    return [
      CGRect(x: 0, y: 0, width: 320, height: height),
      CGRect(x: 320, y: 0, width: 480, height: height),
    ]
  }
}

func exact_session_update_owner(
  _ s: UnsafeMutableRawPointer, _ id: ExactContentOwnerId, _ sample: UnsafeRawPointer?
) -> Int32 { 0 }

final class SessionView: UIView {
  var snapshot: Snapshot?
  var session: UnsafeMutableRawPointer?
  let owner = UIViewController()
  var controllers = [UInt64: UIViewController]()
  var navigation = [UInt32: UINavigationController]()
  var views = [UInt32: UIView]()
  func hostViewController() -> UIViewController? { owner }
  func splitColumnNav(_ id: UInt32, _ col: UInt32) -> UINavigationController? { nil }
  func take() {}
  func reportContentOwner(
    _ view: UIView, rect: CGRect, node: UInt32, generation: UInt32, session: UnsafeMutableRawPointer
  ) {}
  func layoutEntries() { layoutSearchPanes(self) }
}

final class Search: UISearchController {
  override var isActive: Bool {
    get { true }
    set {}
  }
}

@main
enum Probe {
  @MainActor static func main() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 800, height: 600))
    let scene = Snapshot()
    host.snapshot = scene
    let source = UIViewController()
    let search = Search(searchResultsController: nil)
    source.navigationItem.searchController = search
    host.controllers[1] = source
    host.navigation[1] = UINavigationController(rootViewController: source)
    func bind() {
      var geometry = [UInt32]()
      bindSearchPanes(host, scene, &geometry)
    }
    bind()
    precondition(resultParent(host, 20)?.isHidden == false)
    let detail = ExactSceneEntry(node: 40, visit: 2, column: 1)
    scene.entries.append(detail)
    bind()
    precondition(resultParent(host, 20)?.isHidden == true)
    scene.target = 21
    bind()
    precondition(resultParent(host, 21)?.isHidden == true, "replacement covered a push")
    scene.generation += 1
    precondition(replacedSearchRoot(host, scene))
    bind()
    precondition(!replacedSearchRoot(host, scene))
    precondition(resultParent(host, 21)?.isHidden == true, "generation change covered a push")
    scene.target = 0
    bind()
    scene.target = 21
    scene.generation += 1
    bind()
    precondition(resultParent(host, 21)?.isHidden == true, "remount covered a push")
    scene.entries.removeLast()
    bind()
    precondition(resultParent(host, 21)?.isHidden == false, "Back did not uncover the replacement")
    scene.entries.append(detail)
    bind()
    revealSearchResults(host, search.searchBar)
    precondition(resultParent(host, 21)?.isHidden == false, "editing did not reveal results")
    let sidebar = UIView(frame: source.view.bounds)
    sidebar.layer.zPosition = 3
    source.view.addSubview(sidebar)
    host.frame.size = CGSize(width: 400, height: 800)
    host.layoutEntries()
    let results = resultParent(host, 21)!
    precondition(results.superview === source.view && !results.isHidden)
    precondition(results.layer.zPosition >= sidebar.layer.zPosition, "sidebar covers results")
    precondition(source.view.subviews.last === results)
    sidebar.layer.zPosition = 5
    host.layoutEntries()
    precondition(results.layer.zPosition == 5, "sidebar changed paint order")
    host.frame.size = CGSize(width: 800, height: 600)
    host.layoutEntries()
    precondition(resultParent(host, 21) === results && results.superview === host)
    precondition(results.layer.zPosition == 0, "compact rank leaked into detail")
    print("Search replacement passed")
  }
}
