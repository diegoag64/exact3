import UIKit
import ExactTransport
final class TransportOwner {
    let carrier: URLCarrier
    init(_ host: SessionView) {
        carrier=URLCarrier(session:host.session!,queue:.main,changed:{ [weak host] in host?.take() })
#if DEVELOPMENT
        carrier.origin=argument("--transport-origin") ?? ""
#endif
        carrier.install()
    }
    deinit { carrier.close() }
}
