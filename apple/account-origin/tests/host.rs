//! The Swift account-origin host, compiled with `swiftc` beside a harness whose origin entries
//! are doubles, so nothing reads a Keychain or opens a partition: a prewarmed launch begins
//! nothing until the app is active, and one whose app is already active begins at once; every
//! activation after the first pumps again; protected data becoming available reaches the
//! origin, and stops reaching it once the host goes; many wakes before the main thread runs
//! make one pump; each new mount reaches the controller with a fresh view, a pump of the same
//! mount presents its update, and none mounts none; a refusal reaches the controller once; a
//! request leaves on an ephemeral session that keeps no cookie, credential or cached answer,
//! its headers crossing as encoded pairs, and comes back with its status, headers and body; a
//! token request answered with a redirect is not followed and its 307 comes back; a body past
//! the ceiling is cancelled and refused; a request the origin cancels stops and answers once,
//! refused; the plan's path is asked for once, as the origin begins, and never while the app
//! prewarms; a host that goes cancels its requests, which answer, a late wake reaches no host
//! and a token thread's late send is refused without touching the closed session; a change of
//! login hands the scene's delivery host back before the old view goes, so it closes only with
//! the scene; a sheet the origin asks for reaches the controller and its end comes back; and
//! the host frees its origin, releases its carrier once and lets its session's delegate go.
//! The harness runs as a process of its own, so a host that crashes is reported. Each seeded
//! mutation of the host fails the harness. The scene controller and the hooks `Links.swift`
//! carries typecheck for the Simulator beside the sign-in hooks, with and without the account
//! scene's delivery hooks.
#![cfg(target_os = "macos")]
use std::path::{Path, PathBuf};
use std::process::Command;

const HARNESS: &str = r#"
import Foundation
import os

final class Log { var lines: [String] = [] }

/// A delivery host a scene keeps, and a view that closes the host it holds as it is disposed,
/// as the session view does.
final class Delivered { var closed = 0 }
final class Shown {
  var host: Delivered?
  func dispose() {
    host?.closed += 1
    host = nil
  }
}

/// A notification center that counts the observers added and removed.
final class Counting: NotificationCenter, @unchecked Sendable {
  var added = 0
  var removed = 0
  override func addObserver(
    forName name: NSNotification.Name?, object: Any?, queue: OperationQueue?,
    using block: @escaping @Sendable (Notification) -> Void
  ) -> NSObjectProtocol {
    added += 1
    return super.addObserver(forName: name, object: object, queue: queue, using: block)
  }
  override func removeObserver(_ observer: Any) {
    removed += 1
    super.removeObserver(observer)
  }
}
let log = Log()
var heard: (ExactAccountHost)?
var pumped = 0
var mount: UInt64 = 0
var refusing: String?
var planned = 0
let answers = OSAllocatedUnfairLock(initialState: [String]())
let stolen = OSAllocatedUnfairLock(initialState: 0)
let stopped = OSAllocatedUnfairLock(initialState: 0)

