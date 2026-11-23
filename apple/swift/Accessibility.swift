import UIKit
// The UIKit presentation of the accessibility roles and states (scene/tables/scene.json, each
// role's `uikit` mapping and each state's): compiled into an app whose plan uses one. Elements
// and containers are answered from the snapshot when UIKit asks; a state change updates the
// element that shows it, so VoiceOver keeps its focus.
extension SessionView {
    func authored(_ id: UInt32) -> ExactSceneAuthored? { snapshot?.row(id, .authored) }
    func accessState(_ id: UInt32) -> UInt32 { authored(id)?.state ?? 0 }
    /// A progress bar's value: the row carries millionths of its range.
    func accessValue(_ id: UInt32) -> Float { Float(authored(id)?.value ?? 0) / 1_000_000 }

    /// The platform control a progress bar is drawn as: UIProgressView with a value, else
    /// UIActivityIndicatorView.
    func progressType(_ n: ExactSceneNode) -> UIView.Type? {
        guard n.kind == SceneKind.progress.rawValue else { return nil }
        return accessState(n.node) & SceneState.valued != 0 ? UIProgressView.self : UIActivityIndicatorView.self
    }

    /// Seed `recreates-on-state`: a state change replaces the view that shows it.
    func recreatesOnState(_ id: UInt32) -> Bool {
        guard seeded("recreates-on-state"), views[id] != nil else { return false }
        return presentedStates[id].map { $0 != accessState(id) } ?? false
    }

    /// The role's traits, the state's and the platform's not-enabled trait on a view the core
    /// applier made; a container role's view is no element.
    func presentAccess(_ view: UIView, _ id: UInt32) {
        guard let snapshot = snapshot, let n = snapshot.node(id) else { return }
        let role = snapshot.role(id), state = accessState(id)
        presentedStates[id] = state
        var traits = role.access?.traits ?? role.traits
        if !seeded("tab-without-selected") { traits.formUnion(stateTraits(state)) }
        if n.flags & SceneFlag.disabled != 0 && !seeded("drops-disabled-trait") { traits.insert(.notEnabled) }
        let name = snapshot.name(id)
        if let bar = view as? UIProgressView {
            if !(seeded("progress-keeps-value") && bar.progress != 0) { bar.setProgress(accessValue(id), animated: false) }
        } else if let spinner = view as? UIActivityIndicatorView {
            // UIKit's own name, "In progress", where the author gave none; no trait.
            traits = []; spinner.accessibilityLabel = name.isEmpty ? nil : name
            if !spinner.isAnimating { spinner.startAnimating() }
        }
        view.accessibilityTraits = traits
#if LANDMARKS
        if role != .region && view.accessibilityContainerType == .landmark {
            view.accessibilityContainerType = .none
            view.accessibilityElements = nil
        }
#endif
        if let access = role.access, !access.element {
            view.isAccessibilityElement = seeded("container-swallows")
            view.accessibilityContainerType = access.container
            view.accessibilityViewIsModal = access.modal && !seeded("dialog-behind-reachable")
        }
        view.accessibilityElementsHidden = snapshot.inert(id) || (state & SceneState.hidden != 0 && !seeded("hidden-reachable"))
    }

    /// The elements under `root` (every root when nil) in reading order: a container role is
    /// one container holding its children, a control's content names it and is not read apart,
    /// a hidden subtree is absent, and an open modal leaves its siblings unreachable.
    func accessibleTree(_ root: UInt32?, forAutomation: Bool = false) -> [Any] {
        guard let snapshot = snapshot else { return [] }
        let content = accessContent(root.map { [$0] } ?? snapshot.all.filter { snapshot.parent($0) < 0 }, within: root, forAutomation: forAutomation)
        let modal = content.last { ($0 as? NSObject)?.accessibilityViewIsModal == true }
        if let modal = modal, !seeded("dialog-behind-reachable") { return [modal] }
        return content
    }

    private func nativeDialogOwnsAccessibility(_ id: UInt32) -> Bool {
#if ALERTS
        return dialogues.row(id)?.commanded == 1 && !seeded("closed-dialog-reachable")
#else
        return false
#endif
    }

