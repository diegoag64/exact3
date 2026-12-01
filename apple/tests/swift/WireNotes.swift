import ExactTransport
import UIKit

// The outside driver releases sockets at these same slice checkpoints.
final class WireNotes {
  let host: SessionView, carrier: URLCarrier
  var labels: [UInt64: String] = [:], released = 0, cancelled = 0, delivered = 0
  let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
  init(_ host: SessionView, _ origin: String) {
    self.host = host
    #if TRANSPORT
      let owner = TransportOwner()
      host.installTransport(owner)
      carrier = owner.carrier
    #else
      guard let session = host.session else {
        preconditionFailure("wire notes requires a booted session")
      }
      carrier = URLCarrier(session: session, queue: .main, changed: { [weak host] in host?.take() })
      carrier.install()
    #endif
    carrier.origin = origin
  }
  deinit { carrier.close() }
  func drive(_ step: [String: Any], _ index: Int, _ done: @escaping ([String: Any]) -> Void) {
    if let url = step["open"] as? String {
      let data = Data(url.utf8)
      _ = data.withUnsafeBytes {
        exact_session_open(host.session!, $0.bindMemory(to: UInt8.self).baseAddress, $0.count)
      }
    }
    carrier.pump()
    let work = Array(carrier.released.dropFirst(released))
    let wanted = step["work"] as? [[String: Any]] ?? []
    guard work.count == wanted.count else {
      done(["error": "wire released \(work.count), expected \(wanted.count)"])
      return
    }
    for (w, e) in zip(work, wanted) {
      guard w["method"] as? String == e["method"] as? String,
        w["url"] as? String == e["url"] as? String
      else {
        done(["error": "wire request differs from slice"])
        return
      }
      let capability = w["capability"] as! [String: Any]
      labels[(capability["ticket"] as! NSNumber).uint64Value] = e["label"] as? String
    }
    released = carrier.released.count
    let aborted = carrier.cancelled.dropFirst(cancelled).map { labels[$0]! }.sorted()
    cancelled = carrier.cancelled.count
    do {
      try JSONSerialization.data(withJSONObject: ["step": index]).write(
        to: documents.appendingPathComponent("wire-step.json"), options: .atomic)
    } catch {
      done(["error": "write wire checkpoint: \(error)"])
      return
    }
    let until = Date().addingTimeInterval(10)
    func inspect() {
      let empty = Data("{}".utf8)
      let value = empty.withUnsafeBytes { b in
        stringBytes {
          exact_session_drive(host.session!, b.bindMemory(to: UInt8.self).baseAddress, b.count, $0)
        }
      }
      var result =
        (try? JSONSerialization.jsonObject(with: Data(value.utf8))) as? [String: Any] ?? [
          "error": "wire inspection returned no record"
        ]
      result["cancelled"] = aborted
      if step["reply"] != nil {
        result["delivery"] =
          carrier.deliveries.count > delivered ? carrier.deliveries.last! : "Ignored"
      }
      delivered = carrier.deliveries.count
      result["wireDeliveries"] = delivered
      done(result)
    }
    func poll() {
      let ack = documents.appendingPathComponent("wire-continue.json")
      if let data = try? Data(contentsOf: ack),
        let value = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
        value["step"] as? Int == index
      {
        if step["reply"] != nil && step["verdict"] == nil {
          carrier.waitForDelivery(inspect)
        } else {
          inspect()
        }
      } else if Date() > until {
        done(["error": "outside wire driver did not release checkpoint \(index)"])
      } else {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.005, execute: poll)
      }
    }
    poll()
  }
}