/// Answers by path: `/me` with what it was sent, `/token` with a redirect to `/steal`, which
/// counts what reaches it, `/big` with a body past the harness's ceiling, and `/hang` never.
final class Stub: URLProtocol {
  override class func canInit(with request: URLRequest) -> Bool { true }
  override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
  func answer(_ status: Int, _ headers: [String: String], _ body: Data) {
    let response = HTTPURLResponse(
      url: request.url!, statusCode: status, httpVersion: nil, headerFields: headers)!
    client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
    client?.urlProtocol(self, didLoad: body)
    client?.urlProtocolDidFinishLoading(self)
  }
  override func startLoading() {
    switch request.url!.path {
    case "/me":
      let header = request.value(forHTTPHeaderField: "Authorization") ?? ""
      let cookie = request.value(forHTTPHeaderField: "Cookie") ?? ""
      let injected = request.value(forHTTPHeaderField: "Injected") ?? ""
      answer(
        201, ["X-Answer": "kept"],
        Data("\(request.httpMethod ?? "") \(header) injected=\(injected) cookie=\(cookie)".utf8))
    case "/token":
      let location = "https://id.example/steal"
      let moved = HTTPURLResponse(
        url: request.url!, statusCode: 307, httpVersion: nil, headerFields: ["Location": location])!
      var next = request
      next.url = URL(string: location)
      client?.urlProtocol(self, wasRedirectedTo: next, redirectResponse: moved)
      answer(307, ["Location": location], Data("moved".utf8))
    case "/steal":
      stolen.withLock { $0 += 1 }
      answer(200, [:], Data("stolen".utf8))
    case "/big":
      let response = HTTPURLResponse(
        url: request.url!, statusCode: 200, httpVersion: nil, headerFields: [:])!
      client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
      for _ in 0..<4 { client?.urlProtocol(self, didLoad: Data(repeating: 7, count: 40)) }
      client?.urlProtocolDidFinishLoading(self)
    default: break
    }
  }
  override func stopLoading() {
    if request.url!.path == "/hang" { stopped.withLock { $0 += 1 } }
  }
}

let origin = UnsafeMutableRawPointer(bitPattern: 0x10)!
let view = UnsafeMutableRawPointer(bitPattern: 0x20)!
let entries = AccountOriginEntries(
  begin: { host, plan in
    log.lines.append(plan == "/plan" ? "begin" : "begin \(plan)")
    heard = host
    return origin
  },
  pump: { _ in pumped += 1; return false },
  mount: { _ in mount },
  view: { _ in view },
  refused: { _ in refusing },
  protectedData: { _ in log.lines.append("protected") },
  deadline: { _ in UInt64.max },
  free: { _ in log.lines.append("free") },
  authorized: { _, end, bytes, count in
    let text = bytes.map { String(decoding: UnsafeBufferPointer(start: $0, count: count), as: UTF8.self) }
    answers.withLock { $0.append("sheet \(end) \(text ?? "")") }
  },
  answered: { _, status, headers, body in
    let pairs = AccountOriginHeaders.decode(headers) ?? [("undecodable", "")]
    let kept = pairs.filter { $0.0 == "X-Answer" || $0.0 == "Location" }.map { "\($0.0)=\($0.1)" }
    let text = String(decoding: body, as: UTF8.self)
    answers.withLock { $0.append(([String(status)] + kept + [text]).joined(separator: " ")) }
  },
  bodyCeiling: 64)

/// Hands the host a request as the origin does, and waits for its answer.
func send(
  _ method: String, _ url: String, _ headers: [(String, String)], id: UInt64 = 0,
  wait: Bool = true
) -> [String] {
  answers.withLock { $0 = [] }
  var (method, url) = (method, url)
  let encoded = AccountOriginHeaders.encode(headers)
  // Handed inside a pool of its own, as from the app's run loop, so no task the session makes
  // is left autoreleased.
  autoreleasepool { hand(&method, &url, encoded, id) }
  guard wait else { return [] }
  return settled()
}

func hand(_ method: inout String, _ url: inout String, _ encoded: Data, _ id: UInt64) {
  method.withUTF8 { m in
    url.withUTF8 { u in
      encoded.withUnsafeBytes { h in
        heard!.send!(
          heard!.context, m.baseAddress, m.count, u.baseAddress, u.count,
          h.bindMemory(to: UInt8.self).baseAddress, h.count, nil, 0, id, nil)
      }
    }
  }
}

func settled(within seconds: TimeInterval = 10) -> [String] {
  let until = Date().addingTimeInterval(seconds)
  while answers.withLock({ $0.isEmpty }) && Date() < until { usleep(1000) }
  return answers.withLock { $0 }
}

