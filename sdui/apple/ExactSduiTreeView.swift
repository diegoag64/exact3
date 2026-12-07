// Profile-split, keyed, 120 Hz native UIKit renderer for `ProjectedScene` (`LLP 1219.002` D2).
// Attached opt-in via `apple/tool/src/build/sdui.rs` (`P9`: 0 B on `hello`).
import ExactVectors
import Foundation
import UIKit

public enum ExactSduiProfile: String {
  case firstParty = "first_party"
  case sandboxed = "sandboxed"
}

public struct ExactSduiIslandHost {
  public let rootView: UIView
  public let slotContainer: UIStackView?

  public init(rootView: UIView, slotContainer: UIStackView? = nil) {
    self.rootView = rootView
    self.slotContainer = slotContainer
  }
}

public struct ExactSduiProjectedIsland: Decodable {
  public let component: String
  public let slot: String
}

public struct ExactSduiProjectedChart: Decodable {
  public let mark: UInt8
  public let seriesIdx: UInt16
}

public struct ExactSduiProjectedAction: Decodable {
  public let kind: String
  public let name: String?
  public let assignments: Int?
  public let emit: String?
}

public struct ExactSduiProjectedNode: Decodable {
  public let nodeIdx: UInt16
  public let parentIdx: UInt16?
  public let slot: UInt32
  public let tag: String
  public let style: UInt32?
  public let text: String?
  public let label: String?
  public let value: String?
  public let numberValue: Double?
  public let boolValue: Bool?
  public let placeholder: String?
  public let ariaLabel: String?
  public let boundCell: UInt16?
  public let min: Double?
  public let max: Double?
  public let step: Double?
  public let island: ExactSduiProjectedIsland?
  public let chart: ExactSduiProjectedChart?
  public let chartIndex: UInt32?
  public let action: ExactSduiProjectedAction?
}

public struct ExactSduiProjectedScene: Decodable {
  public let arenaId: UInt32
  public let profile: String
  public let skeletonId: String
  public let revision: UInt32
  public let nodes: [ExactSduiProjectedNode]
}

private final class ChartHostView: UIView {
  var vectorView: VectorView?
  let scrubLabel = UILabel()

  override init(frame: CGRect) {
    super.init(frame: frame)
    layer.cornerRadius = 10
    backgroundColor = .tertiarySystemBackground
    clipsToBounds = true
    scrubLabel.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
    scrubLabel.textColor = .secondaryLabel
    scrubLabel.text = "Drag chart to scrub (120 Hz, 0 engine wakes)"
    scrubLabel.translatesAutoresizingMaskIntoConstraints = false
    addSubview(scrubLabel)
    NSLayoutConstraint.activate([
      heightAnchor.constraint(equalToConstant: 224),
      scrubLabel.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 8),
      scrubLabel.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -8),
      scrubLabel.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -4),
    ])
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  func apply(record: VectorRecord) {
    if let existing = vectorView {
      existing.update(record: record)
      return
    }
    let vv = VectorView(record: record)
    vv.translatesAutoresizingMaskIntoConstraints = false
    vv.onScrub = { [weak self] target in
      if let target {
        self?.scrubLabel.text = "Scrubbing \(target.label) (0 engine wakes)"
      }
    }
    insertSubview(vv, belowSubview: scrubLabel)
    NSLayoutConstraint.activate([
      vv.topAnchor.constraint(equalTo: topAnchor, constant: 4),
      vv.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 4),
      vv.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -4),
      vv.bottomAnchor.constraint(equalTo: scrubLabel.topAnchor, constant: -4),
    ])
    vectorView = vv
  }
}

private final class SwitchRowView: UIStackView {
  let titleLabel = UILabel()
  let toggle = UISwitch()

  override init(frame: CGRect) {
    super.init(frame: frame)
    axis = .horizontal
    alignment = .center
    spacing = 8
    titleLabel.numberOfLines = 0
    titleLabel.font = .preferredFont(forTextStyle: .body)
    addArrangedSubview(titleLabel)
    addArrangedSubview(toggle)
  }

  @available(*, unavailable)
  required init(coder: NSCoder) { fatalError() }
}

