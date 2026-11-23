import UIKit
// The paged list and the debounce on UIKit (apple/tool/tests/list.rs). A hand-built UITableView
// of the same rows, frame and margin loads its next page from scrollViewDidScroll; the same
// scripted drag and fling move both, one offset a frame, and each must ask for each page at the
// same offset and never twice. Then the search field, typed on the machine's clock: one wake,
// at the debounce, asks once; closing the search leaves no wake armed; an idle app arms no
// timer and wakes nothing for five seconds. Writes Documents/list.json.

/// The control: pages of 40 rows of 44 pt, the next asked when the last row meets the port
/// extended by half a port (`reach-margin="0px 50%"`), the fourth page the last.
final class HandBuilt: NSObject, UITableViewDataSource, UITableViewDelegate {
    let table = UITableView(frame: .zero, style: .plain)
    var rows = 40, asked: [(page: Int, offset: Double)] = [], last = false
    var label = ""
    override init() {
        super.init()
        table.dataSource = self; table.delegate = self; table.rowHeight = 44; table.estimatedRowHeight = 44
        table.register(UITableViewCell.self, forCellReuseIdentifier: "row"); table.separatorStyle = .none
        table.contentInsetAdjustmentBehavior = .never
    }
    func tableView(_ t: UITableView, numberOfRowsInSection s: Int) -> Int { rows }
    func tableView(_ t: UITableView, cellForRowAt i: IndexPath) -> UITableViewCell {
        let cell = t.dequeueReusableCell(withIdentifier: "row", for: i); cell.textLabel?.text = "Row \(i.row)"; return cell
    }
    func scrollViewDidScroll(_ s: UIScrollView) {
        let offset = Double(s.contentOffset.y), port = Double(s.bounds.height)
        let lastRow = Double(rows - 1) * 44
        guard !last, lastRow < offset + port + port / 2 else { return }
        let page = rows / 40 + 1
        asked.append((page, offset))
        rows += 40; last = page == 4
        table.reloadData()
    }
}