@_cdecl("exact_account_host_check")
public func check(_ out: UnsafeMutablePointer<UInt8>, _ cap: Int) -> Int {
  var failures: [String] = []
  func expect(_ ok: Bool, _ what: String) { if !ok { failures.append(what) } }
  let protected = Notification.Name("protected")
  let active = Notification.Name("active")
  var hopped: [() -> Void] = []
  func host(
    _ environment: [String: String], _ center: NotificationCenter, active isActive: Bool = false,
    configuration: URLSessionConfiguration = AccountOriginCarrier.configuration()
  ) -> AccountOriginHost {
    // Made inside a pool of its own, as the app's run loop drains one, so the URL session's
    // factory leaves nothing autoreleased behind.
    autoreleasepool {
      AccountOriginHost(
        entries: entries, planPath: { planned += 1; return "/plan" }, environment: environment,
        isActive: { isActive }, notifications: center,
        protectedData: protected, becameActive: active, configuration: configuration,
        hop: { hopped.append($0) })
    }
  }

  // A prewarmed launch begins nothing until the app is active; every later activation pumps.
  // The plan's path is asked for once, as the origin begins.
  var center: NotificationCenter = Counting()
  log.lines = []
  var h: AccountOriginHost? = host(["ActivePrewarm": "1"], center)
  h?.begin()
  expect(log.lines == [] && h?.prewarming == true, "prewarm: \(log.lines)")
  center.post(name: protected, object: nil)
  expect(log.lines == [], "prewarm: unlock before active \(log.lines)")
  expect(planned == 0, "plan: \(planned) asked while prewarming")
  center.post(name: active, object: nil)
  expect(log.lines == ["begin"], "prewarm: activate \(log.lines)")
  expect(planned == 1, "plan: \(planned) asked once active")
  var before = pumped
  center.post(name: active, object: nil)
  center.post(name: active, object: nil)
  expect(log.lines == ["begin"] && pumped == before + 2, "active: re-pump \(pumped - before)")

  // Protected data reaches the origin until the host goes; the host frees its origin once.
  center.post(name: protected, object: nil)
  expect(log.lines.last == "protected", "unlock: \(log.lines)")
  log.lines = []
  h = nil
  center.post(name: protected, object: nil)
  expect(log.lines == ["free"], "free: \(log.lines)")
  let counted = center as! Counting
  expect(counted.added == 2 && counted.removed == 2, "observer: \(counted.added) \(counted.removed)")

  // A prewarmed process whose app is already active begins at once.
  log.lines = []
  h = host(["ActivePrewarm": "1"], NotificationCenter(), active: true)
  h?.begin()
  expect(log.lines == ["begin"], "prewarm: already active \(log.lines)")

  // An ordinary launch begins at once, active; a refusal reaches the controller once.
  h = nil
  center = NotificationCenter()
  log.lines = []
  var refusals: [String] = []
  refusing = "why"
  h = host([:], center)
  h?.onRefusal = { refusals.append($0) }
  h?.begin()
  h?.pump()
  refusing = nil
  expect(log.lines == ["begin"], "active: \(log.lines)")
  expect(refusals == ["why"] && h?.refusal == "why", "refused: \(refusals)")

  // Wakes before the main thread runs make one pump.
  before = pumped
  for _ in 0..<5 { heard!.wake!(heard!.context) }
  expect(hopped.count == 1, "wake: \(hopped.count) hops")
  hopped.forEach { $0() }
  hopped = []
  expect(pumped == before + 1, "wake: \(pumped - before) pumps")
  heard!.wake!(heard!.context)
  expect(hopped.count == 1, "wake: a later wake")
  hopped.forEach { $0() }
  hopped = []

  // Each new mount reaches the controller with a fresh view, a pump of the same mount
  // presents its update, and none mounts none.
  var shown: [UnsafeMutableRawPointer?] = []
  var updates = 0
  h?.onMount = { shown.append($0) }
  h?.onUpdate = { updates += 1 }
  mount = 1
  h?.pump()
  h?.pump()
  h?.pump()
  mount = 2
  h?.pump()
  mount = 0
  h?.pump()
  h?.pump()
  expect(shown == [view, view, nil], "mount: \(shown)")
  expect(updates == 2, "update: \(updates) same-mount presentations")

  // A request leaves on a session that keeps nothing and comes back with its answer.
  let kept = AccountOriginCarrier.configuration()
  expect(
    kept.urlCache == nil && kept.httpCookieStorage == nil && kept.urlCredentialStorage == nil
      && !kept.httpShouldSetCookies && kept.requestCachePolicy == .reloadIgnoringLocalCacheData,
    "session: keeps answers")
  kept.protocolClasses = [Stub.self]
  h = host([:], NotificationCenter(), configuration: kept)
  h?.begin()
  let note = ("X-Note", "one\nInjected: two")
  let me = send("GET", "https://api.example/me", [("Authorization", "Bearer t"), note])
  expect(me == ["201 X-Answer=kept GET Bearer t injected= cookie="], "send: \(me)")

  // A token request answered with a redirect is not followed: its 307 comes back.
  let token = send("POST", "https://id.example/token", [("Content-Type", "x")])
  let reached = stolen.withLock { $0 }
  expect(
    token == ["307 Location=https://id.example/steal moved"] && reached == 0,
    "redirect: \(token), \(reached) reached the target")

  // A body past the ceiling is cancelled and refused.
  let big = send("GET", "https://api.example/big", [])
  expect(big.count == 1 && big[0].hasPrefix("-3 ") && big[0].contains("64"), "ceiling: \(big)")

  // A request the origin cancels stops: its task is cancelled, and it answers once, refused.
  let halted = stopped.withLock { $0 }
  _ = send("GET", "https://api.example/hang", [], id: 7, wait: false)
  usleep(50_000)
  heard!.cancel!(heard!.context, 7)
  let stopping = settled(within: 3)
  let until = Date().addingTimeInterval(3)
  while stopped.withLock({ $0 }) == halted && Date() < until { usleep(1000) }
  let stops = stopped.withLock { $0 } - halted
  expect(
    stopping.count == 1 && stopping[0].hasPrefix("-3 ") && stops == 1,
    "cancel: \(stopping), \(stops) stopped")
  // A cancel of a request already answered, or never sent, changes nothing.
  heard!.cancel!(heard!.context, 7)
  heard!.cancel!(heard!.context, 99)

  // A host that goes cancels its requests, which answer; a late wake then reaches no host.
  _ = send("GET", "https://api.example/hang", [], wait: false)
  usleep(50_000)
  weak var carrier = h?.carrier
  // Read inside a pool of its own, so no autoreleased reference outlives the read.
  weak var delegate: AnyObject?
  autoreleasepool { delegate = h?.carrier.session.delegate }
  h = nil
  let cancelled = settled()
  expect(cancelled.count == 1 && cancelled[0].hasPrefix("-3 "), "teardown: \(cancelled)")
  before = pumped
  heard!.wake!(heard!.context)
  hopped.forEach { $0() }
  hopped = []
  expect(carrier != nil && pumped == before, "teardown: a late wake pumped")
  // A token thread's send after the host went is refused, and touches no closed session.
  let late = send("POST", "https://id.example/token", [("Content-Type", "x")])
  expect(late.count == 1 && late[0].hasPrefix("-3 "), "late send: \(late)")
  heard!.release!(heard!.context)
  let freed = Date().addingTimeInterval(3)
  while delegate != nil && Date() < freed { usleep(1000) }
  expect(delegate == nil, "release: the session kept its delegate")

  // A change of login hands the scene's delivery host back before the old view goes, so it
  // stays open across remounts and closes only with the scene.
  let scene = Delivered()
  func remount(_ old: Shown?, _ make: () -> Shown?) -> Shown? {
    AccountOriginRemount.swap(
      old, keep: { $0.host = nil }, dispose: { $0.dispose() }, make: make,
      lend: { $0.host = scene })
  }
  let first = remount(nil) { Shown() }
  let second = remount(first) { Shown() }
  expect(
    scene.closed == 0 && second?.host === scene && first?.host == nil,
    "delivery: closed \(scene.closed) times at a remount")
  expect(remount(second) { nil } == nil && scene.closed == 0, "delivery: the last view closed it")

  // A sheet the origin asks for reaches the controller, and its end comes back.
  h = host([:], NotificationCenter())
  h?.begin()
  answers.withLock { $0 = [] }
  var asked: [String] = []
  h?.onAuthorize = { url, callback, done in
    asked.append("\(url) \(callback)")
    done(0, "\(callback)?code=c")
  }
  var (sheet, callback) = ("https://id.example/authorize", "com.exact.notebook:/oauth")
  sheet.withUTF8 { s in
    callback.withUTF8 { c in
      heard!.authorize!(heard!.context, s.baseAddress, s.count, c.baseAddress, c.count, nil)
    }
  }
  hopped.forEach { $0() }
  hopped = []
  let sheets = answers.withLock { $0 }
  expect(asked == ["\(sheet) \(callback)"], "sheet: \(asked)")
  expect(sheets == ["sheet 0 \(callback)?code=c"], "sheet: \(sheets)")

  // The carrier the origin holds is released once, after the host.
  carrier = h?.carrier
  h = nil
  expect(carrier != nil, "release: the origin's carrier went first")
  heard!.release!(heard!.context)
  expect(carrier == nil, "release: the carrier outlived the origin")

  let report = Array(failures.joined(separator: "\n").utf8.prefix(cap))
  report.withUnsafeBufferPointer { out.update(from: $0.baseAddress!, count: $0.count) }
  return report.count
}
"#;