private final class KpiCardView: UIStackView {
  let titleLabel = UILabel()
  let valueLabel = UILabel()

  override init(frame: CGRect) {
    super.init(frame: frame)
    axis = .vertical
    spacing = 2
    isLayoutMarginsRelativeArrangement = true
    directionalLayoutMargins = NSDirectionalEdgeInsets(top: 8, leading: 10, bottom: 8, trailing: 10)
    layer.cornerRadius = 10
    titleLabel.font = .preferredFont(forTextStyle: .caption1)
    titleLabel.textColor = .secondaryLabel
    titleLabel.numberOfLines = 0
    valueLabel.font = .monospacedDigitSystemFont(ofSize: 22, weight: .bold)
    valueLabel.numberOfLines = 0
    addArrangedSubview(titleLabel)
    addArrangedSubview(valueLabel)
  }

  @available(*, unavailable)
  required init(coder: NSCoder) { fatalError() }
}

/// Reusable, profile-split, keyed UIKit renderer for Exact SDUI `ProjectedScene` trees.
public final class ExactSduiTreeView: UIView {
  public static let maxNodes = 512
  public static let maxDepthSandboxed = 16
  public static let maxDepthFirstParty = 32

  public let profile: ExactSduiProfile
  public let arenaId: UInt32
  private weak var bridge: ExactSduiSessionBridge?

  public var onServerAction: ((String, UIButton) -> Void)?
  public var onOpenArtifact: ((UInt16) -> Void)?
  public var onSceneUpdated: ((ExactSduiProjectedScene) -> Void)?

  private let rootStack = UIStackView()
  private var viewsByNode: [UInt16: UIView] = [:]
  private var tagsByNode: [UInt16: String] = [:]
  private var childOrderByParent: [Int: [UInt16]] = [:]
  private var islandBuilders: [String: () -> ExactSduiIslandHost] = [:]
  private var islandInstances: [String: ExactSduiIslandHost] = [:]
  private var buttonHandlers: [UInt16: (UIButton) -> Void] = [:]
  private var sliderHandlers: [UInt16: (Float) -> Void] = [:]
  private var switchHandlers: [UInt16: (Bool) -> Void] = [:]
  private var inputHandlers: [UInt16: (String) -> Void] = [:]
  private var currentSkeletonId: String = ""

  public init(profile: ExactSduiProfile, bridge: ExactSduiSessionBridge, arenaId: UInt32) {
    self.profile = profile
    self.bridge = bridge
    self.arenaId = arenaId
    super.init(frame: .zero)
    rootStack.axis = .vertical
    rootStack.spacing = 10
    rootStack.translatesAutoresizingMaskIntoConstraints = false
    addSubview(rootStack)
    NSLayoutConstraint.activate([
      rootStack.topAnchor.constraint(equalTo: topAnchor),
      rootStack.leadingAnchor.constraint(equalTo: leadingAnchor),
      rootStack.trailingAnchor.constraint(equalTo: trailingAnchor),
      rootStack.bottomAnchor.constraint(equalTo: bottomAnchor),
    ])
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError("init(coder:) is unsupported") }

  public var skeletonId: String { currentSkeletonId }

  /// Register a persistent native Client Island builder for `.firstParty` scenes.
  public func registerIsland(
    component: String,
    slot: String,
    builder: @escaping () -> ExactSduiIslandHost
  ) {
    guard profile == .firstParty else { return }
    islandBuilders["\(component):\(slot)"] = builder
  }

  /// Pull the latest `ProjectedScene` JSON for `arenaId` from `ExactSduiSessionBridge` and reconcile.
  @discardableResult
  public func refreshFromBridge() -> Bool {
    guard let bridge, let data = bridge.copyArenaProjectedSceneJson(arenaId: arenaId) else {
      return false
    }
    return render(projectedSceneJson: data)
  }

  /// Decode, validate against profile & structural ceilings, and reconcile `projectedSceneJson` in place.
  @discardableResult
  public func render(projectedSceneJson data: Data) -> Bool {
    guard let scene = try? JSONDecoder().decode(ExactSduiProjectedScene.self, from: data) else {
      showFallback("Malformed SDUI scene payload refused.")
      return false
    }
    return render(scene: scene)
  }

