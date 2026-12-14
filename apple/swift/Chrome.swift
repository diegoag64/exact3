import ObjectiveC
import UIKit

private final class ChromeBarCacheAssocKey {
  static let token = ChromeBarCacheAssocKey()
}

private struct ChromeBarItemKey: Equatable {
  let id: UInt32
  let flags: UInt32
  let spec: String
  let testId: String?
}

private struct ChromeBackKey: Equatable {
  let id: UInt32
  let testId: String?
  let disabled: Bool
}

private final class BoundBackItem: UIBarButtonItem {
  var guardAction: UIAction?
}

extension UINavigationItem {
  // UIKit synthesizes another Back button if backAction stays set while a
  // custom item hides the system button. Keep the guard on the visible item.
  var routeBackAction: UIAction? {
    get { (leftBarButtonItem as? BoundBackItem)?.guardAction ?? backAction }
    set {
      if let bound = leftBarButtonItem as? BoundBackItem {
        bound.guardAction = newValue
      } else {
        backAction = newValue
      }
    }
  }

  fileprivate func installLeadingItems(_ items: [UIBarButtonItem]) {
    let previous = leftBarButtonItem as? BoundBackItem
    let bound = items.first as? BoundBackItem
    let action = routeBackAction
    if let bound {
      bound.guardAction = action
      if backAction != nil { backAction = nil }
    }
    hidesBackButton = bound != nil
    leftItemsSupplementBackButton = bound == nil && !items.isEmpty
    leftBarButtonItems = items.isEmpty ? nil : items
    if previous != nil && bound == nil { backAction = action }
    previous?.guardAction = nil
  }
}

private struct ChromeBarSignature: Equatable {
  let back: ChromeBackKey?
  let leading: [ChromeBarItemKey]
  let trailing: [ChromeBarItemKey]
}

@MainActor
private final class ChromeBarCache {
  private struct Entry {
    weak var controller: UIViewController?
    var signature: ChromeBarSignature
  }
  struct BackBinding {
    weak var controller: UIViewController?
    var routeNode: UInt32
  }
  private var entries: [ObjectIdentifier: Entry] = [:]
  var itemsByNode: [UInt32: UIBarButtonItem] = [:]
  var routeOfItem: [UInt32: UInt32] = [:]
  var backByNode: [UInt32: BackBinding] = [:]

  func sharingButton(_ id: UInt32, window: UIWindow) -> (UIViewController, UIBarButtonItem)? {
    guard let item = itemsByNode[id] else { return nil }
    for entry in entries.values {
      guard let controller = entry.controller, controller.viewIfLoaded?.window === window,
        let nav = controller.navigationController, nav.topViewController === controller,
        !nav.isNavigationBarHidden
      else { continue }
      let bar = controller.navigationItem
      if bar.leftBarButtonItems?.contains(item) == true
        || bar.rightBarButtonItems?.contains(item) == true
      {
        return (controller, item)
      }
    }
    return nil
  }

  func signature(for controller: UIViewController) -> ChromeBarSignature? {
    guard let entry = entries[ObjectIdentifier(controller)], entry.controller === controller else {
      return nil
    }
    return entry.signature
  }

  func setSignature(_ sig: ChromeBarSignature, for controller: UIViewController) {
    entries[ObjectIdentifier(controller)] = Entry(controller: controller, signature: sig)
  }

  func removeSignature(for controller: UIViewController) -> ChromeBarSignature? {
    entries.removeValue(forKey: ObjectIdentifier(controller))?.signature
  }

  func prune(liveControllers: Set<ObjectIdentifier>, isLiveNode: (UInt32) -> Bool) {
    entries = entries.filter { key, entry in
      entry.controller != nil && liveControllers.contains(key)
    }
    for id in Array(itemsByNode.keys) where !isLiveNode(id) {
      itemsByNode.removeValue(forKey: id)
      routeOfItem.removeValue(forKey: id)
    }
    backByNode = backByNode.filter { id, binding in
      isLiveNode(id)
        && binding.controller.map { liveControllers.contains(ObjectIdentifier($0)) } == true
    }
  }

  private static func assocKey() -> UnsafeRawPointer {
    UnsafeRawPointer(Unmanaged.passUnretained(ChromeBarCacheAssocKey.token).toOpaque())
  }

  static func attached(to view: SessionView) -> ChromeBarCache? {
    objc_getAssociatedObject(view, assocKey()) as? ChromeBarCache
  }