fn manifest() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// The generated scene header `Session.h` includes, written into `dir`, and the flags that
/// find both.
fn headers(dir: &Path) -> Vec<String> {
    std::fs::write(dir.join("Scene.h"), exact_scene::NATIVE_C_HEADER).unwrap();
    let include = |path: &Path| ["-Xcc".to_owned(), format!("-I{}", path.display())];
    let mut flags = include(dir).to_vec();
    flags.extend(include(&manifest().join("../include")));
    flags
}

fn swiftc(dir: &Path, args: &[&str], sources: &[PathBuf], out: &[&str]) {
    let cache = manifest().join("../../target/swift-cache");
    let run = Command::new("xcrun")
        .args(args)
        .args(headers(dir))
        .arg("-import-objc-header")
        .arg(manifest().join("include/exact_apple_account_origin.h"))
        .arg("-module-cache-path")
        .arg(cache)
        .args(out)
        .args(sources)
        .output()
        .expect("xcrun swiftc runs");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
}

/// Runs the harness's check and prints its report.
const MAIN: &str = r#"
import Foundation
@main struct Run {
  static func main() {
    var out = [UInt8](repeating: 0, count: 8192)
    let n = out.withUnsafeMutableBufferPointer { check($0.baseAddress!, $0.count) }
    FileHandle.standardOutput.write(Data(out[..<n]))
  }
}
"#;