  @discardableResult
  public func render(scene: ExactSduiProjectedScene) -> Bool {
    if let reason = validate(scene: scene) {
      showFallback(reason)
      return false
    }
    currentSkeletonId = scene.skeletonId

    let liveIds = Set(scene.nodes.map(\.nodeIdx))
    for oldId in Array(viewsByNode.keys) where !liveIds.contains(oldId) {
      if let v = viewsByNode.removeValue(forKey: oldId) {
        v.removeFromSuperview()
      }
      tagsByNode.removeValue(forKey: oldId)
      buttonHandlers.removeValue(forKey: oldId)
      sliderHandlers.removeValue(forKey: oldId)
      switchHandlers.removeValue(forKey: oldId)
      inputHandlers.removeValue(forKey: oldId)
    }

    var childrenByParent: [Int: [UInt16]] = [:]
    for node in scene.nodes {
      let view = obtainView(for: node)
      updateView(view, with: node)
      let pKey = node.parentIdx.map { Int($0) } ?? -1
      childrenByParent[pKey, default: []].append(node.nodeIdx)
    }

    reconcileChildren(parentKey: -1, container: rootStack, childIds: childrenByParent[-1] ?? [])
    for node in scene.nodes {
      let kids = childrenByParent[Int(node.nodeIdx)] ?? []
      if let container = childContainer(for: node) {
        reconcileChildren(parentKey: Int(node.nodeIdx), container: container, childIds: kids)
      }
    }
    onSceneUpdated?(scene)
    return true
  }

  private func validate(scene: ExactSduiProjectedScene) -> String? {
    guard scene.profile == profile.rawValue else {
      return "Profile mismatch refused: expected \(profile.rawValue), got \(scene.profile)."
    }
    guard scene.nodes.count <= Self.maxNodes else {
      return "Node budget exceeded (\(scene.nodes.count) > \(Self.maxNodes))."
    }
    let maxDepth = profile == .sandboxed ? Self.maxDepthSandboxed : Self.maxDepthFirstParty
    var byIdx: [UInt16: ExactSduiProjectedNode] = [:]
    for n in scene.nodes {
      if profile == .sandboxed {
        if n.action?.kind == "server" || n.island != nil || n.tag == "component-island" {
          return "Sandboxed widget attempted privileged FirstParty construct (\(n.tag))."
        }
      }
      byIdx[n.nodeIdx] = n
    }
    for n in scene.nodes {
      var depth = 0
      var cur = n.parentIdx
      var visited = Set<UInt16>([n.nodeIdx])
      while let p = cur {
        depth += 1
        if depth > maxDepth || !visited.insert(p).inserted {
          return "Tree depth/cycle limit exceeded (max \(maxDepth))."
        }
        cur = byIdx[p]?.parentIdx
      }
    }
    return nil
  }

  private func showFallback(_ message: String) {
    for sub in rootStack.arrangedSubviews {
      rootStack.removeArrangedSubview(sub)
      sub.removeFromSuperview()
    }
    viewsByNode.removeAll()
    tagsByNode.removeAll()
    childOrderByParent.removeAll()
    let lbl = UILabel()
    lbl.numberOfLines = 0
    lbl.font = .preferredFont(forTextStyle: .footnote)
    lbl.textColor = .systemRed
    lbl.text = message
    rootStack.addArrangedSubview(lbl)
  }

  private func childContainer(for node: ExactSduiProjectedNode) -> UIStackView? {
    if node.tag == "component-island", let isl = node.island {
      return islandInstances["\(isl.component):\(isl.slot)"]?.slotContainer
    }
    return viewsByNode[node.nodeIdx] as? UIStackView
  }

  private func reconcileChildren(parentKey: Int, container: UIStackView, childIds: [UInt16]) {
    if childOrderByParent[parentKey] == childIds {
      return
    }
    childOrderByParent[parentKey] = childIds
    for sub in container.arrangedSubviews {
      container.removeArrangedSubview(sub)
      sub.removeFromSuperview()
    }
    for cid in childIds {
      if let v = viewsByNode[cid] {
        container.addArrangedSubview(v)
      }
    }
  }