  static func ensure(on view: SessionView) -> ChromeBarCache {
    if let existing = attached(to: view) { return existing }
    let cache = ChromeBarCache()
    objc_setAssociatedObject(view, assocKey(), cache, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return cache
  }
}

private func decodeChromeItemSpec(_ raw: String) -> (String, String, String) {
  let bytes = Array(raw.utf8)
  var pos = 0
  func readField() -> String {
    var len = 0
    let start = pos
    while pos < bytes.count, bytes[pos] >= 48, bytes[pos] <= 57 {
      len = len &* 10 &+ Int(bytes[pos] - 48)
      pos += 1
    }
    guard pos > start, pos < bytes.count, bytes[pos] == 58 else { return "" }
    pos += 1
    guard len >= 0, pos + len <= bytes.count else { return "" }
    let slice = bytes[pos..<(pos + len)]
    pos += len
    return String(decoding: slice, as: UTF8.self)
  }
  return (readField(), readField(), readField())
}

extension SessionView {
  func chrome(_ id: UInt32) -> ExactSceneChrome? { snapshot?.row(id, .chrome) }
  func chromeTitle(_ id: UInt32) -> String {
    guard let s = snapshot else { return "" }
    return stringBytes {
      exact_snapshot_side_text(s.raw, SceneTable.chrome.rawValue, UInt64(id), $0)
    }
  }
  func chromeRect(_ entry: ExactSceneEntry) -> CGRect {
    guard let c = controllers[entry.visit] else { return bounds }
    #if VIEWPORT
      if viewportCover { return c.view.bounds }
    #endif
    return chrome(entry.node)?.mode == 2 ? c.view.bounds : c.view.safeAreaLayoutGuide.layoutFrame
  }
  var nativeContentRect: CGRect? {
    if let rect = tabBarContentRectHook(self) { return rect }
    guard let outlet = viewportOutlet, let e = entryGroups()[outlet]?.last,
      let c = controllers[e.visit]
    else { return nil }
    let content = chromeRect(e)
    let whole = c.view.bounds
    // The viewport pays only the platform's insets. An authored outlet may occupy
    // part of the session; feeding its height back into layout shrinks it each turn.
    return bounds.inset(
      by: UIEdgeInsets(
        top: content.minY - whole.minY, left: content.minX - whole.minX,
        bottom: whole.maxY - content.maxY, right: whole.maxX - content.maxX))
  }
  func chromeItemSpec(_ id: UInt32) -> String {
    guard let s = snapshot else { return "" }
    return stringBytes {
      exact_snapshot_side_text(s.raw, SceneTable.chromeitem.rawValue, UInt64(id), $0)
    }
  }
  func chromeOwnsBackTestIdentifier(_ id: UInt32) -> Bool {
    ChromeBarCache.attached(to: self)?.backByNode[id]?.controller != nil
  }
  private func syncChromeBackBindings(for entries: [ExactSceneEntry]) -> Bool {
    let hidden =
      entries.last.flatMap { chrome($0.node) }.map { $0.bar == 2 } ?? (entries.count <= 1)
    #if TEST_IDENTIFIERS || BACK_GUARDS
      let cache = ChromeBarCache.ensure(on: self)
      var active = Set<UInt32>()
      if !hidden {
        for entry in entries.dropFirst() {
          guard let c = controllers[entry.visit], let row = chrome(entry.node),
            row.bar != 2, row.back != 0
          else { continue }
          active.insert(row.back)
          cache.backByNode[row.back] = ChromeBarCache.BackBinding(
            controller: c, routeNode: entry.node)
          #if TEST_IDENTIFIERS
            views[row.back]?.accessibilityIdentifier = nil
          #endif
        }
      }
      let routes = Set(entries.map(\.node))
      for (id, binding) in cache.backByNode
      where routes.contains(binding.routeNode) && !active.contains(id) {
        cache.backByNode.removeValue(forKey: id)
        #if TEST_IDENTIFIERS
          views[id]?.accessibilityIdentifier = testIdentifier(id)
        #endif
      }
    #endif
    return hidden
  }
  func sharingBarItem(_ id: UInt32, in window: UIWindow) -> (UIViewController, UIBarButtonItem)? {
    ChromeBarCache.attached(to: self)?.sharingButton(id, window: window)
  }
  var projectedBarItems: [UInt32: UIBarButtonItem] {
    ChromeBarCache.attached(to: self)?.itemsByNode ?? [:]
  }
  func updateChromeBarItemTestIdentifier(_ id: UInt32, _ identifier: String?) {
    guard let cache = ChromeBarCache.attached(to: self) else { return }
    let next = (identifier?.isEmpty == false) ? identifier : nil
    if let item = cache.itemsByNode[id], item.accessibilityIdentifier != next {
      item.accessibilityIdentifier = next
    }
    if let binding = cache.backByNode[id], let controller = binding.controller, let s = snapshot {
      applyChromeBarItems(
        controller, routeNode: binding.routeNode, chrome: chrome(binding.routeNode), in: s)
    }
  }
  private func applyChromeBarItems(
    _ controller: UIViewController, routeNode: UInt32, chrome: ExactSceneChrome?, in s: Snapshot
  ) {
    let cache = ChromeBarCache.ensure(on: self)
    let backKey: ChromeBackKey?
    #if TEST_IDENTIFIERS || BACK_GUARDS
      if let backNode = chrome?.back, cache.backByNode[backNode]?.controller === controller,
        let node = s.node(backNode)
      {
        #if TEST_IDENTIFIERS
          let identifier = testIdentifier(backNode).flatMap { $0.isEmpty ? nil : $0 }
        #else
          let identifier: String? = nil
        #endif
        let disabled = node.flags & SceneFlag.disabled != 0
        backKey =
          disabled || identifier != nil
          ? ChromeBackKey(id: backNode, testId: identifier, disabled: disabled) : nil
      } else {
        backKey = nil
      }
    #else
      backKey = nil
    #endif
    let hasHeader = chrome != nil && chrome?.bar != 2 && chrome?.header != 0
    guard hasHeader || backKey != nil else {
      if let old = cache.removeSignature(for: controller) {
        for item in old.leading + old.trailing {
          if cache.routeOfItem[item.id] == routeNode {
            cache.itemsByNode.removeValue(forKey: item.id)
            cache.routeOfItem.removeValue(forKey: item.id)
          }
        }
      }
      let item = controller.navigationItem
      if item.hidesBackButton || item.leftItemsSupplementBackButton
        || item.leftBarButtonItems != nil
      {
        item.installLeadingItems([])
      }
      if controller.navigationItem.rightBarButtonItems != nil {
        controller.navigationItem.rightBarButtonItems = nil
      }
      return
    }
    var leadingRows: [(UInt32, ExactSceneChromeItem)] = []
    var trailingRows: [(UInt32, ExactSceneChromeItem)] = []
    if let chrome, hasHeader {
      var stack = Array(s.children(chrome.header).reversed())
      var seen = Set<UInt32>()
      while let id = stack.popLast() {
        guard seen.insert(id).inserted else { continue }
        if let item: ExactSceneChromeItem = s.row(id, .chromeitem),
          item.route == routeNode, item.header == chrome.header
        {
          if s.node(id)?.kind == SceneKind.field.rawValue { continue }
          if (item.flags & 1) != 0 {
            trailingRows.append((id, item))
          } else {
            leadingRows.append((id, item))
          }
          continue
        }
        stack.append(contentsOf: s.children(id).reversed())
      }
      leadingRows.sort { $0.1.ordinal < $1.1.ordinal }
      trailingRows.sort { $0.1.ordinal < $1.1.ordinal }
    }
    func itemKey(_ id: UInt32, _ row: ExactSceneChromeItem) -> ChromeBarItemKey {
      #if TEST_IDENTIFIERS
        let tid = testIdentifier(id)
      #else
        let tid: String? = nil
      #endif
      return ChromeBarItemKey(
        id: id, flags: row.flags, spec: chromeItemSpec(id),
        testId: (tid?.isEmpty == false) ? tid : nil)
    }
    let sig = ChromeBarSignature(
      back: backKey,
      leading: leadingRows.map { itemKey($0.0, $0.1) },
      trailing: trailingRows.map { itemKey($0.0, $0.1) })
    guard cache.signature(for: controller) != sig else { return }
    if let old = cache.signature(for: controller) {
      for item in old.leading + old.trailing {
        if cache.routeOfItem[item.id] == routeNode {
          cache.itemsByNode.removeValue(forKey: item.id)
          cache.routeOfItem.removeValue(forKey: item.id)
        }
      }
    }
    cache.setSignature(sig, for: controller)
    func makeBarItem(_ item: ChromeBarItemKey) -> UIBarButtonItem {
      let id = item.id
      let (title, symbol, label) = decodeChromeItemSpec(item.spec)
      let image = symbolImage(symbol, points: 22)
      let action = UIAction(title: image == nil ? title : "", image: image) { [weak self] _ in
        guard let self, let snap = self.snapshot, let node = snap.node(id),
          snap.acceptsTarget(node.node, generation: node.generation)
        else { return }
        self.dispatchPress(node.node, generation: node.generation, snapshot: snap)
      }
      let barButton = UIBarButtonItem(primaryAction: action)
      if let menu = barMenu(self, id, barButton) {
        barButton.primaryAction = nil
        barButton.title = image == nil ? title : nil
        barButton.image = image
        barButton.menu = menu
      }
      if image == nil && title.isEmpty && !label.isEmpty {
        barButton.title = label
      }
      barButton.isEnabled = (item.flags & (1 << 1)) == 0
      let a11yLabel = !label.isEmpty ? label : title
      if !a11yLabel.isEmpty {
        barButton.accessibilityLabel = a11yLabel
      }
      if let testId = item.testId {
        barButton.accessibilityIdentifier = testId
      }
      projectChromeBadge(self, id, barButton)
      cache.itemsByNode[id] = barButton
      cache.routeOfItem[id] = routeNode
      return barButton
    }
    var leftItems: [UIBarButtonItem] = []
    if let back = sig.back {
      let backButton = BoundBackItem()
      backButton.primaryAction = UIAction(title: "", image: UIImage(systemName: "chevron.backward"))
      {
        [weak controller, weak backButton] _ in
        guard let controller, let backButton, backButton.isEnabled,
          controller.navigationItem.leftBarButtonItem === backButton,
          controller.navigationController?.topViewController === controller
        else { return }
        if let backAction = backButton.guardAction {
          backAction.performWithSender(nil, target: nil)
        } else {
          controller.navigationController?.popViewController(animated: true)
        }
      }
      backButton.isEnabled = !back.disabled
      backButton.accessibilityLabel = "Back"
      backButton.accessibilityIdentifier = back.testId
      leftItems.append(backButton)
    }
    leftItems.append(contentsOf: sig.leading.map { makeBarItem($0) })
    controller.navigationItem.installLeadingItems(leftItems)
    // UIKit places rightBarButtonItems right-to-left (index 0 at the trailing edge),
    // so reverse authored left-to-right trailing order to preserve visual order.
    controller.navigationItem.rightBarButtonItems =
      sig.trailing.isEmpty ? nil : sig.trailing.reversed().map { makeBarItem($0) }
  }
  func applyModalChrome() {
    guard let s = snapshot else { return }
    for modalGroup in modalEntryGroups() {
      guard let nav = modals.navigation[modalGroup.group] else { continue }
      applyPanelChrome(nav, modalGroup.entries, s, group: modalGroup.group)
    }
    if let (nav, entry) = inspectorChrome(self) {
      applyPanelChrome(nav, [entry], s)
    }
    scheduleModalBoundsSyncHook(self)
  }
  private func applyPanelChrome(
    _ nav: UINavigationController, _ entries: [ExactSceneEntry], _ s: Snapshot,
    group: UInt32? = nil
  ) {
    let hidden = syncChromeBackBindings(for: entries)
    nav.navigationBar.prefersLargeTitles = entries.contains {
      chrome($0.node)?.large == 1
    }
    for entry in entries {
      guard let c = controllers[entry.visit] else { continue }
      let r = chrome(entry.node)
      c.title = chromeTitle(entry.node)
      c.navigationItem.largeTitleDisplayMode = r?.large == 1 ? .always : .never
      let scroll = r.flatMap { $0.scroll != 0 ? views[$0.scroll] as? UIScrollView : nil }
      c.setContentScrollView(scroll, for: .top)
      if r?.mode == 2 {
        let clear = UINavigationBarAppearance()
        clear.configureWithTransparentBackground()
        c.navigationItem.scrollEdgeAppearance = clear
        c.navigationItem.compactScrollEdgeAppearance = clear
      } else {
        c.navigationItem.scrollEdgeAppearance = nil
        c.navigationItem.compactScrollEdgeAppearance = nil
      }
      applyChromeBarItems(c, routeNode: entry.node, chrome: r, in: s)
    }
    if let group, deferPendingModalBarHidden(self, group: group, hidden: hidden) { return }
    nav.setNavigationBarHidden(hidden, animated: false)
    nav.view.layoutIfNeeded()
  }
  func applyNavigationChrome(
    changed: Bool, coverage: Set<UInt32>, itemRoutes: Set<UInt32> = [], gates: Set<UInt32> = [],
    nodesRemoved: Bool = false
  ) {
    guard let s = snapshot else { return }
    if !changed, !gates.isEmpty, let cache = ChromeBarCache.attached(to: self),
      !cache.backByNode.isEmpty
    {
      for node in gates {
        guard let binding = cache.backByNode[node], !itemRoutes.contains(binding.routeNode),
          let controller = binding.controller
        else { continue }
        applyChromeBarItems(
          controller, routeNode: binding.routeNode, chrome: chrome(binding.routeNode), in: s)
      }
    }
    for (outlet, group) in changed ? entryGroups() : [:] {
      var byColumn: [UInt32: [ExactSceneEntry]] = [:]
      for entry in group { byColumn[entry.column, default: []].append(entry) }
      for (col, colGroup) in byColumn {
        guard let nav = (col == 0 ? navigation[outlet] : splitColumnNav(outlet, col)) else {
          continue
        }
        let hidden = syncChromeBackBindings(for: colGroup)
        nav.navigationBar.prefersLargeTitles = colGroup.contains { chrome($0.node)?.large == 1 }
        for entry in colGroup {
          guard let c = controllers[entry.visit] else { continue }
          worked("chrome", entry.node)
          let r = chrome(entry.node)
          c.title = chromeTitle(entry.node)
          c.navigationItem.largeTitleDisplayMode = r?.large == 1 ? .always : .never
          let zeroIsView = allowZeroScrollSeed()
          let scroll = r.flatMap {
            $0.scroll != 0 || zeroIsView ? views[$0.scroll] as? UIScrollView : nil
          }
          c.setContentScrollView(scroll, for: .top)
          if r?.mode == 2 {
            let clear = UINavigationBarAppearance()
            clear.configureWithTransparentBackground()
            c.navigationItem.scrollEdgeAppearance = clear
            c.navigationItem.compactScrollEdgeAppearance = clear
          } else {
            c.navigationItem.scrollEdgeAppearance = nil
            c.navigationItem.compactScrollEdgeAppearance = nil
          }
          applyChromeBarItems(c, routeNode: entry.node, chrome: r, in: s)
        }
        if col != 0 || !deferPendingNavigationBarHidden(self, outlet: outlet, hidden: hidden) {
          nav.setNavigationBarHidden(hidden, animated: false)
          nav.view.layoutIfNeeded()
        }
      }
    }
    if changed {
      applyModalChrome()
    } else if !itemRoutes.isEmpty {
      for (_, group) in entryGroups() {
        for entry in group where itemRoutes.contains(entry.node) {
          guard let c = controllers[entry.visit] else { continue }
          applyChromeBarItems(c, routeNode: entry.node, chrome: chrome(entry.node), in: s)
        }
      }
      if let (nav, entry) = inspectorChrome(self), itemRoutes.contains(entry.node),
        let c = nav.topViewController
      {
        applyChromeBarItems(c, routeNode: entry.node, chrome: chrome(entry.node), in: s)
      }
      for modalGroup in modalEntryGroups() {
        for entry in modalGroup.entries where itemRoutes.contains(entry.node) {
          guard let c = controllers[entry.visit] else { continue }
          applyChromeBarItems(c, routeNode: entry.node, chrome: chrome(entry.node), in: s)
        }
      }
    }
    for id in coverage {
      guard let view = views[id] else { continue }
      let row: ExactSceneCovered? = s.row(id, .covered)
      worked("visibility", id)
      let hidden = row?.whole == 1
      if view.isHidden != hidden { view.isHidden = hidden }
    }
    if changed || nodesRemoved, let cache = ChromeBarCache.attached(to: self) {
      cache.prune(
        liveControllers: Set(controllers.values.map(ObjectIdentifier.init)),
        isLiveNode: { s.node($0) != nil })
    }
  }
}
@inline(__always)
private func tabBarContentRectHook<T: UIView>(_: T) -> CGRect? { nil }
@inline(__always)
private func scheduleModalBoundsSyncHook<T: UIView>(_: T) {}
@inline(__always)
private func inspectorChrome<T: UIView>(_: T) -> (UINavigationController, ExactSceneEntry)? { nil }
@inline(__always)
private func deferPendingNavigationBarHidden<T: UIView>(_: T, outlet: UInt32, hidden: Bool) -> Bool
{ false }
@inline(__always)
private func deferPendingModalBarHidden<T: UIView>(_: T, group: UInt32, hidden: Bool) -> Bool {
  false
}
