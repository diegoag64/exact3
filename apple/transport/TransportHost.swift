import ExactTransport
import UIKit

final class TransportOwner {
  let carrier: URLCarrier
  init(_ carrier: URLCarrier) { self.carrier = carrier }
  init?(_ host: SessionView) {
    guard let session = host.session else { return nil }
    carrier = URLCarrier(session: session, queue: .main, changed: { [weak host] in host?.take() })
    #if DEVELOPMENT
      carrier.origin = argument("--transport-origin") ?? ""
    #endif
    carrier.install()
  }
  func close() { carrier.close() }
  deinit { carrier.close() }
}
extension SessionView {
  func installTransport() {
    transport?.close()
    transport = TransportOwner(self)
  }
}