  private func obtainView(for node: ExactSduiProjectedNode) -> UIView {
    if let existing = viewsByNode[node.nodeIdx], tagsByNode[node.nodeIdx] == node.tag {
      return existing
    }
    if let old = viewsByNode.removeValue(forKey: node.nodeIdx) {
      old.removeFromSuperview()
    }
    let idx = node.nodeIdx
    let view: UIView
    switch node.tag {
    case "column", "card", "grid":
      let st = UIStackView()
      st.axis = .vertical
      st.spacing = 8
      if node.tag == "card" {
        st.isLayoutMarginsRelativeArrangement = true
        st.directionalLayoutMargins = NSDirectionalEdgeInsets(
          top: 12, leading: 12, bottom: 12, trailing: 12)
        st.backgroundColor = .secondarySystemBackground
        st.layer.cornerRadius = 12
      }
      view = st
    case "row":
      let st = UIStackView()
      st.axis = .horizontal
      st.spacing = 8
      st.distribution = .fillEqually
      view = st
    case "kpi":
      view = KpiCardView()
    case "button":
      var cfg = UIButton.Configuration.tinted()
      cfg.title = node.label ?? node.text ?? "Action"
      let btn = UIButton(
        configuration: cfg,
        primaryAction: UIAction { [weak self] action in
          guard let self, let sender = action.sender as? UIButton else { return }
          self.buttonHandlers[idx]?(sender)
        }
      )
      view = btn
    case "slider":
      let slider = UISlider()
      slider.addAction(
        UIAction { [weak self, weak slider] _ in
          guard let self, let slider else { return }
          self.sliderHandlers[idx]?(slider.value)
        },
        for: .valueChanged
      )
      view = slider
    case "switch":
      let row = SwitchRowView()
      row.toggle.addAction(
        UIAction { [weak self, weak row] _ in
          guard let self, let row else { return }
          self.switchHandlers[idx]?(row.toggle.isOn)
        },
        for: .valueChanged
      )
      view = row
    case "input":
      let tf = UITextField()
      tf.borderStyle = .roundedRect
      tf.addAction(
        UIAction { [weak self, weak tf] _ in
          guard let self, let tf else { return }
          self.inputHandlers[idx]?(tf.text ?? "")
        },
        for: .editingChanged
      )
      view = tf
    case "chart":
      view = ChartHostView()
    case "preview-card":
      var cfg = UIButton.Configuration.filled()
      cfg.title = node.label ?? node.text ?? "Open Preview"
      let btn = UIButton(
        configuration: cfg,
        primaryAction: UIAction { [weak self] _ in
          self?.onOpenArtifact?(idx)
        }
      )
      view = btn
    case "component-island":
      if profile == .firstParty, let isl = node.island {
        let key = "\(isl.component):\(isl.slot)"
        if let cached = islandInstances[key] {
          view = cached.rootView
        } else if let builder = islandBuilders[key] {
          let built = builder()
          islandInstances[key] = built
          view = built.rootView
        } else {
          let placeholder = UIStackView()
          placeholder.axis = .vertical
          placeholder.spacing = 6
          view = placeholder
        }
      } else {
        view = UIView()
      }
    default:
      let lbl = UILabel()
      lbl.numberOfLines = 0
      lbl.font = .preferredFont(forTextStyle: .body)
      view = lbl
    }
    viewsByNode[idx] = view
    tagsByNode[idx] = node.tag
    return view
  }

