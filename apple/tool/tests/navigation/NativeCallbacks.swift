import UIKit

struct NativeCallbackFixture {
    let kind: SceneNativeEvent
    let name: String
    let destination: String

    static func named(_ name: String) throws -> Self {
        switch name {
        case "tab": return Self(kind: .navigate, name: "Navigate Tab", destination: "/second")
        case "back": return Self(kind: .navigate, name: "Navigate Back", destination: "/")
        case "activate": return Self(kind: .activate, name: "Activate", destination: "")
        case "close": return Self(kind: .close, name: "Native sheet", destination: "")
        case "request": return Self(kind: .requestclose, name: "Native sheet", destination: "")
        case "allowed": return Self(kind: .requestclose, name: "Allowed sheet", destination: "")
        case "retry": return Self(kind: .requestclose, name: "Retry sheet", destination: "")
        case "abort": return Self(kind: .activate, name: "Abort", destination: "")
        default: throw NSError(domain: "unknown native callback fixture \(name)", code: 1)
        }
    }

    func target(_ host: SessionView) throws -> NativeTarget {
        guard let snapshot = host.snapshot, let id = snapshot.all.first(where: { snapshot.name($0) == name }),
              let captured = snapshot.nativeTarget(id) else {
            throw NSError(domain: "native callback target \(name) was not published", code: 1)
        }
        return captured
    }
}

extension FrameObserver {
    private func queueRequestSetup(_ h: SessionView, _ session: UnsafeMutableRawPointer, _ label: String) throws {
        let target = try NativeCallbackFixture(kind: .activate, name: label, destination: "").target(h)
        var address = target.target, queued = false
        guard exact_session_press(session, &address, target.authority.raw, &queued), queued else {
            throw NSError(domain: "RequestClose setup press did not queue: \(label)", code: 1)
        }
    }

    func fillAlertQueue(_ host: SessionView, count: Int) -> Int {
        guard let session = host.session else { return 0 }
        for index in 0..<count {
            do {
                try queueRequestSetup(host, session, "Fill queue")
                host.runPosted(shown: true)
            } catch {
                return index
            }
        }
        return count
    }

    func replaceAlertAction(
        _ host: SessionView, target: NativeTarget, close: @escaping (AlertClose) -> Void
    ) -> [String: Any] {
        guard let session = host.session, let snapshot = host.snapshot,
              let part: ExactSceneDialogPart = snapshot.row(target.target.node, .dialogpart),
              let dialog = snapshot.node(part.owner) else { return [:] }
        do {
            try queueRequestSetup(host, session, "Replace alert action")
            let queued = host.dialogues.deliverAlert(target, then: close)
            // Dispatch the earlier input before UIKit runs the queued Activate.
            var published = false
            guard exact_session_run_shown(session, &published), published else { return [:] }
            host.take()
            let replacement = try NativeCallbackFixture(kind: .activate, name: "Dismiss queue alert", destination: "").target(host)
            return [
                "activateQueued": queued,
                "actionReplaced": replacement.target.node != target.target.node
                    || replacement.target.generation != target.target.generation,
                "dialogRetained": host.snapshot?.node(part.owner)?.generation == dialog.generation,
                "dialog": dialog.node,
                "dialogGeneration": dialog.generation,
                "replacementRevision": replacement.target.revision,
                "captureRevision": target.target.revision,
            ]
        } catch {
            return ["error": String(describing: error)]
        }
    }

    func prepareNativeRequest(_ h: SessionView, _ step: String) throws {
        if step != "publish" {
            guard let session = h.session else { throw NSError(domain: "RequestClose setup needs a session", code: 1) }
            try queueRequestSetup(h, session, step)
            var ran = false
            guard exact_session_run_shown(session, &ran), ran else {
                throw NSError(domain: "RequestClose setup press did not run: \(step)", code: 1)
            }
        }
        h.take()
    }

    func startNativeRequest(_ h: SessionView, _ captured: NativeTarget, mode: String) throws -> [String: Any] {
        guard let session = h.session else { throw NSError(domain: "RequestClose needs a session", code: 1) }
        let target = try NativeCallbackFixture.named("retry").target(h)
        let node = target.target.node
        let same = node == captured.target.node && target.target.generation == captured.target.generation
        guard same != (mode == "retry-drop") else {
            throw NSError(domain: "RequestClose retry did not use the expected dialog generation", code: 1)
        }
        if mode == "drop" || mode == "abort" {
            let allowed = try NativeCallbackFixture.named("allowed")
            let warm = try nativeCallback(h, allowed, allowed.target(h), "current", request: 73)
            guard warm["decision"] as? UInt64 == 73, warm["allowed"] as? UInt32 == 1 else {
                throw NSError(domain: "prior RequestClose did not grant permission", code: 1)
            }
        }
        guard let controller = h.dialogues.controllers[node], controller.presentingViewController != nil,
              let presentation = controller.presentationController else {
            throw NSError(domain: "RequestClose needs the presented retry sheet", code: 1)
        }
        if mode == "drop" {
            try queueRequestSetup(h, session, "Replace request sheet")
        }
        var prior = ExactSceneNativeDecision()
        guard exact_session_native_decision(session, &prior) else {
            throw NSError(domain: "RequestClose needs its prior decision", code: 1)
        }
        let revisionBefore = h.snapshot!.header.revision
        let requestBefore = h.dialogues.request
        let turnsBefore = try turns(h).count
        h.dialogues.presentationControllerDidAttemptToDismiss(presentation)
        let queued = h.dialogues.request != requestBefore
        if mode == "drop" {
            var ran = false
            guard queued, exact_session_run_shown(session, &ran), ran, try turns(h).count == turnsBefore + 1 else {
                throw NSError(domain: "the replacement must run after RequestClose posts and before its dispatch", code: 1)
            }
        }
        return ["turnsBefore": turnsBefore + (mode == "drop" ? 1 : 0), "revisionBefore": revisionBefore,
                "queued": queued, "node": node, "priorDecision": prior.request, "presentedBefore": true]
    }