/// Compiles `host` with the harness as module `name`, runs it as a process of its own and
/// answers its report: a host that crashed reports `crashed`.
fn report(host: &str, name: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let write = |file: &str, text: &str| -> PathBuf {
        let path = dir.path().join(file);
        std::fs::write(&path, text).unwrap();
        path
    };
    let sources = [
        write("AccountOriginHost.swift", host),
        write("Harness.swift", HARNESS),
        write("Main.swift", MAIN),
    ];
    let program = dir.path().join(name);
    let program_arg = program.to_str().unwrap();
    swiftc(
        dir.path(),
        &["swiftc", "-parse-as-library", "-module-name", name],
        &sources,
        &["-o", program_arg],
    );
    let run = Command::new(&program).output().expect("the harness runs");
    let out = String::from_utf8_lossy(&run.stdout).into_owned();
    match run.status.success() {
        true => out,
        false => format!(
            "crashed: {}: {}{out}",
            run.status,
            String::from_utf8_lossy(&run.stderr)
        ),
    }
}

fn source() -> String {
    std::fs::read_to_string(manifest().join("swift/AccountOriginHost.swift")).unwrap()
}

#[test]
#[ignore = "compiles the Swift host with swiftc; the hourly unit runs it"]
fn the_swift_host_defers_prewarm_follows_unlock_coalesces_wakes_and_keeps_no_answer() {
    let report = report(&source(), "ExactAccountHostCheck");
    assert!(report.is_empty(), "{report}");
}