  private func updateView(_ view: UIView, with node: ExactSduiProjectedNode) {
    let styleWord = node.style ?? 0
    switch node.tag {
    case "column", "row", "card", "grid":
      if let st = view as? UIStackView {
        applyStylePreset(styleWord, to: st, label: nil)
      }
    case "text", "deferred-slot":
      if let lbl = view as? UILabel {
        let content =
          (node.text?.isEmpty == false ? node.text : nil) ?? node.value ?? node.label ?? ""
        if lbl.text != content { lbl.text = content }
        applyStylePreset(styleWord, to: lbl, label: lbl)
      }
    case "kpi":
      if let kpi = view as? KpiCardView {
        kpi.titleLabel.text = node.label
        kpi.titleLabel.isHidden = (node.label ?? "").isEmpty
        let val = (node.value?.isEmpty == false ? node.value : nil) ?? node.text ?? "—"
        if kpi.valueLabel.text != val { kpi.valueLabel.text = val }
        applyStylePreset(styleWord, to: kpi, label: kpi.valueLabel)
      }
    case "button":
      if let btn = view as? UIButton {
        let title = node.label ?? node.text ?? "Action"
        if btn.configuration?.title != title {
          var cfg = btn.configuration ?? UIButton.Configuration.tinted()
          cfg.title = title
          btn.configuration = cfg
        }
        applyButtonStyle(styleWord, to: btn)
        let idx = node.nodeIdx
        if profile == .firstParty, node.action?.kind == "server", let actName = node.action?.name {
          buttonHandlers[idx] = { [weak self] sender in
            self?.onServerAction?(actName, sender)
          }
        } else if profile == .sandboxed {
          buttonHandlers[idx] = { [weak self] _ in
            guard let self, let bridge = self.bridge else { return }
            _ = bridge.pressWidgetNode(
              arenaId: self.arenaId, nodeIndex: UInt32(idx), userGesture: true)
            self.refreshFromBridge()
          }
        }
      }
    case "slider":
      if let slider = view as? UISlider {
        let minV = Float(node.min ?? 0)
        let maxV = Float(node.max ?? 100)
        if slider.minimumValue != minV { slider.minimumValue = minV }
        if slider.maximumValue != maxV { slider.maximumValue = maxV }
        if !slider.isTracking, let num = node.numberValue {
          let target = Float(num)
          if abs(slider.value - target) > 1e-4 { slider.value = target }
        }
        if let cell = node.boundCell, profile == .sandboxed {
          let step = node.step ?? 0
          sliderHandlers[node.nodeIdx] = { [weak self] raw in
            guard let self, let bridge = self.bridge else { return }
            var v = Double(raw)
            if step > 0 { v = (v / step).rounded() * step }
            _ = bridge.setWidgetNumberCell(arenaId: self.arenaId, cellIndex: cell, value: v)
            self.refreshFromBridge()
          }
        }
      }
    case "switch":
      if let row = view as? SwitchRowView {
        row.titleLabel.text = node.label ?? node.text ?? ""
        if let bv = node.boolValue, row.toggle.isOn != bv {
          row.toggle.isOn = bv
        }
        if let cell = node.boundCell, profile == .sandboxed {
          switchHandlers[node.nodeIdx] = { [weak self] on in
            guard let self, let bridge = self.bridge else { return }
            _ = bridge.setWidgetBoolCell(arenaId: self.arenaId, cellIndex: cell, value: on)
            self.refreshFromBridge()
          }
        }
      }
    case "input":
      if let tf = view as? UITextField {
        tf.placeholder = node.placeholder ?? node.label
        let composing = tf.isFirstResponder && tf.markedTextRange != nil
        if !composing, let val = node.value, tf.text != val {
          tf.text = val
        }
        if let cell = node.boundCell, profile == .sandboxed {
          inputHandlers[node.nodeIdx] = { [weak self] txt in
            guard let self, let bridge = self.bridge else { return }
            _ = bridge.setWidgetStringCell(arenaId: self.arenaId, cellIndex: cell, value: txt)
            self.refreshFromBridge()
          }
        }
      }
    case "chart":
      if let host = view as? ChartHostView, let bridge {
        let ci = node.chartIndex ?? 0
        if let rec = try? bridge.lowerChartVector(
          arenaId: arenaId, chartIndex: ci, size: CGSize(width: 340, height: 200)
        ) {
          host.apply(record: rec)
        }
      }
    default:
      break
    }
    if let aria = node.ariaLabel, !aria.isEmpty {
      view.accessibilityLabel = aria
    }
  }