final class ListChecks {
    weak var host: SessionView?
    let control = HandBuilt()
    var failures: [String] = [], frames = 0, step = "start", stepFrames = 0
    var script: [Double] = [], velocity = 0.0, offset = 0.0
    var tick: Timer?, typedAt = 0.0, wakesBefore = 0, idleWakes = 0, loopWakes = 0
    var report: [String: Any] = [:]
    var idleObserver: CFRunLoopObserver?
    var postsClose = false
    private var closeWakeArmed: Bool?
    func recordCloseWake(_ armed: Bool) { closeWakeArmed = armed }
    init(_ host: SessionView) {
        self.host = host
        if CommandLine.arguments.contains("--captured-inputs-suite") { return }
        // Every request is answered at once from the app's own data (fixtures.json).
        if let session = host.session, let url = Bundle.main.url(forResource: "fixtures", withExtension: "json"),
           let fixtures = try? Data(contentsOf: url),
           !fixtures.withUnsafeBytes({ exact_session_fixtures(session, $0.bindMemory(to: UInt8.self).baseAddress, $0.count) }) {
            failures.append("fixtures refused: \(host.sessionError())")
        }
        tick = Timer(timeInterval: 1.0 / 60, repeats: true) { [weak self] _ in self?.frame() }
        RunLoop.main.add(tick!, forMode: .common)
    }
    var scroll: UIScrollView? { host?.views.values.compactMap { $0 as? UIScrollView }.first }
    var field: UITextField? { host?.views.values.compactMap { $0 as? UITextField }.first }
    var state: [String] {
        let text = host?.views.values.compactMap { ($0 as? UILabel)?.text }.first { $0.filter { $0 == "|" }.count == 3 } ?? ""
        return text.split(separator: "|").map(String.init)
    }
    /// The engine's turns, read through the development drive.
    func turns() -> [[String: Any]] {
        guard let session = host?.session else { return [] }
        let text = Array(#"{"inspect":true}"#.utf8).withUnsafeBufferPointer { b in stringBytes { exact_session_drive(session, b.baseAddress, b.count, $0) } }
        let value = (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: Any]
        return value?["turns"] as? [[String: Any]] ?? []
    }
    /// Each turn that wrote the list's edge count: the offset its report carried, and whether
    /// it asked for a page.
    func edges() -> [(offset: Double, asked: Bool)] {
        turns().compactMap { t in
            guard (t["writes"] as? [[String: Any]])?.contains(where: { $0["slot"] as? String == "edges" }) == true,
                  let observed = ((t["cause"] as? [String: Any])?["Event"] as? [String: Any])?["Observed"] as? [String: Any] else { return nil }
            let bytes = (observed["value"] as? [NSNumber])?.map { $0.uint8Value } ?? []
            let offset = Double(String(decoding: bytes, as: UTF8.self)) ?? -1
            return (offset, !((t["released"] as? [Any]) ?? []).isEmpty)
        }
    }
    /// Clock turns that asked for something: the debounce's search.
    func searches() -> Int {
        turns().filter { t in (t["cause"] as? [String: Any])?["ClockFired"] != nil && !((t["released"] as? [Any]) ?? []).isEmpty }.count
    }
    func move(_ to: Double) {
        guard let scroll = scroll else { return }
        for s in [scroll, control.table] as [UIScrollView] {
            let maximum = max(0, Double(s.contentSize.height - s.bounds.height))
            s.setContentOffset(CGPoint(x: 0, y: min(to, maximum)), animated: false)
        }
    }
    func next(_ name: String) { step = name; stepFrames = 0; progress() }
    /// What the walk has seen so far, for a run that stops before it writes its report.
    func progress() {
        let url = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0].appendingPathComponent("list-progress.json")
        let seen: [String: Any] = ["step": step, "frames": frames, "state": state, "failures": failures, "hand": control.asked.map { $0.offset }, "views": host?.views.count ?? -1, "revision": host?.snapshot?.header.revision ?? 0, "error": host.map { $0.failure?.text ?? "" } ?? "gone"]
        try? JSONSerialization.data(withJSONObject: seen).write(to: url)
    }
    func frame() {
        frames += 1; stepFrames += 1
        if frames % 60 == 0 { progress() }
        guard let host = host, let scroll = scroll else { return }
        switch step {
        case "start":
            guard state.first == "40", host.acknowledgement == nil, let window = host.window else { return }
            control.table.frame = scroll.convert(scroll.bounds, to: window)
            window.insertSubview(control.table, at: 0); control.table.layoutIfNeeded()
            report["port"] = [Double(scroll.bounds.height), Double(control.table.bounds.height)]
            if host.wake.timer != nil { failures.append("a wake armed before anything was typed") }
            host.reports.posted = 0; next("drag")
        case "drag":
            // 22 pt a frame, through the asks for pages 2 and 3.
            offset += 22; move(offset)
            if control.asked.count >= 2 || stepFrames > 600 { report["dragFrames"] = stepFrames; velocity = 8000; next("fling") }
        case "fling":
            // UIScrollView's normal deceleration, 0.998 a millisecond, flung again until both
            // lists stand at the end of their last page.
            offset += velocity / 60; velocity *= pow(0.998, 1000.0 / 60); move(offset)
            let atEnd = control.last && Double(scroll.contentOffset.y) >= Double(scroll.contentSize.height - scroll.bounds.height) - 0.5
            if velocity < 20 && !atEnd { velocity = 8000 }
            if (atEnd && velocity < 20) || stepFrames > 900 { next("settle-scroll") }
        case "settle-scroll":
            guard stepFrames > 30 else { return }
            compareScroll(frames: frames); next("type")
        case "type":
            // `a`, then `ab` about 100 ms later.
            guard let field = field else { failures.append("no search field"); return finish() }
            guard stepFrames == 1 || stepFrames == 7 else { return }
            field.text = stepFrames == 1 ? "a" : "ab"; field.sendActions(for: .editingChanged)
            typedAt = hostNow(); wakesBefore = host.wake.wakes
            if stepFrames == 7 { next("debounce") }
        case "debounce":
            if stepFrames == 1 {
                guard let at = host.wake.armedAt else { failures.append("typing armed no wake"); return next("close") }
                report["armedAfterKeystrokeMs"] = at - typedAt
                // Armed for the last keystroke, not the first (100 ms earlier); the posted turn
                // reads the clock a frame or two after this check typed.
                if at - typedAt < 299 || at - typedAt > 350 { failures.append("debounce armed \(at - typedAt) ms after the last keystroke") }
            }
            let elapsed = hostNow() - typedAt
            if elapsed < 290 && searches() > 0 { failures.append("debounce asked \(elapsed) ms after the last keystroke"); return next("close") }
            if elapsed > 600 {
                report["debounce"] = ["wakes": host.wake.wakes - wakesBefore, "searches": searches()]
                if searches() != 1 { failures.append("debounce asked \(searches()) times") }
                if host.wake.wakes - wakesBefore != 1 { failures.append("debounce woke \(host.wake.wakes - wakesBefore) times") }
                if host.wake.timer != nil { failures.append("a wake armed after the search was asked") }
                next("close")
            }
        case "close":
            if stepFrames == 1 { field?.text = "abc"; field?.sendActions(for: .editingChanged); return }
            if stepFrames == 2 {
                if host.wake.timer == nil { failures.append("typing again armed no wake") }
                func says(_ v: UIView) -> Bool { (v as? UILabel)?.text == "Close search" || (v as? UIButton)?.title(for: .normal) == "Close search" || v.subviews.contains(where: says) }
                let button = host.views.values.compactMap { $0 as? UIControl }.first(where: says)
                if button == nil { failures.append("no close button") }
                postsClose = true
                button?.sendActions(for: .touchUpInside)
                postsClose = false
                if host.seeded("keeps-wake") {
                    // The retained timer expires between posting Close and posting the old sample.
                    Thread.sleep(forTimeInterval: 0.45)
                    DispatchQueue.main.async { [weak self, weak host] in
                        guard let self, let host else { return }
                        self.report["closeWakeArmedAfterStall"] = host.wake.timer != nil
                    }
                }
                return
            }
            // Read the later frame after the delayed main-queue handler runs.
            if host.seeded("keeps-wake") && stepFrames <= 30,
               host.wake.timer != nil || report["closeWakeArmedAfterStall"] == nil { return }
            if field != nil || host.acknowledgement != nil {
                guard stepFrames > 30 else { return }
                failures.append("the search did not close")
            }
            guard let closeWakeArmed else {
                if stepFrames <= 30 { return }
                failures.append("the Close turn did not sample its wake")
                return finish()
            }
            report["closeWakeArmed"] = closeWakeArmed
            if closeWakeArmed { failures.append("a wake armed after the search closed") }
            wakesBefore = host.wake.wakes
            idleObserver = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.afterWaiting.rawValue, true, 0) { [weak self] _, _ in self?.loopWakes += 1 }
            CFRunLoopAddObserver(CFRunLoopGetMain(), idleObserver, .commonModes)
            tick?.invalidate()
            // Five seconds with nothing to do: no wake is armed and none comes.
            DispatchQueue.main.asyncAfter(deadline: .now() + 5) { [weak self] in self?.idle() }
        default: break
        }
        if frames > 1200 { failures.append("the walk stopped at \(step), state \(state)"); finish() }
    }
    func finish() { tick?.invalidate(); write() }
    func compareScroll(frames: Int) {
        guard let host = host else { return }
        let seen = edges()
        let exact = seen.filter { $0.asked }.map { $0.offset }, control = self.control.asked.map { $0.offset }
        report["asked"] = ["exact3": exact, "handBuilt": control, "edgesWithoutAsking": seen.filter { !$0.asked }.map { $0.offset }]
        report["reports"] = ["posted": host.reports.posted, "frames": frames]
        // An edge fires once for each arrival: once for each page it asks, and once more where the
        // reader reaches the end after the last page arrived, which asks nothing.
        let extra = seen.filter { !$0.asked }
        if extra.count > 1 || extra.contains(where: { $0.offset <= (exact.last ?? 0) }) {
            failures.append("the edge fired \(seen.count) times for \(exact.count) pages")
        }
        if exact.count != 3 || control.count != 3 { failures.append("pages asked: exact3 \(exact.count), hand-built \(control.count)") }
        for (i, (a, b)) in zip(exact, control).enumerated() where abs(a - b) > 0.5 {
            failures.append("page \(i + 2) asked at \(a) by exact3 and \(b) by hand")
        }
        if host.reports.posted > frames { failures.append("\(host.reports.posted) reports in \(frames) frames") }
        if state != ["160", "5", "true", "\(seen.count)"] { failures.append("state \(state) after the scroll") }
    }
    func idle() {
        guard let host = host else { return }
        if let o = idleObserver { CFRunLoopObserverInvalidate(o) }
        idleWakes = host.wake.wakes - wakesBefore
        report["idle"] = ["seconds": 5, "armed": host.wake.timer != nil ? 1 : 0, "wakes": idleWakes, "runLoopWakes": loopWakes]
        if host.wake.timer != nil || idleWakes != 0 { failures.append("idle: \(host.wake.timer != nil ? 1 : 0) armed, \(idleWakes) wakes") }
        write()
    }
    func write() {
        report["failures"] = failures
        let url = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0].appendingPathComponent("list.json")
        do { try JSONSerialization.data(withJSONObject: report, options: [.sortedKeys]).write(to: url, options: .atomic) }
        catch { NSLog("Exact refused: list report: %@", String(describing: error)) }
    }
}
