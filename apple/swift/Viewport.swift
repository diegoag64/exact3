import UIKit

extension SessionView {
    var viewportCover: Bool {
        let cover = session.map(exact_session_viewport_cover) ?? false
        return seeded("viewport-cover") ? !cover : cover
    }

    func fitViewport() {
        var at: UIResponder? = self
        while let responder = at, !(responder is ScreenController) {
            at = responder.next
        }
        (at as? ScreenController)?.fitViewport(self)
    }

    func prepareOpeningViewport() -> String? {
        if seeded("viewport-stale-open"), snapshot?.header.revision != 0 { return nil }
        fitViewport()
        layoutIfNeeded()
        return reportViewport(publish: false)
    }

    func scheduleViewportUpdate() {
        guard !viewportUpdatePending else { return }
        viewportUpdatePending = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.window?.layoutIfNeeded()
            self.layoutIfNeeded()
            self.viewportUpdatePending = false
#if RESIDENT
            guard self.hostStarted, self.snapshot?.header.revision != 0 else { return }
#endif
            if let error = self.reportViewport(publish: true) { self.refuse(error) }
        }
    }

    private func reportViewport(publish: Bool) -> String? {
        guard let session, window != nil else {
            return publish ? nil : "attach the session view to a window before opening"
        }
        // UIKit's insets describe this view's bounds. Both callers flush pending layout before
        // reading the pair. Two rotations can return to the held geometry before this read.
        // A partial view reports only the overlap with the unsafe edges. A view entirely inside the safe area reports zero.
        // https://developer.apple.com/documentation/uikit/uiview/layoutifneeded()
        // https://developer.apple.com/documentation/uikit/uiview/safeareainsets
        let (size, insets) = (contentRect.size, safeAreaInsets)
        let font = Float(UIFont.preferredFont(forTextStyle: .body, compatibleWith: traitCollection).pointSize)
        guard size.width > 0, size.height > 0 else {
            return publish ? nil : "lay out a positive viewport before opening"
        }
        guard size != viewport || font != self.font || insets != viewportInsets else { return nil }
        var sent = seeded("safe-area-zero") ? UIEdgeInsets.zero : insets
#if DEVELOPMENT
        if seeded("safe-area-invalid"), !publish { sent.top = -1 }
        if seeded("safe-area-mixed-rotation"), publish,
           (size.width > size.height) != (viewport.width > viewport.height) {
            sent = viewportInsets
        }
#endif
        let sample = ExactSafeAreaInsets(top: Float(sent.top), right: Float(sent.right),
                                         bottom: Float(sent.bottom), left: Float(sent.left))
        func send() -> Int32 {
#if DEVELOPMENT
            operationWork["viewport-updates", default: 0] += 1
#endif
            return exact_session_resize_with_insets(
                session, Float(size.width), Float(size.height), font, sample
            )
        }
        let result = send()
#if DEVELOPMENT
        if seeded("safe-area-duplicate") && result > 0 {
            _ = send()
        }
#endif
        guard result >= 0 else { return sessionError() }
        viewport = size
        self.font = font
        viewportInsets = insets
        if publish && result > 0 { take() }
        return nil
    }
}