  private func applyButtonStyle(_ word: UInt32, to btn: UIButton) {
    let surface = word & 0xF
    let tone = (word >> 4) & 0xF
    var cfg = btn.configuration ?? UIButton.Configuration.tinted()
    if surface == 3 {
      cfg.baseBackgroundColor = UIColor.systemBlue.withAlphaComponent(0.16)
      cfg.baseForegroundColor = .systemBlue
    } else if surface == 4 {
      cfg.baseBackgroundColor = UIColor.systemRed.withAlphaComponent(0.16)
      cfg.baseForegroundColor = .systemRed
    } else if surface == 5 {
      cfg.baseBackgroundColor = UIColor.systemGreen.withAlphaComponent(0.16)
      cfg.baseForegroundColor = .systemGreen
    }
    if tone == 2 {
      cfg.baseForegroundColor = .systemBlue
    } else if tone == 3 {
      cfg.baseForegroundColor = .systemGreen
    } else if tone == 5 {
      cfg.baseForegroundColor = .systemRed
    }
    btn.configuration = cfg
  }

  private func applyStylePreset(_ word: UInt32, to view: UIView, label: UILabel?) {
    guard word != 0 else { return }
    let surface = word & 0xF
    let tone = (word >> 4) & 0xF
    let emphasis = (word >> 8) & 0xF
    let padding = (word >> 12) & 0xF
    let gap = (word >> 16) & 0xF
    let align = (word >> 20) & 0xF
    let spaces: [CGFloat] = [0, 4, 8, 12, 16, 24]

    switch surface {
    case 1:
      view.backgroundColor = .secondarySystemBackground
      view.layer.cornerRadius = 12
    case 2:
      view.backgroundColor = .tertiarySystemFill
      view.layer.cornerRadius = 10
    case 3:
      view.backgroundColor = UIColor.systemBlue.withAlphaComponent(0.12)
      view.layer.cornerRadius = 10
    case 4:
      view.backgroundColor = UIColor.systemRed.withAlphaComponent(0.12)
      view.layer.cornerRadius = 10
    case 5:
      view.backgroundColor = UIColor.systemGreen.withAlphaComponent(0.12)
      view.layer.cornerRadius = 10
    case 6:
      view.backgroundColor = .clear
      view.layer.cornerRadius = 10
      view.layer.borderWidth = 1
      view.layer.borderColor = UIColor.separator.cgColor
    case 7:
      view.backgroundColor = .secondarySystemBackground
      view.layer.cornerRadius = 12
      view.layer.shadowOpacity = 0.08
      view.layer.shadowRadius = 6
      view.layer.shadowOffset = CGSize(width: 0, height: 2)
    default:
      break
    }

    if let stack = view as? UIStackView {
      if padding > 0 && Int(padding) < spaces.count {
        let p = spaces[Int(padding)]
        stack.isLayoutMarginsRelativeArrangement = true
        stack.directionalLayoutMargins = NSDirectionalEdgeInsets(
          top: p, leading: p, bottom: p, trailing: p
        )
      }
      if gap > 0 && Int(gap) < spaces.count {
        stack.spacing = spaces[Int(gap)]
      }
      switch align {
      case 1: stack.alignment = .leading
      case 2: stack.alignment = .center
      case 3: stack.alignment = .trailing
      default: stack.alignment = .fill
      }
    }

    if let lbl = label {
      switch tone {
      case 1: lbl.textColor = .secondaryLabel
      case 2: lbl.textColor = .systemBlue
      case 3: lbl.textColor = .systemGreen
      case 4: lbl.textColor = .systemOrange
      case 5: lbl.textColor = .systemRed
      case 6: lbl.textColor = .white
      default: lbl.textColor = .label
      }
      switch emphasis {
      case 1: lbl.font = .preferredFont(forTextStyle: .title3)
      case 2: lbl.font = .preferredFont(forTextStyle: .headline)
      case 3: lbl.font = .preferredFont(forTextStyle: .caption1)
      case 4: lbl.font = .monospacedDigitSystemFont(ofSize: 22, weight: .bold)
      case 5: lbl.font = .monospacedSystemFont(ofSize: 13, weight: .medium)
      case 6: lbl.font = .systemFont(ofSize: 15, weight: .semibold)
      default: lbl.font = .preferredFont(forTextStyle: .body)
      }
    }
  }
}