    private func accessContent(_ ids: [UInt32], within root: UInt32?, forAutomation: Bool) -> [Any] {
        guard let snapshot = snapshot else { return [] }
        return ids.flatMap { id -> [Any] in
            guard snapshot.node(id) != nil, !snapshot.inert(id) else { return [] }
            if accessState(id) & SceneState.hidden != 0 && !seeded("hidden-reachable") { return [] }
            let role = snapshot.role(id), children = { self.accessContent(snapshot.children(id), within: root, forAutomation: forAutomation) }
            // UIKit owns the presented subtree. A sheet asks for its own contents.
            if nativeDialogOwnsAccessibility(id) { return id == root ? children() : [] }
            if role == .none {
#if TEST_IDENTIFIERS
                if let identified = identifiedContainer(id, forAutomation: forAutomation, children: children) { return identified }
#endif
                return children()
            }
#if LANDMARKS
            // VoiceOver can navigate to the named landmark and read its children in order.
            // https://developer.apple.com/documentation/uikit/uiaccessibilitycontainertype/landmark
            if role == .region && seeded("region-flattens") { return children() }
#endif
            if let access = role.access, !access.element {
                let name = snapshot.name(id)
                let silent = access.container == .none && access.traits.isEmpty && !access.modal
                if silent || (access.named && name.isEmpty) {
#if TEST_IDENTIFIERS
                    if let identified = identifiedContainer(id, forAutomation: forAutomation, children: children) { return identified }
#endif
                    return children()
                }
                // A container role on a view: the view is the container (presentAccess).
                if let view = views[id] {
#if TEST_IDENTIFIERS
                    setContainerElements(view, children(), forAutomation: forAutomation)
#else
                    view.accessibilityElements = children()
#endif
                    return [view]
                }
                guard let container = accessObject(id) else { return children() }
                container.isAccessibilityElement = seeded("container-swallows")
                container.accessibilityLabel = name; container.accessibilityTraits = access.traits
                container.accessibilityContainerType = access.container
                container.accessibilityViewIsModal = access.modal && !seeded("dialog-behind-reachable")
#if TEST_IDENTIFIERS
                setContainerElements(container, children(), forAutomation: forAutomation)
#else
                container.accessibilityElements = children()
#endif
                return [container]
            }
            let element: NSObject
            if let view = views[id] { element = view } else {
                guard let synthesized = accessObject(id) else { return [] }
                let state = accessState(id)
                synthesized.isAccessibilityElement = true; synthesized.accessibilityLabel = snapshot.name(id)
                synthesized.accessibilityTraits = (role.access?.traits ?? role.traits).union(stateTraits(state))
                if role.access?.percent == true, state & SceneState.valued != 0 {
                    synthesized.accessibilityValue = NumberFormatter.localizedString(from: NSNumber(value: accessValue(id)), number: .percent)
                }
                element = synthesized
            }
#if TEST_IDENTIFIERS
            if forAutomation && role.control { setContainerElements(element, children(), forAutomation: true) }
#endif
            return [element] + (role.control ? [] : children())
        }
    }

    /// The element answering for a node without a view, kept while its node is, so a state
    /// change updates it in place.
    func accessObject(_ id: UInt32) -> UIAccessibilityElement? {
        guard let snapshot = snapshot, let n = snapshot.node(id), let (parent, frame) = placement(id) else { return nil }
        let held = accessObjects[id].flatMap { $0.0 == n.generation ? $0.1 : nil }
        let element = held ?? UIAccessibilityElement(accessibilityContainer: parent)
        accessObjects[id] = (n.generation, element)
        element.accessibilityContainer = parent; element.accessibilityFrameInContainerSpace = frame
#if TEST_IDENTIFIERS
        element.accessibilityIdentifier = testIdentifier(id) ?? String(id)
#else
        element.accessibilityIdentifier = String(id)
#endif
        return element
    }

    /// Focus moves into a modal when it opens and back to the screen when it closes, as a
    /// hand-built screen posts it (UIAccessibility.Notification.screenChanged).
    func announceModal() {
        guard let snapshot = snapshot else { return }
        let open = snapshot.order.last { snapshot.role($0).access?.modal == true && !nativeDialogOwnsAccessibility($0) && !snapshot.inert($0) && accessState($0) & SceneState.hidden == 0 }
        guard open != openModal else { return }
        openModal = open
        let argument = open.flatMap { id in
            accessibleTree(nil).first { object in
                if let view = object as? UIView { return view === views[id] }
                if let element = object as? UIAccessibilityElement { return element === accessObjects[id]?.1 }
                return false
            }
        }
        let announced = seeded("modal-without-name") ? nil : argument
        UIAccessibility.post(notification: .screenChanged, argument: announced)
#if DEVELOPMENT
        announcements.append(["notification": "screenChanged", "label": (announced as? NSObject)?.accessibilityLabel ?? ""])
#endif
    }
}
