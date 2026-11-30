import CoreFoundation
import Dispatch
import Foundation

private func carrierText(_ get: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String {
  var n = 0
  guard let p = get(&n) else {
    fatalError("transport boundary returned no bytes; inspect the session")
  }
  return String(decoding: UnsafeBufferPointer(start: p, count: n), as: UTF8.self)
}
public final class URLCarrier: NSObject, URLSessionDataDelegate, @unchecked Sendable {
  let engine: UnsafeMutableRawPointer, queue: DispatchQueue, changed: () -> Void
  let turn = DispatchSpecificKey<Bool>()
  private var client: URLSession!, observer: CFRunLoopObserver?
  private var closed = false
  private var tasks: [UInt64: URLSessionDataTask] = [:]
  private var refusedTickets: Set<UInt64> = []
  private var requests: [Int: UnsafeMutableRawPointer] = [:]
  private var bodies: [Int: Data] = [:], responses: [Int: HTTPURLResponse] = [:],
    refusals: [Int: String] = [:]
  #if CARRIER_CHECK || DEVELOPMENT
    public var origin = ""
  #endif
  #if CARRIER_CHECK || DEVELOPMENT
    public var seed = "", released: [[String: Any]] = [], cancelled: [UInt64] = [],
      deliveries: [String] = [], answers: [String] = [], violations: [String] = []
    public var waiter: (() -> Void)?, delivered = 0, waited = 0
  #endif
  public init(session: UnsafeMutableRawPointer, queue: DispatchQueue, changed: @escaping () -> Void)
  {
    engine = session
    self.queue = queue
    self.changed = changed
    super.init()
    queue.setSpecific(key: turn, value: true)
    let configuration = URLSessionConfiguration.ephemeral
    configuration.urlCache = nil
    configuration.httpCookieStorage = nil
    configuration.urlCredentialStorage = nil
    configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
    let delegates = OperationQueue()
    delegates.maxConcurrentOperationCount = 1
    client = URLSession(configuration: configuration, delegate: self, delegateQueue: delegates)
  }
  public func install() {
    observer = CFRunLoopObserverCreateWithHandler(
      nil, CFRunLoopActivity.beforeWaiting.rawValue, true, 0
    ) { [weak self] _, _ in self?.pump() }
    CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
  }
  public func close() {
    closed = true
    if let observer = observer { CFRunLoopObserverInvalidate(observer) }
    observer = nil
    tasks.removeAll()
    refusedTickets.removeAll()
    client.invalidateAndCancel()
  }
  public func pump() {
    guard !closed else { return }
    exact_carrier_poll(
      engine, Unmanaged.passUnretained(self).toOpaque(),
      { ctx, request in
        Unmanaged<URLCarrier>.fromOpaque(ctx!).takeUnretainedValue().start(request!)
      },
      { ctx, ticket in
        let c = Unmanaged<URLCarrier>.fromOpaque(ctx!).takeUnretainedValue()
        #if CARRIER_CHECK || DEVELOPMENT
          c.cancelled.append(ticket)
          if c.seed == "no-cancel" { return }
        #endif
        c.refusedTickets.remove(ticket)
        c.tasks.removeValue(forKey: ticket)?.cancel()
      })
  }
  private func start(_ raw: UnsafeMutableRawPointer) {
    let ticket = exact_carrier_ticket(raw)
    var address = carrierText { exact_carrier_url(raw, $0) }
    #if CARRIER_CHECK || DEVELOPMENT
      var debugCount = 0
      let p = exact_carrier_request_debug(raw, &debugCount)!
      released.append(
        try! JSONSerialization.jsonObject(with: Data(bytes: p, count: debugCount)) as! [String: Any]
      )
      exact_carrier_debug_free(UnsafeMutablePointer(mutating: p), debugCount)
    #endif
    #if CARRIER_CHECK || DEVELOPMENT
      if !origin.isEmpty {
        address = address.replacingOccurrences(of: "https://notes.example", with: origin)
      }
    #endif
    guard let url = URL(string: address),
      ["https", "http"].contains(url.scheme?.lowercased() ?? "")
    else {
      refusedTickets.insert(ticket)
      queue.async { [self] in
        defer { exact_carrier_release(raw) }
        guard !closed else { return }
        let live = refusedTickets.remove(ticket) != nil
        #if CARRIER_CHECK || DEVELOPMENT
          if !live && seed != "late" { return }
        #else
          guard live else { return }
        #endif
        finish(raw, nil, Data(), "request-url: supply an absolute HTTP URL", 1)
        changed()
      }
      return
    }
    var request = URLRequest(url: url)
    request.httpMethod = carrierText { exact_carrier_method(raw, $0) }
    for i in 0..<exact_carrier_header_count(raw) {
      request.addValue(
        carrierText { exact_carrier_header_value(raw, i, $0) },
        forHTTPHeaderField: carrierText { exact_carrier_header_name(raw, i, $0) })
    }
    var n = 0
    let bytes = exact_carrier_request_body(raw, &n)
    if n > 0 { request.httpBody = Data(bytes: bytes!, count: n) }
    let task = client.dataTask(with: request)
    tasks[ticket] = task
    // Delegate-owned buffers are installed on its serial queue before the task starts.
    client.delegateQueue.addOperation { [self] in
      requests[task.taskIdentifier] = raw
      bodies[task.taskIdentifier] = Data()
      task.resume()
    }
  }
  public func urlSession(
    _ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse,
    completionHandler: @escaping (URLSession.ResponseDisposition) -> Void
  ) {
    responses[dataTask.taskIdentifier] = response as? HTTPURLResponse
    completionHandler(.allow)
  }
  public func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data)
  {
    let id = dataTask.taskIdentifier
    guard refusals[id] == nil else { return }
    let count = (bodies[id]?.count ?? 0) + data.count
    var bounded = count > exact_carrier_body_ceiling()
    #if CARRIER_CHECK || DEVELOPMENT
      if seed == "no-bound" { bounded = false }
    #endif
    if bounded {
      refusals[id] =
        "body-ceiling: \(count) bytes exceeds bound \(exact_carrier_body_ceiling()); reduce the reply or raise the loader body ceiling"
      dataTask.cancel()
      return
    }
    bodies[id, default: Data()].append(data)
  }
  public func urlSession(
    _ session: URLSession, task: URLSessionTask,
    willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
    completionHandler: @escaping (URLRequest?) -> Void
  ) {
    #if CARRIER_CHECK || DEVELOPMENT
      if seed == "redirect" {
        completionHandler(request)
        return
      }
    #endif
    refusals[task.taskIdentifier] =
      "redirect-admission: the engine must admit the next hop before a redirect; request the destination explicitly"
    completionHandler(nil)
  }
  public func urlSession(
    _ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?
  ) {
    let id = task.taskIdentifier
    guard let raw = requests.removeValue(forKey: id) else { return }
    let body = bodies.removeValue(forKey: id) ?? Data()
    let response = responses.removeValue(forKey: id)
    let refusal = refusals.removeValue(forKey: id)
    let message = refusal ?? error?.localizedDescription
    let kind: UInt32 = refusal != nil ? 1 : (error as NSError?)?.code == NSURLErrorTimedOut ? 2 : 0
    let complete = { [self] in
      defer { exact_carrier_release(raw) }
      guard !closed else { return }
      let live = tasks.removeValue(forKey: exact_carrier_ticket(raw)) != nil
      #if CARRIER_CHECK || DEVELOPMENT
        if body.count > exact_carrier_body_ceiling() {
          violations.append("body-ceiling: excess retained")
        }
        if !live && seed != "late" { return }
      #else
        guard live else { return }
      #endif
      finish(raw, response, body, message, kind)
      changed()
    }
    #if CARRIER_CHECK || DEVELOPMENT
      if seed == "off-turn" {
        complete()
        return
      }
    #endif
    queue.async(execute: complete)
  }
  private func finish(
    _ raw: UnsafeMutableRawPointer, _ response: HTTPURLResponse?, _ body: Data, _ message: String?,
    _ kind: UInt32
  ) {
    guard DispatchQueue.getSpecific(key: turn) == true else {
      fatalError("engine-turn: delegate completion must be posted")
    }
    let reply: UnsafeMutableRawPointer
    if let message = message {
      reply = message.withCString { exact_carrier_failure($0, kind)! }
    } else if let response = response {
      reply = exact_carrier_response(UInt16(response.statusCode))!
      for (name, value) in response.allHeaderFields {
        String(describing: name).withCString { n in
          String(describing: value).withCString { exact_carrier_header(reply, n, $0) }
        }
      }
      body.withUnsafeBytes {
        exact_carrier_body(reply, $0.bindMemory(to: UInt8.self).baseAddress, $0.count)
      }
    } else {
      reply = "response-missing: retry the request".withCString { exact_carrier_failure($0, 0)! }
    }
    let verdict = carrierText { exact_carrier_deliver(engine, raw, reply, $0) }
    #if CARRIER_CHECK || DEVELOPMENT
      if tasks[exact_carrier_ticket(raw)] == nil && verdict == "Cancelled" {
        violations.append("retired request delivered")
      }
      answers.append(
        message?.hasPrefix("body-ceiling") == true
          ? "body-ceiling"
          : message?.hasPrefix("redirect-admission") == true
            ? "redirect-admission" : message != nil ? "network" : "status-\(response!.statusCode)")
      deliveries.append(verdict)
      delivered += 1
      if seed == "twice" {
        let duplicate = exact_carrier_response(200)!
        deliveries.append(carrierText { exact_carrier_deliver(engine, raw, duplicate, $0) })
      }
      if let waiter = waiter {
        self.waiter = nil
        waited = delivered
        waiter()
      }
    #else
      if verdict != "Accepted" { NSLog("Exact transport delivery: %@", verdict) }
    #endif
  }
  #if CARRIER_CHECK || DEVELOPMENT
    public func waitForDelivery(_ action: @escaping () -> Void) {
      if delivered > waited {
        waited = delivered
        action()
        return
      }
      waiter = action
      queue.asyncAfter(deadline: .now() + 10) { [weak self] in
        guard let self = self, let waiter = self.waiter else { return }
        self.waiter = nil
        self.violations.append("delivery timeout")
        waiter()
      }
    }
  #endif
}
