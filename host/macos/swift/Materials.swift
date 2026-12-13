// The app supplies content and actions. The effect is a backdrop and never owns a hit.
private enum MacMaterial {
  case blur(NSVisualEffectView.Material)
  case glass(clear: Bool, prominent: Bool)
}

private final class MacMaterialView: NSView {
  private var effect: NSView?
  private var tint: (UInt32, UInt32)?
  private var accent = false

  override func hitTest(_ point: NSPoint) -> NSView? { nil }

  private func use<T: NSView>(_ type: T.Type, make: () -> T) -> T {
    if let current = effect as? T { return current }
    effect?.removeFromSuperview()
    let next = make()
    next.autoresizingMask = [.width, .height]
    next.setAccessibilityElement(false)
    addSubview(next)
    effect = next
    return next
  }

  func configure(_ material: MacMaterial, row: ExactSceneMaterial, radius: CGFloat, active: Bool) {
    switch material {
    case .glass(let clear, let prominent):
      if #available(macOS 26.0, *) {
        let glass = use(NSGlassEffectView.self) { NSGlassEffectView(frame: bounds) }
        glass.style = clear ? .clear : .regular
        glass.cornerRadius = radius
        tint = row.tinted != 0 ? (row.tint_light, row.tint_dark) : nil
        accent = prominent
        #if compiler(>=6.4)
          if #available(macOS 27.0, *) {
            glass.effectIsInteractive = row.interactive == 2 || (row.interactive == 0 && active)
          }
        #endif
        updateTint()
      } else {
        blur(clear ? .underWindowBackground : .popover, radius)
      }
    case .blur(let style):
      blur(style, radius)
    }
  }

  private func blur(_ style: NSVisualEffectView.Material, _ radius: CGFloat) {
    let blur = use(NSVisualEffectView.self) {
      let view = NSVisualEffectView(frame: bounds)
      view.blendingMode = .withinWindow
      view.state = .followsWindowActiveState
      view.wantsLayer = true
      return view
    }
    blur.material = style
    blur.layer?.cornerRadius = radius
    blur.layer?.cornerCurve = .continuous
    blur.layer?.masksToBounds = radius > 0
  }

  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    updateTint()
  }

  func updateTint() {
    if #available(macOS 26.0, *), let glass = effect as? NSGlassEffectView {
      if let tint {
        glass.tintColor = packedNSColor(macViewIsDark(self) ? tint.1 : tint.0)
      } else {
        glass.tintColor = accent ? .controlAccentColor : nil
      }
    }
  }
}

// AppKit merges only descendants of the container's contentView. Keep the
// same flipped coordinates as the scene, including when a toolbar wraps.
private final class MacGlassContent: NSView {
  weak var owner: SceneBoxView?
  override var isFlipped: Bool { true }
}

func macGlassContent(_ view: NSView) -> NSView? {
  if #available(macOS 26.0, *), view is SceneBoxView,
    let group = view.subviews.first as? NSGlassEffectContainerView
  {
    return group.contentView
  }
  return nil
}

func macGlassOwner(_ view: NSView) -> UInt32? {
  (view as? MacGlassContent)?.owner?.nodeId
}

func isAppBackdropSubview(_ view: NSView) -> Bool {
  if #available(macOS 26.0, *), view is NSGlassEffectContainerView { return true }
  return view is MacMaterialView
}

func removeAppMaterialFromBox(_ box: SceneBoxView) {
  if let backdrop = box.subviews.first, isAppBackdropSubview(backdrop) {
    backdrop.removeFromSuperview()
  }
}

func applyAppMaterialOnBox(_ box: SceneBoxView, _ id: UInt32, _ snapshot: Snapshot) {
  guard let row: ExactSceneMaterial = snapshot.row(id, .material) else {
    removeAppMaterialFromBox(box)
    return
  }
  if #available(macOS 26.0, *), row.group != 0 {
    let group: NSGlassEffectContainerView
    if let mounted = box.subviews.first as? NSGlassEffectContainerView {
      group = mounted
    } else {
      removeAppMaterialFromBox(box)
      group = NSGlassEffectContainerView(frame: box.bounds)
      group.autoresizingMask = [.width, .height]
      let content = MacGlassContent(frame: box.bounds)
      content.owner = box
      content.autoresizingMask = [.width, .height]
      group.contentView = content
      box.addSubview(group, positioned: .below, relativeTo: box.subviews.first)
    }
    group.spacing = CGFloat(row.group_spacing)
    return
  }
  guard let material = macBackdrop(row) else {
    removeAppMaterialFromBox(box)
    return
  }
  let background: MacMaterialView
  if let mounted = box.subviews.first as? MacMaterialView {
    background = mounted
  } else {
    removeAppMaterialFromBox(box)
    background = MacMaterialView(frame: box.bounds)
    background.autoresizingMask = [.width, .height]
    box.addSubview(background, positioned: .below, relativeTo: box.subviews.first)
  }
  let radius = CGFloat(box.paint?.top_left_x ?? (row.button_style == 0 ? 0 : 8))
  background.configure(
    material, row: row, radius: radius, active: box.isPressable && !box.isDisabled)
}

func refreshAppMaterialAppearance(_ box: SceneBoxView, _ ap: NSAppearance?) {
  (box.subviews.first as? MacMaterialView)?.updateTint()
}
