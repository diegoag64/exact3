import UIKit
import Darwin

final class AppCallListener {
    private let listener: HostListener
    private let calls: UnsafeMutableRawPointer
    private var connection = 0
    private var droppedDelivery = false
    private var tapped = false

    init(_ host: SessionView, _ path: String) throws {
        listener = try HostListener(host, path)
        calls = exact_app_calls_create()!
        listener.accepting?.setEventHandler { [weak self] in self?.acceptConnection() }
    }

    deinit { exact_app_calls_free(calls) }

    private func acceptConnection() {
        guard listener.client < 0 else { return }
        listener.acceptConnection()
        let acceptedOn = connection
        listener.reading?.setEventHandler { [weak self] in
            guard let self, self.connection == acceptedOn else { return }
            self.receive()
        }
    }

    private func disconnect() {
        listener.reading?.cancel()
        listener.reading = nil
        Darwin.close(listener.client)
        listener.client = -1
        listener.buffer.removeAll(keepingCapacity: true)
        connection += 1
    }

    private func receive() {
        var bytes = [UInt8](repeating: 0, count: 65536)
        let count = Darwin.read(listener.client, &bytes, bytes.count)
        guard count > 0 else { disconnect(); return }
        listener.buffer.append(contentsOf: bytes.prefix(count))
        guard listener.buffer.count <= 2_097_152 else { disconnect(); return }
        guard let end = listener.buffer.firstIndex(of: 10) else { return }
        let record = Data(listener.buffer[..<end])
        listener.buffer.removeSubrange(...end)
        let receivedOn = connection
        listener.settled { [self] in
            guard connection == receivedOn else { return }
            if !exchangeAppCalls(record) { listener.act(record) }
        }
    }

    private func exchangeAppCalls(_ record: Data) -> Bool {
        guard let wire = (try? JSONSerialization.jsonObject(with: record)) as? [String: Any], wire["app_calls"] != nil else {
            return false
        }
        let seed = listener.seed
        let answer = record.withUnsafeBytes { bytes in
            stringBytes {
                exact_app_calls_exchange(calls, listener.host.session!, bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, seed == "abort-app-call", $0)
            }
        }
        guard var value = (try? JSONSerialization.jsonObject(with: Data(answer.utf8))) as? [String: Any] else {
            listener.send(["error": "the resident engine did not return an app-call record"])
            return true
        }
        let receivedOn = connection
        listener.settled { [self] in
            guard connection == receivedOn else { return }
            let revision = listener.host.snapshot?.header.revision ?? 0
            value["at"] = ["applied": revision, "presented": revision]
            let client = FileHandle(fileDescriptor: listener.client, closeOnDealloc: false)
            do {
                if (seed == "truncate-app-call-answer" || seed == "drop-app-call-answer"),
                   !droppedDelivery,
                   let delivery = (wire["app_calls"] as? [String: Any])?["deliver"],
                   delivery is [String: Any],
                   (value["appCalls"] as? [String: Any])?["verdict"] as? String == "Accepted" {
                    droppedDelivery = true
                    if seed == "truncate-app-call-answer" { try client.write(contentsOf: Data("{".utf8)) }
                    disconnect()
                    return
                }
                var bytes = try JSONSerialization.data(withJSONObject: value)
                bytes.append(10)
                try client.write(contentsOf: bytes)
                if seed == "tap-app-call-from-uikit", wire["app_calls"] as? String == "inspect", !tapped {
                    tapped = true
                    DispatchQueue.main.async { [weak self] in self?.tapFixtureButton() }
                }
            } catch { NSLog("listener answer refused: %@", String(describing: error)) }
        }
        return true
    }

    private func tapFixtureButton() {
        let host = listener.host
        guard let button = host.views.first(where: { id, view in
            view is UIButton && host.snapshot?.name(id) == "Replace"
        })?.value as? UIControl, let window = button.window else {
            NSLog("app-call tap fixture has no mounted Replace button")
            return
        }
        do { try pointPress(button, in: window) }
        catch { NSLog("app-call tap fixture refused: %@", String(describing: error)) }
    }
}

typealias ResidentListener = AppCallListener
