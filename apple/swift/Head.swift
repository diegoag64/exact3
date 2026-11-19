import UIKit

extension SessionView {
    func presentDocumentTitle() {
        guard let snapshot, let scene = window?.windowScene,
              let screen = window?.rootViewController as? ScreenController,
              screen.sessions.first === self, !seeded("head-drops-title") else { return }
        var count = 0
        let title = exact_snapshot_title(snapshot.raw, &count).map {
            String(decoding: UnsafeBufferPointer(start: $0, count: count), as: UTF8.self)
        }
        // UIKit uses the scene title in the app switcher and in the title bar on a Mac.
        // https://developer.apple.com/documentation/uikit/uiscene/title
        if scene.title != title { scene.title = title }
    }
}