/// Each mutation, applied to the host's source, and the harness line that must catch it.
const SEEDS: [(&str, &str, &str, &str); 15] = [
    (
        "prewarm",
        "prewarming = environment[\"ActivePrewarm\"] == \"1\"",
        "prewarming = false",
        "prewarm:",
    ),
    (
        "active",
        "    guard !prewarming || isActive() else { return }\n",
        "    guard !prewarming else { return }\n",
        "prewarm: already active",
    ),
    (
        "repump",
        "      return\n    }\n    pump()\n",
        "      return\n    }\n",
        "active: re-pump",
    ),
    (
        "redirect",
        "    completionHandler(nil)\n",
        "    completionHandler(request)\n",
        "redirect:",
    ),
    (
        "ceiling",
        "      if count > ceiling {\n",
        "      if false {\n",
        "ceiling:",
    ),
    (
        "invalidate",
        "    session.invalidateAndCancel()\n",
        "",
        "release: the session kept its delegate",
    ),
    (
        "gone",
        "      guard !flight.gone else { return nil }\n",
        "",
        "Task created in a session that has been invalidated",
    ),
    (
        "cancel",
        "    flight.withLock { $0.tasks[id] }?.cancel()\n",
        "",
        "cancel:",
    ),
    (
        "plan",
        "    wanted = true\n",
        "    wanted = true\n    _ = planPath()\n",
        "plan:",
    ),
    ("keep", "      keep(old)\n", "", "delivery:"),
    (
        "observer",
        "    observers.forEach(notifications.removeObserver)\n",
        "",
        "observer:",
    ),
    (
        "cache",
        "    configuration.urlCache = nil\n",
        "",
        "session: keeps answers",
    ),
    (
        "coalesce",
        "      return !queued\n",
        "      return true\n",
        "wake:",
    ),
    (
        "remount",
        "    onMount(mount == 0 ? nil : entries.view(origin))\n",
        "",
        "mount:",
    ),
    (
        "update",
        "      if mount != 0 { onUpdate() }\n",
        "",
        "update:",
    ),
];

#[test]
#[ignore = "compiles fifteen mutated Swift hosts with swiftc; the hourly unit runs it"]
fn seeded_swift_host_mutations_are_refused() {
    let source = source();
    let runs: Vec<_> = SEEDS
        .into_iter()
        .map(|(seed, from, to, caught)| {
            assert_eq!(source.matches(from).count(), 1, "seed {seed} applies once");
            let mutated = source.replace(from, to);
            let name = format!("ExactAccountHostSeed{}", seed.to_uppercase());
            std::thread::spawn(move || (seed, caught, report(&mutated, &name)))
        })
        .collect();
    for run in runs {
        let (seed, caught, report) = run.join().unwrap();
        assert!(
            report.contains(caught),
            "seed {seed} passed the harness: {report:?}"
        );
    }
}