    func checkNativeAbort(_ h: SessionView) throws -> [String: Any] {
        let fixture = try NativeCallbackFixture.named("abort")
        return try nativeCallback(h, fixture, fixture.target(h), "current", request: 51)
    }

    func checkNativeCallback(_ h: SessionView, _ name: String, _ previous: NativeTarget, _ retired: NativeTarget) throws -> [[String: Any]] {
        let fixture = try NativeCallbackFixture.named(name)
        let current = try fixture.target(h)
        guard current.target.node == previous.target.node,
              current.target.generation == previous.target.generation,
              current.target.revision > previous.target.revision,
              retired.target.node == previous.target.node,
              retired.target.generation == previous.target.generation,
              !exact_shown_identity_same(retired.authority.raw, current.authority.raw) else {
            throw NSError(domain: "native callback comparisons need a retained target and a retired construction", code: 1)
        }
        var sameNode = retired.target
        sameNode.revision = current.target.revision
        let identity = NativeTarget(target: sameNode, authority: retired.authority)
        var generation = current
        generation.target.generation += 1
        var future = current
        future.target.revision += 1
        return try [
            ("identity", h.seeded("native-ignores-identity") ? current : identity),
            ("revision", h.seeded("native-ignores-revision") ? current : future),
            ("generation", h.seeded("native-ignores-generation") ? current : generation),
            ("previous", h.seeded("native-ignores-previous") ? future : previous),
        ].enumerated().map { index, sample in
            try nativeCallback(h, fixture, sample.1, sample.0, request: UInt64(40 + index))
        }
    }

    private func nativeCallback(_ h: SessionView, _ fixture: NativeCallbackFixture, _ input: NativeTarget,
                                _ comparison: String, request: UInt64) throws -> [String: Any] {
        guard let session = h.session, let before = h.snapshot?.header.revision else {
            throw NSError(domain: "native callback requires a live UIKit session", code: 1)
        }
        let turnsBefore = try turns(h).count
        var prior = ExactSceneNativeDecision()
        guard exact_session_native_decision(session, &prior) else {
            throw NSError(domain: "native callback needs its decision record", code: 1)
        }
        var queued = false, ran = false, address = input.target
        let start = CACurrentMediaTime()
        if comparison != "current" && comparison != "previous" {
            guard !exact_session_native(session, &address, input.authority.raw, UInt32.max, request, nil, 0, &queued) else {
                throw NSError(domain: "invalid native kind did not set the error slot", code: 1)
            }
        }
        let accepted = Array(fixture.destination.utf8).withUnsafeBufferPointer {
            exact_session_native(session, &address, input.authority.raw, fixture.kind.rawValue, request,
                                 $0.baseAddress, $0.count, &queued)
        }
        let runAccepted = queued ? exact_session_run_shown(session, &ran) : true
        let error = h.sessionError()
        var decision = ExactSceneNativeDecision()
        guard exact_session_native_decision(session, &decision) else {
            throw NSError(domain: "native callback lost its decision record", code: 1)
        }
        if runAccepted && ran { h.take() }
        return [
            "comparison": comparison, "queued": queued, "accepted": accepted, "runAccepted": runAccepted,
            "ran": ran, "turns": try turns(h).count - turnsBefore,
            "publications": (h.snapshot?.header.revision ?? before) - before,
            "milliseconds": (CACurrentMediaTime() - start) * 1000,
            "error": error, "refusal": h.failure?.text ?? "",
            "prior": prior.request, "decision": decision.request,
            "allowed": decision.allowed, "priorAllowed": prior.allowed,
            "url": stringBytes { exact_session_url(session, $0) },
        ]
    }
}

private final class NativeCallbackCaptureBox {
  var value: (shown: NativeTarget, retired: NativeTarget)?
}

extension FrameObserver {
  var nativeCallbackCapture: (shown: NativeTarget, retired: NativeTarget)? {
    get {
      acceptanceObject(NativeCallbackCaptureBox.self, create: NativeCallbackCaptureBox.init).value
    }
    set {
      acceptanceObject(NativeCallbackCaptureBox.self, create: NativeCallbackCaptureBox.init).value =
        newValue
    }
  }
}
