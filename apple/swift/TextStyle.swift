import UIKit
func textWeight(_ css: UInt32) -> UIFont.Weight {
    let weights: [UIFont.Weight] = [.ultraLight, .thin, .light, .regular, .medium, .semibold, .bold, .heavy, .black]
    let position = min(8, max(0, CGFloat(css) / 100 - 1)), low = Int(position), high = min(8, low + 1)
    return UIFont.Weight(rawValue: weights[low].rawValue + (weights[high].rawValue - weights[low].rawValue) * (position - CGFloat(low)))
}
func measureStyledText(_ runs: UnsafePointer<ExactSceneMeasureRun>?, _ count: Int,
                       _ paragraph: UnsafePointer<ExactSceneMeasureParagraph>?, _ bytes: UnsafePointer<UInt8>?,
                       _ byteCount: Int, _ width: Float, _ output: UnsafeMutablePointer<ExactSceneMetrics>?) {
    guard let runs = runs, let paragraph = paragraph, let bytes = bytes, let output = output else { return }
    let content = NSMutableAttributedString(string: ""), p = NSMutableParagraphStyle()
    p.alignment = textAlignment(paragraph.pointee.alignment)
    p.baseWritingDirection = paragraph.pointee.direction == SceneKernelDirection.rtl.rawValue ? .rightToLeft : .leftToRight
    var baseline: CGFloat = 0
    for run in UnsafeBufferPointer(start: runs, count: count) {
        let s = run.style
        var font = UIFont.systemFont(ofSize: CGFloat(s.size), weight: textWeight(s.weight))
#if DEVELOPMENT
        if ProcessInfo.processInfo.arguments.contains("weighted-label-measured-regular") { font = .systemFont(ofSize: CGFloat(s.size), weight: .regular) }
#endif
        if s.slant == SceneKernelFontStyle.italic.rawValue, let descriptor = font.fontDescriptor.withSymbolicTraits(.traitItalic) { font = UIFont(descriptor: descriptor, size: CGFloat(s.size)) }
        baseline = max(baseline, font.ascender)
        let text = String(decoding: UnsafeBufferPointer(rebasing: UnsafeBufferPointer(start: bytes, count: byteCount)[Int(run.text_offset)..<Int(run.text_offset + run.text_count)]), as: UTF8.self)
        content.append(NSAttributedString(string: text, attributes: [.font: font, .paragraphStyle: p]))
    }
    let label = UILabel(); label.numberOfLines = Int(paragraph.pointee.clamp); label.attributedText = content
    let measured = label.sizeThatFits(CGSize(width: CGFloat(width), height: .greatestFiniteMagnitude))
    output.pointee = ExactSceneMetrics(width: Float(ceil(measured.width)), height: Float(ceil(measured.height)), baseline: Float(baseline))
}
extension SessionView {
    func textStyle(_ id: UInt32) -> ExactSceneTextStyle? { snapshot?.row(id, .textstyle) }
    func styledFont(_ id: UInt32, _ font: UIFont) -> UIFont {
        guard let row = textStyle(id), row.weight != 0, !seeded("dropped-weight") else { return font }
        if seeded("inherited-weight-lost") && row.own_weight == 0 { return font }
        return .systemFont(ofSize: font.pointSize, weight: textWeight(row.weight))
    }
    func styleText(_ label: UILabel, _ id: UInt32) {
        let alignment = textStyle(id)?.alignment ?? 0
        label.textAlignment = alignment == 0 || seeded("dropped-alignment") ? .natural : textAlignment(alignment - 1)
    }
}
