import UIKit
import UniformTypeIdentifiers

@MainActor
private final class LinkDrag: UIDragInteraction {
  let id: UInt32
  let generation: UInt32

  init(_ host: SessionView, _ node: ExactSceneNode) {
    id = node.node
    generation = node.generation
    super.init(delegate: host)
    isEnabled = true
  }
}

@MainActor
func bindDragLink(_ host: SessionView, _ view: UIView, _ node: ExactSceneNode?) {
  guard view is UIControl else { return }
  let current = view.interactions.first { $0 is LinkDrag } as? LinkDrag
  guard let node, let scene = host.snapshot,
    scene.row(node.node, .dragoffer) as ExactSceneDragOffer? != nil
  else {
    if let current { view.removeInteraction(current) }
    return
  }
  if let current {
    if current.id == node.node && current.generation == node.generation && current.delegate === host
    {
      return
    }
    view.removeInteraction(current)
  }
  view.addInteraction(LinkDrag(host, node))
}

extension SessionView: UIDragInteractionDelegate {
  func dragInteraction(
    _ interaction: UIDragInteraction, itemsForBeginning session: UIDragSession
  ) -> [UIDragItem] {
    guard let window = interaction.view?.window,
      let item = linkDragItem(interaction, at: session.location(in: window))
    else { return [] }
    return [item]
  }

  func linkDragItem(_ interaction: UIDragInteraction, at point: CGPoint) -> UIDragItem? {
    guard let drag = interaction as? LinkDrag,
      linkAtPoint(drag.view, point, drag.id, drag.generation) != nil, let scene = snapshot,
      let offer = LinkOffer(scene, drag.id)
    else { return nil }
    let plain = offer.plain
    let html = offer.html
    let provider = plain.isEmpty ? NSItemProvider() : NSItemProvider(object: plain as NSString)
    if !html.isEmpty {
      provider.registerDataRepresentation(
        forTypeIdentifier: UTType.html.identifier, visibility: .all
      ) { done in
        done(html, nil)
        return nil
      }
    }
    let item = UIDragItem(itemProvider: provider)
    item.localObject = offer.localTransfer
    return item
  }
}