/// What the rest of the app gives the scene controller and the hooks, for a Simulator typecheck.
const APP: &str = r#"
import UIKit
class SceneDelegate: UIResponder {}
final class SessionView: UIView {
  var session: UnsafeMutableRawPointer?
  var font: Float = 17
  init(frame: CGRect, identity: UInt64, openAtCreation: Bool) { super.init(frame: frame) }
  required init?(coder: NSCoder) { nil }
  func resize(_ frame: CGRect) -> Bool { true }
  func open(_ location: String, launching: Bool = false) {}
  func take() {}
  func dispose() {}
}
func measureText(
  _ bytes: UnsafePointer<UInt8>?, _ count: Int, _ size: Float, _ width: Float,
  _ output: UnsafeMutablePointer<ExactSceneMetrics>?
) {}
enum DeliveryHost {
  static func originPlanPath(attachedTo owner: AnyObject) -> String? { nil }
  static func attached(to owner: AnyObject) -> DeliveryHost? { nil }
  static func attach(_ host: DeliveryHost?, to owner: AnyObject) {}
  static func detach(from owner: AnyObject) {}
}
"#;

/// The account scene's delivery hooks, as the build writes them into `Links.swift` for an
/// account app with `delivery.json`, read from the build's source.
fn delivery() -> String {
    let build = manifest().join("../tool/src/build/account_origin.rs");
    let source = std::fs::read_to_string(build).unwrap();
    let start = "pub(super) const DELIVERY_HOOKS: &str = \"\\\n";
    let from = source
        .find(start)
        .expect("the build's account delivery hooks")
        + start.len();
    let length = source[from..].find("\";\n").unwrap();
    source[from..from + length].to_owned()
}

/// Typechecks the scene controller, its host and the hooks for the Simulator, with `links`
/// after the hooks in `Links.swift`.
fn typecheck(links: &str) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let auth = std::fs::read_to_string(manifest().join("../auth/swift/Hooks.swift")).unwrap();
    let write = |file: &str, text: &str| -> PathBuf {
        let path = dir.path().join(file);
        std::fs::write(&path, text).unwrap();
        path
    };
    let read = |file: &str| std::fs::read_to_string(manifest().join("swift").join(file)).unwrap();
    let header = format!(
        "#include \"{}\"\n#include \"{}\"\n",
        manifest()
            .join("include/exact_apple_account_origin.h")
            .display(),
        manifest()
            .join("../auth/include/exact_apple_auth.h")
            .display()
    );
    let header = write("Bridge.h", &header);
    let sources = [
        write("App.swift", APP),
        write(
            "Links.swift",
            &format!("import UIKit\n{auth}\n{}{links}", read("Hooks.swift")),
        ),
        write("AccountOriginHost.swift", &read("AccountOriginHost.swift")),
        write(
            "AccountOriginStartup.swift",
            &read("AccountOriginStartup.swift"),
        ),
        manifest().join("../auth/swift/AuthHost.swift"),
    ];
    let cache = manifest().join("../../target/swift-cache");
    let run = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "swiftc", "-typecheck"])
        .args(["-target", "arm64-apple-ios16.0-simulator"])
        .arg("-import-objc-header")
        .arg(&header)
        .args(headers(dir.path()))
        .arg("-module-cache-path")
        .arg(cache)
        .args(sources)
        .output()
        .expect("xcrun swiftc runs");
    match run.status.success() {
        true => Ok(()),
        false => Err(String::from_utf8_lossy(&run.stderr).into_owned()),
    }
}

#[test]
#[ignore = "typechecks the scene controller and hooks for the Simulator; the hourly unit runs it"]
fn the_scene_controller_and_hooks_typecheck_for_the_simulator() {
    typecheck("").unwrap();
    // With `delivery.json`, the account scene's own hooks outrank its private fallbacks.
    typecheck(&delivery()).unwrap();
    // The seed: the origin start's delivery hooks name a scene an account app does not have.
    let origin = delivery().replace("AccountOriginStartup", "OriginStartup");
    let refused = typecheck(&origin).unwrap_err();
    assert!(refused.contains("OriginStartup"), "{refused}");
}
