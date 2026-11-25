import UIKit
func measureText(_ bytes: UnsafePointer<UInt8>?, _ count: Int, _ size: Float,
                         _ width: Float, _ output: UnsafeMutablePointer<ExactSceneMetrics>?) {
    guard let bytes = bytes, let output = output else { return }
    let font = UIFont.preferredFont(forTextStyle: .body).withSize(CGFloat(size))
    let label = UILabel()
    label.font = font; label.numberOfLines = 0
    label.text = String(decoding: UnsafeBufferPointer(start: bytes, count: count), as: UTF8.self)
    let measured = label.sizeThatFits(CGSize(width: CGFloat(width), height: .greatestFiniteMagnitude))
    output.pointee = ExactSceneMetrics(width: Float(ceil(measured.width)), height: Float(ceil(measured.height)), baseline: Float(font.ascender))
}
final class SessionView: UIView {
#if SCENE_ADMISSION_ACCEPTANCE && VIEWPORT
    var viewportFrames: [[String: Any]] = []
#endif
    let identity: UInt64
    private(set) var session: UnsafeMutableRawPointer?
#if ALERTS && NAVIGATION && OBSERVATION && !RESIDENT
    var snapshot: Snapshot? = Snapshot()
#else
    private(set) var snapshot: Snapshot? = Snapshot()
#endif
    private(set) var views: [UInt32: UIView] = [:]
#if TEST_IDENTIFIERS
    var testIdentifiers = TestIdentifiers()
#endif
#if APPEARANCE
    var layers: [UInt32: CALayer] = [:]
#endif
#if COLOUR_SCOPES
    var installedColourScopes = Set<UInt32>()
#endif
    private(set) var failure: UILabel?
#if CANVAS
    let canvasBudget = CanvasBackingBudget()
#endif
#if CANVAS_ACCEPTANCE
    lazy var canvasPixels = ResidentCanvasPixels(self)
#endif
#if CANVAS_DEVELOPMENT
    var canvasVisits = 0, canvasRootVisits = 0, canvasViewUpdates = 0
    var canvasWork = CanvasView.Work()
#endif
#if NAVIGATION
    var navigation: [UInt32: UINavigationController] = [:]
    var controllers: [UInt64: UIViewController] = [:]
    var installing = false
#if BACK_GUARDS
    var departingLayers: Set<CALayer> = []
    var pendingGuardedPops: [UInt32: UIViewController] = [:]
#endif
#if ROUTED_PAINT
    var navigationAncestors: [UInt32: Set<UInt32>] = [:]
#endif
#endif
    var acknowledgement: CFRunLoopObserver?
#if DIALOG_COMMANDS
    private var heldDialogPresses: [() -> Void] = []
#endif
#if RESIDENT && (DIALOG_COMMANDS || BACK_GUARDS)
    private var dialogFeatures = 0
    var usesDialogCommands: Bool { (dialogFeatures & 1) != 0 }
    var usesBackGuards: Bool { (dialogFeatures & 2) != 0 }
    private var usesNativeDialogInvokers: Bool { (dialogFeatures & 4) != 0 }
    private let dialogWitness = argument("--dialog-command-witness")
#endif
#if AUTHORED_INERT && RESIDENT && !CANVAS
    let authoredInert = Bundle.main.object(forInfoDictionaryKey: "ExactAuthoredInert") as? Bool
#endif
#if FIELD
    var fieldValues: [UInt32: String] = [:]
    var dirtyFields: [UInt32: String?] = [:]
#if DEVELOPMENT
    var privateFieldCaptures: Set<UInt32> = []
#endif
#if FIELD_CHANGE && (CAPTURED_SHOWN || CANVAS_FIELD_EVENTS)
    var changeDrafts: [UInt32: FieldChangeDraft] = [:]
#endif
    var composingFields: [UInt32: FieldComposition] = [:]
#if FIELD_KEYS
    var heldKeys: [UIKeyboardHIDUsage: UInt32] = [:]
#endif
    var postedRuns = 0
#endif
#if REPORTS
    let reports = ScrollReports()
#endif
#if CLOCK
    let wake = Wake()
#endif
#if LIST_ACCEPTANCE
    var listAcceptance: ListChecks?
#endif
    var viewport = CGSize.zero
    var font = Float(UIFont.preferredFont(forTextStyle: .body).pointSize)
#if VIEWPORT
    var viewportInsets = UIEdgeInsets.zero, viewportUpdatePending = false
#endif
#if SCROLL && VIEWPORT
    var scrollInsets = ViewportScrollInsets()
#endif
#if DEVELOPMENT
    var workHistory: [[String: Any]] = [], workFailures: [String] = []
    var refusedChanges = 0
    var pressSink: ((ExactSceneTarget) -> Void)?
    var textSink: ((ExactSceneTarget) -> Void)?
    var backSink: ((UInt32) -> Void)?
    var revisionWork: [String: [UInt32]] = [:]
#if COLOUR_SCOPES
    var scopeTraversals: [Int] = []
#endif
    var operationWork: [String: Int] = [:]
    var navigationTrace: [[String: Any]] = []
    var afterPresentation: (() -> Void)?
    var presentationIsSettled: Bool {
#if RESIDENT && CANVAS && IMAGES
        acknowledgement == nil && nextOpenFrame == nil
#else
        acknowledgement == nil
#endif
    }
    var seedOverride: String?
    var seed: String { seedOverride ?? argument("--applier-seed") ?? "" }
#endif
    var objectIDs: Set<UInt32> {
#if APPEARANCE
        return Set(views.keys).union(layers.keys)
#else
        return Set(views.keys)
#endif
    }
#if APPEARANCE
    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? { sceneHit(self, point, event) }
#endif
    func seeded(_ name: String) -> Bool {
#if DEVELOPMENT
        return seed == name
#else
        return false
#endif
    }
    init(frame: CGRect, identity: UInt64) {
        self.identity = identity
        super.init(frame: frame)
        backgroundColor = .systemBackground; viewport = frame.size
#if !CANVAS
        do {
#if AUTHORED_INERT && RESIDENT
            guard authoredInert != nil else { throw NSError(domain: "missing authored inert selection; restamp the development bundle", code: 1) }
#endif
#if RESIDENT && (DIALOG_COMMANDS || BACK_GUARDS)
            guard let features = Bundle.main.object(forInfoDictionaryKey: "ExactDialogFeatures") as? Int,
                  (0...7).contains(features) else {
                throw NSError(domain: "missing or invalid dialog selection; restamp the development bundle", code: 1)
            }
            dialogFeatures = seeded("runs-unselected-dialog-features") ? features | 3 : features
#endif
            guard let url = Bundle.main.url(forResource: "hello", withExtension: "plan") else {
                throw NSError(domain: "embed a compiled plan; rebuild the bundle", code: 1)
            }
            let bytes = try Data(contentsOf: url)
#if RESIDENT
            let identity = UInt64.random(in: 1...UInt64.max)
#endif
            session = bytes.withUnsafeBytes { b in createAppSession(b.bindMemory(to: UInt8.self).baseAddress, b.count,
                identity, Float(viewport.width), Float(viewport.height), font) }
#if DEVELOPMENT
            guard let table = Bundle.main.url(forResource: "hello", withExtension: "sites") else { throw NSError(domain: "embed the development site table; rebuild the bundle", code: 1) }
            let sites = try Data(contentsOf: table)
            if !sites.withUnsafeBytes({ exact_session_development_sites(session!, $0.bindMemory(to: UInt8.self).baseAddress, $0.count) }) {
                throw NSError(domain: sessionError(), code: 1)
            }
#endif
#if NOTES && !RESIDENT
            if !CommandLine.arguments.contains("--notes-suite") {
                let fixtures = try Data(contentsOf: Bundle.main.url(forResource: "fixtures", withExtension: "json")!)
                let ok = fixtures.withUnsafeBytes { b in exact_session_fixtures(session!, b.bindMemory(to: UInt8.self).baseAddress, b.count) }
                if !ok { throw NSError(domain: sessionError(), code: 1) }
            }
#endif
            guard session != nil else { throw NSError(domain: "session creation refused; inspect the app log", code: 1) }
#if FIELD_POLICY || FIELD_KEYS || HOVER
            guard installAppInputs(session!) else { throw NSError(domain: sessionError(), code: 1) }
#endif
#if CLOCK && !RESIDENT && !CANVAS
            if !exact_session_live_clock(session!, { hostNow() }) { throw NSError(domain: sessionError(), code: 1) }
            wake.live = true
#endif
#if !VIEWPORT
            take()
#endif
        } catch { refuse(String(describing: error)) }
#endif
    }
#if NAVIGATION || DOCUMENT_HEAD || CANVAS
    override func didMoveToWindow() {
        super.didMoveToWindow()
#if CANVAS
        if window != nil, session == nil {
            do {
                session = try makeMountedCanvasSession()
#if FIELD_POLICY || FIELD_KEYS || HOVER
                guard installAppInputs(session!) else { throw NSError(domain: sessionError(), code: 1) }
#endif
#if !VIEWPORT
                take()
#endif
            } catch { refuse(String(describing: error)) }
        }
#endif
#if DOCUMENT_HEAD
        if snapshot?.header.revision != 0 { presentDocumentTitle() }
#endif
#if NAVIGATION
        var responder: UIResponder? = next
        while responder != nil && !(responder is UIViewController) { responder = responder?.next }
        if let owner = responder as? UIViewController {
            for nav in navigation.values where nav.parent == nil { owner.addChild(nav); nav.didMove(toParent: owner) }
        }
#endif
    }
#endif
#if DEVELOPMENT || SCENE_ADMISSION_ACCEPTANCE
    init(frame: CGRect, holding: Snapshot) {
        identity = 1; snapshot = holding; super.init(frame: frame)
    }
#endif
    required init?(coder: NSCoder) { preconditionFailure("create a session with a viewport") }
#if VECTORS
    var vectorCatalogue: VectorCatalogue?
#endif
#if IMAGES
    let imageLoader = ImageLoader()
    var pendingImageSizes: [UInt32: (ExactSceneNaturalImageSize, String)] = [:]
    var imageSizePosted = false
#if RESIDENT
    var heldImageReport: (ExactSceneNaturalImageSize, String)?
#endif
#if DEVELOPMENT
    var imageBatch: [String: Any] = [:]
    var configuredImages: [UInt32] = []
#endif
#if IMAGE_ACCEPTANCE
    var imageAcceptance: ImageProductChecks?
#endif
#if IMAGE_ACCESSIBILITY_ACCEPTANCE
    var mixedAcceptance: MixedChecks?
#endif
#endif
#if ACCESSIBILITY
    var accessObjects: [UInt32: (UInt32, UIAccessibilityElement)] = [:]
    var presentedStates: [UInt32: UInt32] = [:]
    var openModal: UInt32?
#if DEVELOPMENT
    var announcements: [[String: Any]] = []
#endif
#if ACCESSIBILITY_ACCEPTANCE
    var accessibilityAcceptance: AccessibilityChecks?
#endif
#endif
#if ALERTS
    lazy var dialogues = DialogHost(self)
#if FIELD
    var adoptedPromptFields: Set<UInt32> = []
    func adoptPromptField(_ id: UInt32, _ field: UITextField) {
#if ACCESSIBILITY_HIDDEN || PROMPT_FIELDS
        field.accessibilityElementsHidden = !seeded("prompt-loses-hidden") && views[id]?.accessibilityElementsHidden == true
#endif
        if let replaced = views[id] as? UITextField { retireField(id, replaced) }
        views[id]?.removeFromSuperview();views[id]=field;field.tag=Int(id)
        adoptedPromptFields.insert(id)
        installField(field); fieldFace(id)
#if HOVER
        if let node = snapshot?.node(id) { updateHover(field, node) }
#endif
#if TEST_IDENTIFIERS
        updateTestIdentifier(id)
#endif
    }
#endif
#endif
#if ALERTS_ACCEPTANCE
    var alertAcceptance: AlertChecks?
#endif
#if APPEARANCE_ACCEPTANCE
    var appearanceAcceptance: AppearanceChecks?
#endif
#if NAVIGATION_ACCEPTANCE
    var navigationAcceptance:NavigationChecks?
#endif
#if TABS_ACCEPTANCE
    var tabAcceptance: TabChecks?
#endif
    deinit { dispose() }
    var contentRect: CGRect {
#if VIEWPORT
        if viewportCover {return bounds}
#endif
#if NAV_CHROME
        if let rect=nativeContentRect{return rect}
#endif
#if NAVIGATION
        if let c = navigation.sorted(by: { $0.key < $1.key }).first?.value.topViewController {
            return c.view.convert(c.view.safeAreaLayoutGuide.layoutFrame, to: self)
        }
#endif
        return bounds
    }
    override func traitCollectionDidChange(_ previous: UITraitCollection?) {
        super.traitCollectionDidChange(previous)
        for (id, view) in views { if let label = view as? UILabel { label.font = platformFont(id)
#if TYPOGRAPHY
            styleText(label, id)
#endif
        } }
        for id in views.keys { controlFace(id) }
#if CANVAS && COLOUR_SCOPES
        if traitCollection.hasDifferentColorAppearance(comparedTo: previous) {
            DispatchQueue.main.async { [weak self] in self?.refreshAppearance() }
        } else { refreshAppearance() }
        setNeedsLayout()
#else
        refreshAppearance(); setNeedsLayout()
#endif
#if CANVAS
        if traitCollection.hasDifferentColorAppearance(comparedTo: previous), let session,
           exact_canvas_appearance(session, traitCollection.userInterfaceStyle == .dark) { take() }
#endif
#if ROUTED_PAINT
        if traitCollection.hasDifferentColorAppearance(comparedTo: previous) { navigationAncestors.removeAll(); layoutEntries() }
#endif
#if IMAGES
        for id in views.keys { imageFace(id) }
#endif
    }
    override func layoutSubviews() {
        super.layoutSubviews(); _ = resize(frame)
    }
#if VIEWPORT
    // https://developer.apple.com/documentation/uikit/uiview/safeareainsetsdidchange()
    override func safeAreaInsetsDidChange() {
        super.safeAreaInsetsDidChange()
        scheduleViewportUpdate()
    }
#endif
    func resize(_ frame: CGRect) -> Bool {
        let changed = frame != self.frame
        if changed { self.frame = frame }
#if NAVIGATION
#if ROUTED_PAINT
        if changed { navigationAncestors.removeAll() }
#endif
        if !navigation.isEmpty { layoutEntries() }
#endif
#if RESIDENT
        guard hostStarted && (snapshot?.header.revision ?? 0) > 0 else { return changed } // The listener sized the first scene.
#endif
#if VIEWPORT
        scheduleViewportUpdate()
        return changed
#else
        let font = Float(UIFont.preferredFont(forTextStyle: .body, compatibleWith: traitCollection).pointSize), size = contentRect.size
        guard size.width > 0 && size.height > 0, size != viewport || font != self.font, let session = session else { return changed }
        viewport = size; self.font = font
        if exact_session_resize(session, Float(size.width), Float(size.height), font) { take() }
        else { refuse(sessionError()) }
        return true
#endif
    }
    func sessionError() -> String {
        guard let session = session else { return "session closed; recreate it" }
        return stringBytes { exact_session_error(session, $0) }
    }
#if RESIDENT
    var hostStarted = false
    private var nextOpenFrame: OpenPresentation?
    let hostWitness = HostWitness()
    func takeOpening(_ attempt: OpenPresentation) {
        guard acknowledgement == nil else {
            attempt.finish(.refused("present the previous frame before opening a URL")); return
        }
        let earlierError = sessionError()
        if !earlierError.isEmpty { refuse(earlierError) }
        nextOpenFrame = attempt
        take()
    }
#endif
#if FIELDS_ACCEPTANCE
    var fieldAcceptance: FieldChecks?
#endif
    func take() {
#if VIEWPORT && DEVELOPMENT
        operationWork["viewport-takes", default: 0] += 1
#endif
#if FIELD && DEVELOPMENT
        worked("publication-attempt", 0)
#endif
#if TABS_ACCEPTANCE
        if tabAcceptance == nil && CommandLine.arguments.contains("--tabs-suite") { tabAcceptance = TabChecks(self) }
#endif
#if NAVIGATION_ACCEPTANCE
        if navigationAcceptance == nil && CommandLine.arguments.contains("--navigation-suite"){navigationAcceptance=NavigationChecks(self)}
#endif
#if APPEARANCE_ACCEPTANCE
        if appearanceAcceptance == nil && CommandLine.arguments.contains("--appearance-suite") {appearanceAcceptance=AppearanceChecks(self)}
#endif
#if ALERTS_ACCEPTANCE
        if alertAcceptance == nil && CommandLine.arguments.contains("--alerts-suite") { alertAcceptance=AlertChecks(self) }
#endif
#if FIELDS_ACCEPTANCE
        if fieldAcceptance == nil && CommandLine.arguments.contains("--fields-suite") { fieldAcceptance = FieldChecks(self) }
#endif
#if IMAGE_ACCEPTANCE
        if imageAcceptance == nil && CommandLine.arguments.contains("--image-suite") { imageAcceptance = ImageProductChecks(self) }
#endif
#if LIST_ACCEPTANCE
        if listAcceptance == nil && CommandLine.arguments.contains("--list-suite") { listAcceptance = ListChecks(self) }
#endif
#if IMAGE_ACCESSIBILITY_ACCEPTANCE
        if mixedAcceptance == nil && CommandLine.arguments.contains("--image-accessibility-suite") { mixedAcceptance = MixedChecks(self) }
#endif
#if ACCESSIBILITY_ACCEPTANCE
        if accessibilityAcceptance == nil && CommandLine.arguments.contains("--accessibility-suite") { accessibilityAcceptance = AccessibilityChecks(self) }
#endif
#if RESIDENT
        guard hostStarted else { return }
        let opening = nextOpenFrame; nextOpenFrame = nil
#endif
#if CLOCK
        wake.rearm(self)
#endif
        guard acknowledgement == nil, let session = session else { return }
#if RESIDENT
        opening?.attempts += 1
#endif
#if CANVAS
        let taken = exact_canvas_take(session)
#else
        let taken = exact_session_take(session)
#endif
#if FIELD
        let queuedEdits = fieldEditsQueued(session)
#endif
        guard let raw = taken else {
            let error = sessionError(); if !error.isEmpty { refuse(error) }
#if RESIDENT
#if CANVAS && IMAGES
            if let opening, error.isEmpty, exact_canvas_waiting_on_mount(session) {
                nextOpenFrame = opening
#if CANVAS_ACCEPTANCE
                canvasPixels.exerciseDeferredOpen()
#endif
                return
            }
#endif
            opening?.finish(error.isEmpty ? .presented : .refused(error))
#endif
#if TEST_IDENTIFIERS
            if error.isEmpty { syncTestIdentifiers(session) }
#endif
#if FIELD
            settleFields(queuedEdits)
#endif
            return
        }
#if CANVAS
        let canvasFrame = CanvasFrame(raw)
        var revision = Revision(canvasFrame)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
#else
        var revision = Revision(raw)
#endif
#if DEVELOPMENT
        if revision.header.whole == 0 && ["wrong-base", "drops-refusal", "accepts-wrong-base", "keeps-failure"].contains(seed) {
            revision = Revision(exact_revision_wrong_base(revision.raw)!)
        }
#endif
#if CANVAS_ACCEPTANCE
        if canvasPixels.refuseNextDrawing(revision) { revision = Revision(exact_revision_wrong_base(revision.raw)!) }
#endif
#if DIALOG_COMMANDS && DEVELOPMENT
        let earlyDialogAck: Bool
        if seeded("presents-dialog-before-apply"), revision.header.whole == 0 {
            let h = revision.header
            var ack = ExactSceneAcknowledgement(session: h.session, revision: h.revision, generation: h.generation)
            earlyDialogAck = dialogues.acknowledge(session, &ack)
        } else {
            earlyDialogAck = false
        }
#endif
        do {
#if VECTORS
            if vectorCatalogue == nil { try loadVectors() }
#endif
#if CANVAS
            if canvasFrame.drawingOnly, let snapshot {
#if CANVAS_DEVELOPMENT && CANVAS_ACCEPTANCE
                let seed = canvasPixels.seedSideCopies()
#else
                let seed = false
#endif
                guard exact_canvas_apply_drawing(session, snapshot.raw, revision.raw, seed) else {
                    throw NSError(domain: stringBytes { exact_snapshot_error(snapshot.raw, $0) }, code: 1)
                }
#if CANVAS_FIELD_EVENTS
                snapshot.publishNativeInputs(session)
#endif
            } else {
                try apply(revision)
            }
            canvasFrame.present(self, revision: revision.header.revision)
            failure?.removeFromSuperview(); failure = nil
#if CANVAS_ACCEPTANCE
            canvasPixels.published()
#endif
#else
            try apply(revision)
#if CAPTURED_SHOWN && !ALERTS && !HREFS && !FIELD_KEYS && !HOVER
            if let raw = exact_session_shown_identity(session) { snapshot?.authority = ShownAuthority(raw) }
#endif
#endif
#if FIELD
            settleFields(queuedEdits)
#endif
        } catch {
#if CANVAS_ACCEPTANCE
            canvasPixels.refused(error)
#endif
            var ack = ExactSceneAcknowledgement(session: revision.header.session, revision: revision.header.revision, generation: revision.header.generation)
#if CANVAS
            if revision.header.whole != 0 {
                var message = String(describing: error)
                if !seeded("drops-refusal"), !settleCanvasPublication(session, &ack, refused: true) {
                    message += "; " + sessionError()
                }
#if DEVELOPMENT
                refusedChanges += 1
#endif
#if RESIDENT
                opening?.finish(.refused(message))
#endif
                refuse(message)
                return
            }
#endif
#if RESIDENT
            if let opening {
                refusedChanges += 1
                let message = String(describing: error)
#if CANVAS
                let retry = seed != "drops-refusal" && settleCanvasPublication(session, &ack, refused: true)
#else
                let retry = seed != "drops-refusal" && revision.header.whole == 0 && exact_session_refuse(session, &ack)
#endif
                if retry {
                    if argument("--host-seed") == "misattributes-open-frame-retry" { opening.finish(.refused(message)) }
                    nextOpenFrame = opening
                    take()
                } else {
                    opening.finish(.refused(message)); refuse(message)
                }
                return
            }
#endif
            refuse(String(describing: error))
#if DEVELOPMENT
            refusedChanges += 1
            if seed == "drops-refusal" { return }
#endif
#if CANVAS
            if settleCanvasPublication(session, &ack, refused: true) { take() }
#else
            if revision.header.whole == 0 && exact_session_refuse(session, &ack) { take() }
#endif
            return
        }
#if TEST_IDENTIFIERS
        syncTestIdentifiers(session)
#endif
#if SCENE_ADMISSION_ACCEPTANCE && VIEWPORT
        captureViewportFrame(revision.header.revision)
#endif
#if DIALOG_COMMANDS && DEVELOPMENT
        let holdDialogAck = (seeded("holds-dialog-ack") || seeded("dispatches-before-dialog-ack"))
            && revision.header.whole == 0
            ? CACurrentMediaTime() + 0.4 : 0
        if holdDialogAck != 0 { DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) {} }
#endif
        // The acknowledgement is after this turn's layout and before another input turn.
        // It also waits for UIKit's bar chrome, which can still move after a pop's didShow.
        acknowledgement = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue,
            true, CFIndex.max - 1) { [weak self] observer, _ in
            guard let self = self, let session = self.session, let snapshot = self.snapshot else { CFRunLoopObserverInvalidate(observer); return }
            self.layoutIfNeeded()
#if DIALOG_COMMANDS && DEVELOPMENT
            if holdDialogAck != 0 && CACurrentMediaTime() < holdDialogAck { return }
#endif
#if NAVIGATION_ACCEPTANCE
            self.navigationAcceptance?.captureFirstLateScrollFrame()
#endif
#if NAVIGATION
            if self.barsMoving() && !self.seeded("answers-moving-bar") { return }
#endif
#if ALERTS
            if self.dialogues.moving {return}
#endif
            CFRunLoopObserverInvalidate(observer)
            let h = snapshot.header
            var ack = ExactSceneAcknowledgement(session: h.session, revision: h.revision, generation: h.generation)
#if DEVELOPMENT
            if self.seed == "never-acknowledges" {
#if RESIDENT
                opening?.finish(.refused("acknowledge the open frame after presentation"))
#endif
                self.acknowledgement = nil
#if DIALOG_COMMANDS
                self.heldDialogPresses.removeAll()
#endif
                if self.presentationIsSettled { self.afterPresentation?() }
                return
            }
#endif
#if CANVAS
            let accepted = settleCanvasPublication(session, &ack, refused: false)
#elseif DIALOG_COMMANDS
#if RESIDENT
            let unselectedStart = self.dialogWitness != nil && !self.usesDialogCommands ? CACurrentMediaTime() : 0
            let accepted = self.usesDialogCommands
                ? earlyDialogAck || self.dialogues.acknowledge(session, &ack)
                : exact_session_acknowledge(session, &ack)
            if accepted, !self.usesDialogCommands {
                if self.usesNativeDialogInvokers { self.dialogues.publishRetiredStack() }
                if let witness = self.dialogWitness {
                    self.dialogues.readCommandWork(witness, ack.revision, calls: 0,
                                                   micros: (CACurrentMediaTime() - unselectedStart) * 1_000_000)
                }
            }
#elseif DEVELOPMENT
            let accepted = earlyDialogAck || self.dialogues.acknowledge(session, &ack)
#else
            let accepted = self.dialogues.acknowledge(session, &ack)
#endif
#else
            let accepted = exact_session_acknowledge(session, &ack)
#endif
#if RESIDENT
            if accepted { opening?.finish(.presented) }
            else { let error = self.sessionError(); opening?.finish(.refused(error)); self.refuse(error) }
#else
            if !accepted { self.refuse(self.sessionError()) }
#endif
            self.acknowledgement = nil
#if DIALOG_COMMANDS
            let held = self.heldDialogPresses
            self.heldDialogPresses = []
            if accepted { held.forEach { $0() } }
#endif
#if CANVAS_ACCEPTANCE && IMAGES
            if accepted { self.canvasPixels.acknowledgedImageMount() }
#endif
            DispatchQueue.main.async { [weak self] in
#if CANVAS && IMAGES
                if accepted { self?.flushCanvasImageSizes() }
#endif
                self?.take()
#if DEVELOPMENT
                if self?.presentationIsSettled == true { self?.afterPresentation?() }
#endif
            }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), acknowledgement, .commonModes)
    }
    func worked(_ kind: String, _ id: UInt32) {
#if CANVAS_DEVELOPMENT
        if kind == "updated" { canvasViewUpdates += 1 }
#endif
#if DEVELOPMENT
        revisionWork[kind, default: []].append(id)
        if argument("--navigation-walk") != nil {
            operationWork[kind, default: 0] += 1
            if kind == "navigation-insert" { operationWork["navigation-insert-\(id)", default: 0] += 1 }
        }
#endif
    }
    func apply(_ revision: Revision) throws {
#if NAVIGATION && BACK_GUARDS
        defer { finishGuardedPops() }
#endif
#if IMAGES && DEVELOPMENT
        let imageStart = CACurrentMediaTime(); configuredImages = []
        defer { imageBatch = ["configured": configuredImages, "milliseconds": (CACurrentMediaTime()-imageStart)*1000, "requests": imageLoader.requests] }
#endif
#if APPEARANCE
        CATransaction.begin(); CATransaction.setDisableActions(true); defer { CATransaction.commit() }
#endif
#if NOTES && DEVELOPMENT && !RESIDENT
        let previous = try beginWork()
        defer { if snapshot?.header.revision == revision.header.revision { endWork(previous, revision) } }
#endif
#if DEVELOPMENT
        revisionWork = [:]
#endif
        guard let snapshot = snapshot else { return }
#if NAVIGATION
        guard revision.entries.allSatisfy({ $0.presentation == ScenePresentation.push.rawValue }) else {
            throw NSError(domain: "presentation is not push; add its platform adapter", code: 1)
        }
#else
        guard revision.entries.isEmpty else { throw NSError(domain:"entry rows need the router adapter; select navigation at build",code:1) }
#endif
        let whole = revision.header.whole != 0
#if ACCESSIBILITY_HIDDEN
        let (projectHidden, projectUnmountedHidden) = hiddenProjection(snapshot, revision)
#endif
        guard revision.nodes.allSatisfy({ SceneKind(rawValue: $0.kind) != nil && Int($0.children_offset) + Int($0.children_count) <= revision.children.count }) else { throw NSError(domain: "invalid node or child range; republish valid scene records", code: 1) }
        var geometry: [UInt32] = [], replaced: [UInt32] = [], generations: [UInt32] = [], reordered: [UInt32] = []; var gates = Set<UInt32>()
#if COLOUR_SCOPES
        let appliesScopes = needsColourScopes(revision)
        var reparented: [UInt32]? = appliesScopes ? [] : nil
#if DEVELOPMENT
        if appliesScopes {
            scopeTraversals = [0, 0, snapshot.all.count]
            worked("scope-attempt", 0)
        }
#endif
#endif
#if STATUS_ANNOUNCEMENTS
        var statusMoves: [UInt32] = []
#endif
#if AUTHORED_INERT && RESIDENT && !CANVAS
        var inertRoots: [UInt32]? = authoredInert == true && !whole ? [] : nil
#elseif AUTHORED_INERT
        var inertRoots: [UInt32]? = whole ? nil : []
#elseif STATUS_ANNOUNCEMENTS
        let inertRoots: [UInt32]? = nil
#endif
        for n in revision.nodes {
            let old = snapshot.node(n.node), children = Array(revision.children[Int(n.children_offset)..<Int(n.children_offset) + Int(n.children_count)])
#if AUTHORED_INERT
            if inertRoots != nil && ((old?.flags ?? 0) ^ n.flags) & SceneFlag.authoredInert != 0 { inertRoots?.append(n.node) }
#endif
#if HOVER
            let shapeFlags = SceneFlag.pressable | SceneFlag.scrolls | SceneFlag.nativeHover
#else
            let shapeFlags = SceneFlag.pressable | SceneFlag.scrolls
#endif
            let shape = old == nil || old!.tier != n.tier || old!.kind != n.kind || old!.generation != n.generation || ((old!.flags ^ n.flags) & shapeFlags) != 0
            if shape || old!.frame != n.frame { geometry.append(n.node) }
            if old == nil || old!.flags != n.flags || old!.kind != n.kind || old!.generation != n.generation { gates.insert(n.node) }
            if shape { replaced.append(n.node) }
            if let old = old, old.generation != n.generation { generations.append(n.node) }
            for child in children where snapshot.parent(child) != Int64(n.node) {
                geometry.append(child)
#if STATUS_ANNOUNCEMENTS
                statusMoves.append(child)
#endif
#if COLOUR_SCOPES
                reparented?.append(child)
#endif
            }
            if snapshot.children(n.node) != children { reordered += snapshot.children(n.node) + children }
        }
        let movedRoots = revision.children.prefix(Int(revision.header.roots)).filter { snapshot.parent($0) >= 0 }
        geometry += movedRoots
#if CANVAS_DEVELOPMENT
        let oldRoots = snapshot.all.filter {
            canvasRootVisits += 1
            return snapshot.parent($0) < 0
        }
#else
        let oldRoots = snapshot.all.filter { snapshot.parent($0) < 0 }
#endif
        let rootsChanged = oldRoots != Array(revision.children.prefix(Int(revision.header.roots)))
#if NAVIGATION
        let removedEntries = Set(revision.removals.filter { $0.table == SceneTable.entry.rawValue }.map { $0.key })
#if BACK_GUARDS
#if RESIDENT
        let navChanged = whole || !removedEntries.isEmpty ||
            (usesBackGuards ? changesNavigation(revision.entries, from: snapshot) : !revision.entries.isEmpty)
#else
        let navChanged = whole || !removedEntries.isEmpty || changesNavigation(revision.entries, from: snapshot)
#endif
        let entryChanges = navChanged ? revision.entries : UnsafeBufferPointer(start: nil, count: 0)
#else
        let entryChanges = revision.entries
        let navChanged = whole || !entryChanges.isEmpty || !removedEntries.isEmpty
#endif
        let oldEntries = navChanged ? snapshot.entries : []
        let changedVisits = Set(entryChanges.map { $0.visit }).union(removedEntries)
        let outlets = Set(entryChanges.map { $0.outlet } + oldEntries.filter { changedVisits.contains($0.visit) }.map { $0.outlet })
#if NATIVE_HINTS
        let oldStack = oldEntries.first { $0.presented_stack != 0 }?.presented_stack
        let newStack = entryChanges.first { $0.presented_stack != 0 }?.presented_stack
        let switchesTab = !whole && oldStack != nil && newStack != nil && oldStack != newStack
        let relevantEntries = oldEntries.filter { oldStack == nil || $0.presented_stack != 0 || changedVisits.contains($0.visit) }
        let entryRoots = relevantEntries.filter { e in outlets.contains(e.outlet) || removedEntries.contains(e.visit) }.map { $0.node }
        let entryNodes = Set(relevantEntries.map { $0.node } + entryChanges.map { $0.node }), coveredEntries = Set(entryNodes.filter { snapshot.inert($0) })
        var containers = switchesTab ? Set<Int64>() : Set((entryRoots + entryChanges.map { $0.node }).filter { $0 != 0 }.compactMap { placement($0)?.0 }.map { $0 === self ? -1 : Int64($0.tag) })
#else
        let entryRoots = oldEntries.filter { e in outlets.contains(e.outlet) || removedEntries.contains(e.visit) }.map { $0.node }
        let entryNodes = Set(oldEntries.map { $0.node } + entryChanges.map { $0.node }), coveredEntries = Set(entryNodes.filter { snapshot.inert($0) })
        var containers = Set((entryRoots + entryChanges.map { $0.node }).filter { $0 != 0 }.compactMap { placement($0)?.0 }.map { $0 === self ? -1 : Int64($0.tag) })
#endif
#if ROUTED_PAINT
        let fillChanges = revision.paints.compactMap { paint -> UInt32? in
            let old: ExactScenePaint? = snapshot.row(paint.node, .paint)
            return old?.background_light == paint.background_light && old?.background_dark == paint.background_dark ? nil : paint.node
        } + revision.removals.filter { $0.table == SceneTable.paint.rawValue }.map { UInt32(truncatingIfNeeded: $0.key) }
#endif
#else
        var containers = Set<Int64>()
        let entryNodes = Set<UInt32>(), navChanged = false
#endif
        let removed = revision.removals.filter { $0.table == SceneTable.node.rawValue }.map { UInt32(truncatingIfNeeded: $0.key) }
        if rootsChanged { containers.insert(-1) }
        #if SCROLL || NOTES
        func scrollAncestor(_ id: UInt32) -> UInt32? { var at = snapshot.parent(id); while at >= 0 { if views[UInt32(at)] is UIScrollView { return UInt32(at) }; at = snapshot.parent(at) }; return nil }
        var scrolls = Set(snapshot.subtree(geometry + removed).compactMap { seeded("misses-removed-scroll-ancestor") ? (placement($0)?.0 as? UIScrollView).map { UInt32($0.tag) } : scrollAncestor($0) })
        #endif
#if SCROLL && VIEWPORT && NAV_CHROME
        let insetBarChanges = revision.chrome.compactMap { row in
            ((chrome(row.node)?.bar ?? 2) == 2) != (row.bar == 2) ? row.node : nil
        } + revision.removals.compactMap { removal in
            removal.table == SceneTable.chrome.rawValue ? UInt32(truncatingIfNeeded: removal.key) : nil
        }
#endif
#if STATUS_ANNOUNCEMENTS
        let postStatus = statusProjection(snapshot, revision, moved: statusMoves + movedRoots, entries: navChanged ? entryNodes.sorted() : [], inert: inertRoots ?? [])
#endif
        if seeded("accepts-wrong-base") && revision.header.whole == 0 {
            _ = exact_snapshot_seed_base(snapshot.raw, revision.raw)
        } else {
#if DEVELOPMENT && COLOUR_SCOPES
            if appliesScopes {
                try snapshot.applyMeasuring(revision, &scopeTraversals)
            } else {
                try snapshot.apply(revision)
            }
#else
            try snapshot.apply(revision)
#endif
        }
#if NAVIGATION && BACK_GUARDS
        retainDepartingLayers(removedEntries, replacing: whole ? oldEntries : [], with: snapshot)
        defer { departingLayers.removeAll() }
#endif
#if APPEARANCE
        for id in revision.raising where (views[id] != nil) != (snapshot.node(id).map(snapshot.tier) == .view) && !seeded("keeps-raised-tier") { replaced.append(id); geometry.append(id) }
#endif
        generations.forEach { remove($0) }
        if revision.header.whole != 0 {
            for id in objectIDs where snapshot.node(id) == nil { remove(id) }
        }
        if !seeded("ignores-removal") { removed.forEach { remove($0) } }
#if NAVIGATION
        if navChanged { try presentEntries() }
#if BACK_GUARDS && RESIDENT
        if usesBackGuards { applyBackGuards(revision.entries) }
#elseif BACK_GUARDS
        applyBackGuards(revision.entries)
#endif
#endif
#if (CAPTURED_SHOWN && (HREFS || ALERTS || FIELD_KEYS || HOVER)) || CANVAS_FIELD_EVENTS
        if let session { snapshot.publishNativeInputs(session) }
#endif
        var touched = Set(revision.nodes.map { $0.node })
        touched.formUnion(revision.presented)
#if VECTORS
        touched.formUnion(vectorRoots(revision.vectors.map { $0.node }))
#if VECTOR_ACCEPTANCE
        if seeded("vector-extra-work") { touched.formUnion(vectorRoots(snapshot.all)) }
#endif
#endif
#if APPEARANCE
        reordered += revision.stacking.map { $0.node } + revision.removals.filter { $0.table == SceneTable.paintorder.rawValue }.map { UInt32(truncatingIfNeeded: $0.key) }
#endif
        for removal in revision.removals where removal.table != SceneTable.node.rawValue && removal.table != SceneTable.entry.rawValue {
            touched.insert(UInt32(truncatingIfNeeded: removal.key))
        }
        var ancestors = Set<UInt32>()
        for id in Array(touched) {
            var at = snapshot.parent(id)
            while at >= 0 && ancestors.insert(UInt32(at)).inserted { if snapshot.role(UInt32(at)) != .none, let v = views[UInt32(at)], v.accessibilityLabel != snapshot.name(UInt32(at)) { touched.insert(UInt32(at)) }; at = snapshot.parent(at) }
#if BUTTON
            at = snapshot.parent(id)
            while at >= 0 { if views[UInt32(at)] is UIButton { touched.insert(UInt32(at)) }; at = snapshot.parent(at) }
#endif
        }
#if COLOUR_SCOPES
        var created: [UInt32] = []
        if appliesScopes {
            for id in touched {
                let previous = views[id]
                update(id)
                if let view = views[id], view !== previous { created.append(id) }
            }
        } else {
            for id in touched { update(id) }
        }
#else
        for id in touched { update(id) }
#endif
#if NAVIGATION && NATIVE_HINTS && DEVELOPMENT
        if seeded("tab-visits-all") { for id in snapshot.all { update(id) } }
#endif
#if NAVIGATION
#if NATIVE_HINTS
        var activeEntries = navChanged ? snapshot.entries : []
        if activeEntries.contains(where: { $0.presented_stack != 0 }) { activeEntries.removeAll { $0.presented_stack == 0 } }
        let entryGeometry = navChanged ? entryRoots + activeEntries.filter { outlets.contains($0.outlet) || whole }.map { $0.node } : []
        geometry += entryGeometry
        let entryScope = switchesTab ? [] : entryGeometry
#else
        let entryScope = navChanged ? entryRoots + snapshot.entries.filter { outlets.contains($0.outlet) || whole }.map { $0.node } : []; geometry += entryScope
#endif
#else
        let entryScope: [UInt32] = []
#endif
        let frames = whole || seeded("remounts-all") ? snapshot.all : snapshot.subtree(geometry)
        containers.formUnion(whole ? [] : Set((replaced + reordered + entryScope).compactMap { placement($0)?.0 }.map { $0 === self ? -1 : Int64($0.tag) }))
        let siblings = containers.flatMap { $0 >= 0 ? snapshot.children(UInt32($0)) : Array(revision.children.prefix(Int(revision.header.roots))) }
        let ordered = whole ? frames : snapshot.subtree(siblings)
        let frameSet = Set(frames), orderSet = Set(ordered)
        for id in mountOrder(ordered + frames) where frameSet.contains(id) || orderSet.contains(id) {
            if seeded("skips-descendants") && !touched.contains(id) { continue }
            #if SCROLL || NOTES
            if views[id] is UIScrollView { scrolls.insert(id) }
            if let scroll = scrollAncestor(id) { scrolls.insert(scroll) }
            if let scroll = views[id]?.superview as? UIScrollView { scrolls.insert(UInt32(scroll.tag)) }
            #endif
#if NAVIGATION && NATIVE_HINTS
            if !whole && orderSet.contains(id) && !seeded("skips-sibling-outlet-order"),
               let outlet = navigation[id]?.view, let parent = outlet.superview {
                worked("ordered", id)
                parent.bringSubviewToFront(outlet)
            }
#endif
            mount(id, ordering: orderSet.contains(id), framing: frameSet.contains(id))
#if ACCESSIBILITY_HIDDEN
            worked("hidden-visit", id); projectHidden(id, nil)
#endif
            #if SCROLL || NOTES
            if let scroll = placement(id)?.0 as? UIScrollView { scrolls.insert(UInt32(scroll.tag)) }
            #endif
        }
        #if SCROLL || NOTES
        for id in scrolls { if let scroll = views[id] as? UIScrollView { refresh(scroll) } }
        #endif
#if ACCESSIBILITY_HIDDEN
        if !whole { projectUnmountedHidden() }
#if NAVIGATION
        if navChanged { gates.formUnion(snapshot.subtree(entryNodes.filter { snapshot.node($0) != nil && coveredEntries.contains($0) != snapshot.inert($0) })) }
#endif
        gates.formUnion(snapshot.subtree(reordered))
#else
#if NAVIGATION
        if navChanged { gates.formUnion(snapshot.subtree(entryNodes.filter { snapshot.node($0) != nil && coveredEntries.contains($0) != snapshot.inert($0) }).filter { views[$0]?.accessibilityElementsHidden != snapshot.inert($0) }) }
#endif
        gates.formUnion(snapshot.subtree(reordered).filter { views[$0]?.accessibilityElementsHidden != snapshot.inert($0) })
#endif
#if AUTHORED_INERT
        let (inertNodes, effectiveInert, inputInert) = inertGateProjection(snapshot, inertRoots)
        if !inertNodes.isEmpty && !seeded("misses-inert-gates") { gates.formUnion(inertNodes) }
#else
        let (inertNodes, effectiveInert, inputInert) = ([UInt32](), snapshot.inert, snapshot.inert)
#endif
        if whole || seeded("remounts-all") { gates = Set(snapshot.all) }
#if NAVIGATION
        if seeded("misses-entry-gates") && navChanged && !whole { gates = [] }
#endif
        if !seeded("keeps-failure") { failure?.removeFromSuperview(); failure = nil }
#if ROUTED_PAINT
        if !navigation.isEmpty {
            let changed = Set(geometry + removed + reordered + (seeded("root-paint-stale") ? [] : fillChanges))
            let affected = changed.isEmpty ? outlets : outlets.union(navigationAncestors.compactMap { id, ancestors in
                ancestors.isDisjoint(with: changed) ? nil : id
            })
            if navChanged || !containers.isEmpty || !affected.isEmpty {
                if whole { navigationAncestors.removeAll() } else { for id in affected { navigationAncestors[id] = nil } }
                layoutEntries()
            }
        }
#elseif NAVIGATION
        if !navigation.isEmpty && (navChanged || !containers.isEmpty) { layoutEntries() }
#endif
        for id in gates {
            guard let view = views[id], let n = snapshot.node(id) else { continue }
            worked("gates", id)
            let enabled = !inputInert(id) && n.flags & SceneFlag.disabled == 0
#if FIELD_CHANGE && (CAPTURED_SHOWN || CANVAS_FIELD_EVENTS)
            if !enabled { cancelFieldChange(id) }
#endif
#if HOVER && !VISUAL_STYLE
            view.isUserInteractionEnabled = enabled && acceptsPointerInput(view, n)
#elseif !HOVER
            view.isUserInteractionEnabled = enabled && (!(view is UILabel) || seeded("touching-labels"))
#endif
            (view as? UIControl)?.isEnabled = enabled
#if FIELD && !HOVER
            if view is UITextField { view.isUserInteractionEnabled = enabled && n.flags & SceneFlag.editable != 0 }
#endif
#if BUTTON
            if seeded("button-keeps-enabled-face"), view is UIButton { (view as? UIControl)?.isEnabled = true }
#endif
#if ACCESSIBILITY_HIDDEN
            projectHidden(id, effectiveInert)
            view.accessibilityLabel = snapshot.name(id)
#else
            view.accessibilityElementsHidden = effectiveInert(id); view.accessibilityLabel = snapshot.name(id)
#endif
            view.accessibilityTraits = snapshot.role(id).traits.union(n.flags & SceneFlag.disabled != 0 && !seeded("drops-disabled-trait") ? .notEnabled : [])
#if ACCESSIBILITY
            presentAccess(view, id, inert: effectiveInert(id))
#endif
#if VECTOR_ACCEPTANCE
            vectorAccessibilitySeed(view)
#endif
        }
#if VIEWPORT
        let cover = viewportCover
#if SCROLL && NAV_CHROME
        applyScrollInsets(cover: cover, barChanges: insetBarChanges)
#elseif SCROLL
        applyScrollInsets(cover: cover, barChanges: [])
#endif
#endif
#if NAV_CHROME
        let coverage = whole ? Set(views.keys) : Set(replaced + revision.covered.map { $0.node } + revision.removals.filter { $0.table == SceneTable.covered.rawValue }.map { UInt32(truncatingIfNeeded: $0.key) })
        let chromeChanged = navChanged || !replaced.isEmpty || !revision.chrome.isEmpty || revision.removals.contains { $0.table == SceneTable.chrome.rawValue }
        applyNavigationChrome(changed: chromeChanged, coverage: coverage)
#endif
#if VIEWPORT
        fitViewport(cover: cover)
#endif
#if VISUAL_STYLE
        for id in touched.union(gates) {applyNativeAppearance(id)}
#endif
#if DOCUMENT_HEAD
        let metadataChanged = revision.removals.contains { removal in
            [SceneTable.node, .entry, .documenttitle].contains { $0.rawValue == removal.table }
        }
        if whole || rootsChanged || !reordered.isEmpty || !revision.entries.isEmpty
            || !revision.titles.isEmpty || metadataChanged {
            presentDocumentTitle()
        }
#endif
#if COLOUR_SCOPES
        if let reparented {
            presentColourScopes(revision, mounted: created + replaced + reparented + movedRoots + entryScope)
        }
#endif
#if ACCESSIBILITY
        announceModal()
#endif
#if ALERTS
        dialogues.refresh(replaced: Set(generations))
#endif
#if STATUS_ANNOUNCEMENTS
        postStatus(inertNodes)
#endif
#if ROUTED_PAINT && OBSERVATION && DEVELOPMENT && !RESIDENT
        observePaintCommit()
#endif
    }
    override var accessibilityElements: [Any]? {
        get { rootAccessibility { accessibleContent(nil) } }
        set { super.accessibilityElements = newValue }
    }
