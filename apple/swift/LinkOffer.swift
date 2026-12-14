import Foundation

struct LocalLinkTransfer {
  let type: String
  let data: String
}

struct LinkOffer {
  let plain: String
  let html: Data
  let localTransfer: LocalLinkTransfer?

  init?(_ scene: Snapshot, _ id: UInt32) {
    guard let offer: ExactSceneDragOffer = scene.row(id, .dragoffer)
    else { return nil }
    var count = 0
    guard
      let base = exact_snapshot_side_text(
        scene.raw, SceneTable.dragoffer.rawValue, UInt64(id), &count)
    else { return nil }
    let bytes = UnsafeBufferPointer(start: base, count: count)
    let (a, b, c) = (Int(offer.plain_end), Int(offer.html_end), Int(offer.type_end))
    guard a <= b, b <= c, c <= count, b > 0,
      let plain = String(bytes: bytes[..<a], encoding: .utf8),
      let type = String(bytes: bytes[b..<c], encoding: .utf8),
      let data = String(bytes: bytes[c...], encoding: .utf8)
    else { return nil }
    // Providers outlive the originating node and the borrowed scene bytes.
    self.plain = plain
    html = Data(bytes[a..<b])
    localTransfer = type.isEmpty ? nil : LocalLinkTransfer(type: type, data: data)
  }
}