#if TEST_IDENTIFIERS
    @available(iOS 17.0, *)
    override var automationElements: [Any]? {
        get { rootAccessibility { accessibleContent(nil, forAutomation: true) } }
        set { super.automationElements = newValue }
    }
#endif
    func accessibleContent(_ root: UInt32?, forAutomation: Bool = false) -> [Any] {
#if ACCESSIBILITY
        return accessibleTree(root, forAutomation: forAutomation)
#else
        return baseAccessibility(root, forAutomation: forAutomation)
#endif
    }
    func refresh(_ scroll: UIScrollView) {
        if seeded("keeps-scroll-extent") { return }
        guard let snapshot = snapshot else { return }
        func extent(_ ids: [UInt32], _ at: CGPoint) -> CGSize {
            ids.compactMap { snapshot.node($0) }.reduce(CGSize.zero) { size, n in
                let frame = n.frame.offsetBy(dx: at.x, dy: at.y)
                let stop = n.flags & SceneFlag.scrolls != 0 || (seeded("stops-scroll-at-view") && views[n.node] != nil)
                let inner = stop ? .zero : extent(snapshot.children(n.node), frame.origin)
                return CGSize(width:max(size.width,frame.maxX,inner.width),height:max(size.height,frame.maxY,inner.height))
            }
        }
        scroll.contentSize = extent(snapshot.children(UInt32(scroll.tag)), .zero)
    }
    func remove(_ id: UInt32) {
#if IMAGES
        if views[id] is SceneImageView && seeded("image-retired-view") { return }
#if !(NAVIGATION && BACK_GUARDS)
        (views[id] as? SceneImageView)?.cancelImage()
#endif
        pendingImageSizes.removeValue(forKey: id)
#endif
#if FIELD
        if seeded("field-keeps-destroyed"), let field = views[id] as? UITextField { addSubview(field); field.becomeFirstResponder(); return }
#if ALERTS
        adoptedPromptFields.remove(id)
#endif
        if let field = views[id] as? UITextField { retireField(id, field) }
#endif
#if ACCESSIBILITY
        accessObjects.removeValue(forKey: id); presentedStates.removeValue(forKey: id)
#endif
        if views[id] != nil { worked("removed", id) }
#if SCROLL && VIEWPORT
        scrollInsets.remove(id)
#endif
#if NAVIGATION && BACK_GUARDS
        if let view = views.removeValue(forKey: id) { retireNavigationView(view) }
#if APPEARANCE
        if let layer = layers.removeValue(forKey: id), !keepsDepartingAttachment(layer) { layer.removeFromSuperlayer() }
#endif
#else
        views.removeValue(forKey: id)?.removeFromSuperview()
#if APPEARANCE
        layers.removeValue(forKey: id)?.removeFromSuperlayer()
#endif
#endif
    }
    func platformFont(_ id: UInt32) -> UIFont {
        let body = UIFont.preferredFont(forTextStyle: .body, compatibleWith: traitCollection)
        return styledFont(id, headingFont(id) ?? body.withSize(CGFloat(snapshot?.font(id) ?? Float(body.pointSize))))
    }
    func update(_ id: UInt32) {
        guard let snapshot = snapshot, let n = snapshot.node(id) else { return }
        worked("updated", id)
#if APPEARANCE && HOVER
        let tier = n.flags & SceneFlag.nativeHover != 0 ? SceneTier.view : snapshot.tier(n)
#elseif APPEARANCE
        let tier = snapshot.tier(n)
#else
        let tier = n.tier // The core packer refuses every table that raises a tier.
#endif
#if DOCUMENT_HEAD
        let shownTier = n.kind == SceneKind.head.rawValue && seeded("head-mounts-view") ? SceneTier.view : tier
#else
        let shownTier = tier
#endif
        switch shownTier {
        case .nothing:
            if seeded("keeps-tier") { return }
            remove(id)
        case .layer:
#if APPEARANCE
            if views[id] != nil { remove(id) }
            let item = layers[id] ?? CALayer(); layers[id] = item; item.frame = n.frame
#else
            preconditionFailure("UIKit layer tier needs its generated platform projection")
#endif
        case .view:
            var type: UIView.Type = n.flags & SceneFlag.pressable != 0 ? PlatformControl.self : n.flags & SceneFlag.scrolls != 0 ? PlatformScroll.self : (n.kind == SceneKind.box.rawValue ? PlatformBox.self : PlatformLabel.self)
#if IMAGES
            if n.kind == SceneKind.image.rawValue { type = SceneImageView.self }
#endif
#if CANVAS
            if n.kind == SceneKind.canvas.rawValue { type = SceneCanvas.self }
#endif
#if VECTORS
            if n.kind == SceneKind.svg.rawValue { type = SceneVectorView.self }
#endif
#if FIELD
            if n.kind == SceneKind.field.rawValue { type = (views[id] as? UITextField).map { Swift.type(of: $0) } ?? UITextField.self }
#endif
#if BUTTON
            if n.kind == SceneKind.button.rawValue { type = SceneButton.self }
#endif
#if ACCESSIBILITY
            if let progress = progressType(n) { type = progress }
            if recreatesOnState(id) { remove(id) }
#endif
#if HREFS
            if n.kind == SceneKind.text.rawValue, let _:ExactSceneHref=snapshot.row(id,.href) {type=LinkTextControl.self}
#endif
            if let held = views[id], Swift.type(of: held) != type && !seeded("keeps-class") { remove(id) }
#if APPEARANCE
            if layers[id] != nil && views[id] == nil { remove(id) }
#endif
            let view: UIView
            if let held = views[id] { view = held } else {
#if BUTTON
                view = type == SceneButton.self ? SceneButton(type: .system) : type.init()
                (view as? SceneButton)?.host = self
#else
                view = type.init()
#endif
                if n.flags & SceneFlag.pressable != 0 { (view as? UIControl)?.addTarget(self, action: #selector(press(_:)), for: .touchUpInside) }
#if FIELD
                if let field = view as? UITextField { installField(field) }
#endif
#if APPEARANCE
                (view as? SceneScroll)?.host = self; (view as? SceneBox)?.host = self
#endif
#if REPORTS || SNAP
                (view as? UIScrollView)?.delegate = self
#endif
                if let label = view as? UILabel { label.numberOfLines = 0; label.textColor = .label }
            }
            if views[id] == nil {
                worked("created", id)
#if TEST_IDENTIFIERS
                if let identifier = testIdentifier(id) { view.accessibilityIdentifier = identifier }
#endif
            }
            views[id] = view; view.tag = Int(id)
#if HOVER
            updateHover(view, n)
#endif
            if let label = view as? UILabel {
                label.font = platformFont(id); label.text = snapshot.text(id); styleText(label, id)
            }
#if APPEARANCE
            view.isOpaque = false; view.contentMode = .redraw
#endif
            view.accessibilityLabel = snapshot.name(id)
            view.accessibilityTraits = snapshot.role(id).traits.union(n.flags & SceneFlag.disabled != 0 && !seeded("drops-disabled-trait") ? .notEnabled : [])
            view.isAccessibilityElement = snapshot.role(id) != .none
#if ACCESSIBILITY
            presentAccess(view, id)
#endif
        }
        style(id)
        controlFace(id)
#if VECTORS
        vectorFace(id)
#endif
#if HREFS
        hrefFace(id)
#endif
#if IMAGES
        imageFace(id)
#endif
#if APPEARANCE
        if let layer = layers[id], views[id] == nil && layer.superlayer == nil { mount(id) }
#endif
    }
    func placement(_ id: UInt32) -> (UIView, CGRect)? {
        guard let snapshot = snapshot, let n = snapshot.node(id) else { return nil }
        var at = snapshot.parent(id), frame = n.frame, parent: UIView? = nil
#if ALERTS
        if let target=dialogues.parent(id) {parent=target;frame.origin = .zero}
#endif
#if NAVIGATION
        if let entry = snapshot.entries.first(where: { $0.node == id }), let c = controllers[entry.visit] {
            parent = c.view; frame.origin.x += entryContent(entry).minX; frame.origin.y += seeded("under-bar") ? 0 : entryContent(entry).minY
        }
#endif
        while parent == nil && at >= 0 {
            if let view = views[UInt32(at)], !seeded("skips-entry-view") { parent = view }
            else {
                if let node = snapshot.node(at), !seeded("skips-entry-geometry") { frame.origin.x += CGFloat(node.x); frame.origin.y += CGFloat(node.y) }
#if NAVIGATION
                if let entry = snapshot.entries.first(where: { $0.node == UInt32(at) }), let c = controllers[entry.visit] {
                    parent = c.view; frame.origin.x += entryContent(entry).minX; frame.origin.y += seeded("under-bar") ? 0 : entryContent(entry).minY
                }
#endif
            }
            at = snapshot.parent(at)
        }
        return (parent ?? self, frame)
    }
    func mount(_ id: UInt32, ordering: Bool = true, framing: Bool = true) {
        guard let (target, frame) = placement(id) else { return }
        if let object = views[id] {
#if ALERTS && FIELD
            if adoptedPromptFields.contains(id) && !seeded("moves-adopted-field") { return }
#endif
            if (ordering && !seeded("skips-order")) || object.superview !== target { worked("parented", id); target.addSubview(object) }
            if framing { worked("framed", id); object.frame = frame }
#if SCROLL && VIEWPORT
            if object is UIScrollView { locateScrollInset(id, under: target) }
#endif
#if BUTTON
            if seeded("button-intrinsic-frame"), let button = object as? UIButton { button.sizeToFit() }
#endif
        }
#if APPEARANCE
        if let layer = layers[id] { if let view = views[id] { target.layer.insertSublayer(layer, below: view.layer) } else if ordering || layer.superlayer !== target.layer { target.layer.addSublayer(layer) }; layer.frame = frame }
#endif
    }
    @objc func press(_ control: UIControl) {
#if DIALOG_COMMANDS
#if RESIDENT
        let waitsForDialogCommands = usesDialogCommands
#else
        let waitsForDialogCommands = true
#endif
        if waitsForDialogCommands && acknowledgement != nil && !seeded("dispatches-before-dialog-ack") {
            guard heldDialogPresses.count < 64 else { refuse("finish presenting the dialog before pressing again"); return }
            heldDialogPresses.append { [weak self, weak control] in
                guard let self, let control, control.window != nil else { return }
                if let front = self.dialogues.owner(), front !== self.dialogues.hostController() {
                    guard let view = front.viewIfLoaded, control.isDescendant(of: view) else { return }
                }
                self.press(control)
            }
            return
        }
#endif
        guard let snapshot = snapshot, (seeded("accepts-removed-control") || views[UInt32(clamping: control.tag)] === control), let n = snapshot.node(UInt32(control.tag)), !snapshot.inert(n.node), n.flags & SceneFlag.disabled == 0 else { return }
#if HREFS
        if followHref(n.node){return}
#endif
#if ALERTS
        if dialogues.activate(n.node) { return }
#endif
        var target = ExactSceneTarget(revision: snapshot.header.revision, node: n.node, generation: n.generation)
        if seeded("press-without-generation") { target.generation = 0 }
#if DEVELOPMENT
        pressSink?(target)
#if RESIDENT
        hostWitness.delivered()
#endif
#endif
#if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
        if let shown = snapshot.shown(target) { deliverPress(shown) }
#elseif !CAPTURED_SESSION
        guard let session = session else { return }
        if !exact_session_press(session, &target) { refuse(sessionError()) }
        runPosted()
#endif
    }
#if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
    func deliverPress(_ shown: ShownTarget) {
        guard let session else { return }
        var target = shown.target, queued = false
        let accepted = exact_session_press(session, &target, shown.authority.raw, &queued)
        if !accepted {
            refuse(sessionError())
        }
        if queued { runPosted(shown: true) }
    }
#endif
#if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
    func runPosted(shown: Bool = false) {
#if FIELD
        postedRuns += 1
#endif
#if LIST_ACCEPTANCE
        let observeClose = listAcceptance?.postsClose == true
#endif
        DispatchQueue.main.async { [weak self] in
            guard let self = self, let session = self.session else { return }
            var publish = true
#if CANVAS_FIELD_EVENTS
            let accepted = shown ? exact_canvas_run_native(session, &publish) : exact_session_run(session)
#else
            let accepted = shown ? exact_session_run_shown(session, &publish) : exact_session_run(session)
#endif
            if !accepted { self.refuse(self.sessionError()) }
#if FIELD && DEVELOPMENT
            self.worked("input-turn", 0)
#endif
            if publish { self.take() }
#if LIST_ACCEPTANCE
            if accepted && publish && observeClose { self.listAcceptance?.recordCloseWake(self.wake.timer != nil) }
#endif
#if FIELD
            self.postedRuns -= 1
            if !publish { self.settleFields() }
#endif
#if DEVELOPMENT
            if self.presentationIsSettled { self.afterPresentation?() }
#endif
        }
    }
#else
    func runPosted() {
#if FIELD
        postedRuns += 1
#endif
        DispatchQueue.main.async { [weak self] in
            guard let self = self, let session = self.session else { return }
            if !exact_session_run(session) { self.refuse(self.sessionError()) }
#if FIELD && DEVELOPMENT
            self.worked("input-turn", 0)
#endif
            self.take()
#if FIELD
            self.postedRuns -= 1
#endif
#if DEVELOPMENT
            if self.presentationIsSettled { self.afterPresentation?() }
#endif
        }
    }
#endif
    func open(_ location: String) {
        guard let session = session else { return }
        let bytes = Array(location.utf8)
        if bytes.withUnsafeBufferPointer({ exact_session_open(session, $0.baseAddress, $0.count) }) {
#if CANVAS && CLOCK && !RESIDENT
            if !wake.live {
                guard exact_session_live_clock(session, { hostNow() }) else { return refuse(sessionError()) }
                wake.live = true
            }
#endif
#if VIEWPORT
            if let error = prepareOpeningViewport() {
                refuse(error)
                return
            }
#endif
            failure?.removeFromSuperview(); failure = nil; take()
        } else {
#if VIEWPORT
            let error = sessionError()
            if snapshot?.header.revision == 0, !seeded("skip-refused-cold-frame"),
               prepareOpeningViewport() == nil {
                take()
            }
            refuse(error)
#else
            refuse(sessionError())
#endif
        }
    }
    func refuse(_ message: String) {
        NSLog("Exact refused: %@", message)
        let label = failure ?? UILabel(); label.text = message; label.textColor = .label
        label.font = .preferredFont(forTextStyle: .body); label.numberOfLines = 0; label.frame = bounds
        addSubview(label); failure = label
    }
    func dispose() {
        if let acknowledgement = acknowledgement { CFRunLoopObserverInvalidate(acknowledgement) }; acknowledgement = nil
#if DIALOG_COMMANDS
        heldDialogPresses.removeAll()
#endif
#if TEST_IDENTIFIERS
        exact_identifier_cursor_free(testIdentifiers.cursor); testIdentifiers = TestIdentifiers()
#endif
#if CLOCK
        wake.dispose()
#endif
#if REPORTS
        reports.cancel()
#endif
#if IMAGES
        for view in views.values { (view as? SceneImageView)?.cancelImage() }
        pendingImageSizes.removeAll()
#endif
#if ALERTS
        dialogues.resetRequests()
#endif
        snapshot = nil
        if let session = session { exact_session_free(session); self.session = nil }
#if FIELD
        for (id, view) in views { if let field = view as? UITextField { retireField(id, field) } }
        postedRuns = 0
#endif
        views.values.forEach { $0.removeFromSuperview() }; views.removeAll()
#if SCROLL && VIEWPORT
        scrollInsets = ViewportScrollInsets()
#endif
#if COLOUR_SCOPES
        installedColourScopes.removeAll()
#endif
#if APPEARANCE
        layers.values.forEach { $0.removeFromSuperlayer() }; layers.removeAll()
#endif
#if NAVIGATION
        navigation.values.forEach { $0.willMove(toParent: nil); $0.view.removeFromSuperview(); $0.removeFromParent() }
        navigation.removeAll(); controllers.removeAll()
#endif
    }
}
#if NAVIGATION_ACCEPTANCE
extension SessionView {
    func withZeroScrollView(in controller: UIViewController, check: () -> Void) {
        let scroll = UIScrollView()
        let previous = views.updateValue(scroll, forKey: 0)
        controller.view.addSubview(scroll)
        defer {
            views[0] = previous
            scroll.removeFromSuperview()
        }
        check()
    }
}
#endif
