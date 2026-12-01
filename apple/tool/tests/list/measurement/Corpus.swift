import UIKit
import os

typealias TextMeasurement = (
  UnsafePointer<ExactSceneMeasureRun>?, Int, UnsafePointer<ExactSceneMeasureParagraph>?,
  UnsafePointer<UInt8>?, Int, Float, UnsafeMutablePointer<ExactSceneMetrics>?
) -> Void

#if !DEVELOPMENT
  func offMainMeasurementsAgree() -> Bool {
    let done = DispatchSemaphore(value: 0)
    let matches = OSAllocatedUnfairLock(initialState: false)
    Thread.detachNewThread {
      defer { done.signal() }
      var style = ExactSceneResolvedStyle()
      style.size = 17
      style.weight = 400
      let text = Array("Uncached callback".utf8)
      var run = ExactSceneMeasureRun(style: style, text_offset: 0, text_count: UInt32(text.count))
      var paragraph = ExactSceneMeasureParagraph()
      paragraph.strut = style
      var expected = ExactSceneMetrics()
      referenceStyledText(&run, 1, &paragraph, text, text.count, 84, &expected)
      var first = ExactSceneMetrics()
      var second = ExactSceneMetrics()
      measureStyledText(&run, 1, &paragraph, text, text.count, 84, &first)
      measureStyledText(&run, 1, &paragraph, text, text.count, 84, &second)
      matches.withLock { $0 = equalMetrics(first, expected) && equalMetrics(second, expected) }
    }
    return done.wait(timeout: .now() + 10) == .success && matches.withLock { $0 }
  }
#endif

func equalMetrics(_ a: ExactSceneMetrics, _ b: ExactSceneMetrics) -> Bool {
  a.width.bitPattern == b.width.bitPattern && a.height.bitPattern == b.height.bitPattern
    && a.baseline.bitPattern == b.baseline.bitPattern
}

func measurementCorpus(_ measure: TextMeasurement) -> [String: Any] {
  let texts = [
    ["Prices"], ["A longer text that wraps at several widths."], ["two\nlines"],
    ["مرحبا بالعالم"], ["رقم 123 is this way"], ["abc עברית 123"],
    ["👨‍👩‍👧‍👦 👍🏿 e\u{301}"], ["こんにちは世界"], ["繁體中文 한글"], [""], [" \t "],
    ["wide style ", "different italic"], ["i", "iiiiii"], ["a ", "\n字字字"],
  ]
  var cases = 0
  var differences = [String]()
  for alignment: UInt32 in 0...4 {
    for (index, parts) in texts.enumerated() {
      var strut = ExactSceneResolvedStyle()
      strut.size = 13
      strut.weight = 400
      var bytes = [UInt8]()
      let runs = parts.enumerated().map { offset, text in
        var style = strut
        if offset == 1 || index % 4 == 0 {
          style.size = 18.5
          style.weight = 700
          style.slant = SceneKernelFontStyle.italic.rawValue
          style.spacing = 0.375
        }
        let start = bytes.count
        bytes.append(contentsOf: text.utf8)
        return ExactSceneMeasureRun(
          style: style, text_offset: UInt32(start), text_count: UInt32(bytes.count - start))
      }
      if bytes.isEmpty { bytes.append(0) }
      for clamp: UInt32 in 0...3 {
        var p = ExactSceneMeasureParagraph()
        p.strut = strut
        p.alignment = alignment
        p.direction = index % 3 == 0 ? SceneKernelDirection.rtl.rawValue : 0
        p.clamp = clamp
        p.overflow = index % 2 == 0 ? 1 : 0
        p.whitespace = UInt32(index % 5)
        if index % 3 == 1 {
          p.strut.line_height_set = 1
          p.strut.line_height = 17.25
        }
        var natural = ExactSceneMetrics()
        referenceStyledText(runs, runs.count, &p, bytes, bytes.count, .infinity, &natural)
        for width in [
          .infinity, 0, 1, 20, 60, max(0, natural.width - 1), natural.width,
          natural.width + 1, natural.width + 200,
        ] {
          var actual = ExactSceneMetrics()
          var reference = ExactSceneMetrics()
          measure(runs, runs.count, &p, bytes, bytes.count, width, &actual)
          referenceStyledText(runs, runs.count, &p, bytes, bytes.count, width, &reference)
          cases += 1
          if !equalMetrics(actual, reference) {
            differences.append(
              "\(index) align \(alignment) clamp \(clamp) offer \(width), actual \(actual), reference \(reference)"
            )
          }
        }
      }
    }
  }
  // The widths are distinct and deliberately narrow so no result can bypass sizing.
  // Reverse the spacing transition and include slices of a single arena.
  let arena = Array("tracking tracking tracking".utf8)
  let transitions: [(Float, UInt32)] = [(3, 0), (0, 0), (0, 9), (3, 18), (0, 18), (3, 9)]
  for (index, transition) in transitions.enumerated() {
    var style = ExactSceneResolvedStyle()
    style.size = 17
    style.weight = 400
    style.spacing = transition.0
    var run = ExactSceneMeasureRun(style: style, text_offset: transition.1, text_count: 8)
    var p = ExactSceneMeasureParagraph()
    p.strut = style
    p.direction = SceneKernelDirection.rtl.rawValue
    let width = Float(1_000 + index)
    var actual = ExactSceneMetrics()
    var expected = ExactSceneMetrics()
    measure(&run, 1, &p, arena, arena.count, width, &actual)
    referenceStyledText(&run, 1, &p, arena, arena.count, width, &expected)
    cases += 1
    if !equalMetrics(actual, expected) {
      differences.append("tracking transition \(index): \(actual) vs \(expected)")
    }
  }
  return ["cases": cases, "differences": differences]
}

func cacheReadings(_ measure: TextMeasurement, _ calls: () -> Int, _ held: () -> Int)
  -> [String: Any]
{
  var style = ExactSceneResolvedStyle()
  style.size = 14
  style.weight = 400
  var paragraph = ExactSceneMeasureParagraph()
  paragraph.strut = style
  let text = String(repeating: "paragraph fragment ", count: 100)
  let arena = Array((text + String(repeating: "unused", count: 800)).utf8)
  let fragmentStart = calls()
  let bytesBefore = held()
  var differences = 0
  for word in 0..<200 {
    let first = word.isMultiple(of: 2)
    let offset = (word / 2) * 19 + (first ? 0 : 10)
    var run = ExactSceneMeasureRun(
      style: style, text_offset: UInt32(offset), text_count: first ? 9 : 8)
    run.style.spacing = (word / 2).isMultiple(of: 2) ? 0 : 2
    var actual = ExactSceneMetrics()
    var expected = ExactSceneMetrics()
    measure(&run, 1, &paragraph, arena, arena.count, .infinity, &actual)
    referenceStyledText(&run, 1, &paragraph, arena, arena.count, .infinity, &expected)
    if !equalMetrics(actual, expected) { differences += 1 }
  }
  let fragments = calls() - fragmentStart
  let fragmentBytes = held() - bytesBefore
  let word = Array("Shared 漢字".utf8)
  var run = ExactSceneMeasureRun(style: style, text_offset: 0, text_count: UInt32(word.count))
  func compare() {
    var actual = ExactSceneMetrics()
    var expected = ExactSceneMetrics()
    measure(&run, 1, &paragraph, word, word.count, .infinity, &actual)
    referenceStyledText(&run, 1, &paragraph, word, word.count, .infinity, &expected)
    if !equalMetrics(actual, expected) { differences += 1 }
  }
  var language = [Int]()
  if #available(iOS 17.0, *) {
    for tag in ["ja", "zh-Hant"] {
      UITraitCollection(typesettingLanguage: Locale.Language(identifier: tag)).performAsCurrent {
        let start = calls()
        compare()
        compare()
        language.append(calls() - start)
      }
    }
  }
  var alignment = [Int]()
  if #available(iOS 26.0, *) {
    run.style.size = 15
    paragraph.strut = run.style
    for setting in [false, true] {
      UITraitCollection(resolvesNaturalAlignmentWithBaseWritingDirection: setting)
        .performAsCurrent {
          let start = calls()
          compare()
          compare()
          alignment.append(calls() - start)
        }
    }
  }
  compare()
  let beforeWarning = calls()
  NotificationCenter.default.post(
    name: UIApplication.didReceiveMemoryWarningNotification, object: nil)
  let afterWarning = held()
  compare()
  return [
    "fragmentCalls": fragments, "fragmentBytes": fragmentBytes, "language": language,
    "alignment": alignment, "bytesAfterWarning": afterWarning,
    "callsAfterWarning": calls() - beforeWarning, "differences": differences,
  ]
}

func dynamicTypeReadings(_ measure: TextMeasurement, _ calls: () -> Int) -> [String: Any] {
  let bytes = Array("Scaled text".utf8)
  var paragraph = ExactSceneMeasureParagraph()
  var style = ExactSceneResolvedStyle()
  style.size = 14
  style.weight = 400
  var run = ExactSceneMeasureRun(style: style, text_offset: 0, text_count: UInt32(bytes.count))
  var sizes = [[Float]]()
  var measurements = [Int]()
  var differences = 0
  for category: UIContentSizeCategory in [.small, .accessibilityExtraExtraExtraLarge] {
    let traits = UITraitCollection(preferredContentSizeCategory: category)
    traits.performAsCurrent {
      for points in [
        Float(14),
        Float(UIFont.preferredFont(forTextStyle: .body, compatibleWith: traits).pointSize),
      ] {
        run.style.size = points
        paragraph.strut = run.style
        let start = calls()
        var actual = ExactSceneMetrics()
        var expected = ExactSceneMetrics()
        measure(&run, 1, &paragraph, bytes, bytes.count, .infinity, &actual)
        referenceStyledText(&run, 1, &paragraph, bytes, bytes.count, .infinity, &expected)
        if !equalMetrics(actual, expected) { differences += 1 }
        var repeated = ExactSceneMetrics()
        measure(&run, 1, &paragraph, bytes, bytes.count, .infinity, &repeated)
        if !equalMetrics(repeated, expected) { differences += 1 }
        measurements.append(calls() - start)
        sizes.append([actual.width, actual.height, actual.baseline])
      }
    }
  }
  return ["metrics": sizes, "calls": measurements, "differences": differences]
}

func capacityReadings(_ measure: TextMeasurement, _ held: () -> (Int, Int))
  -> [String: Any]
{
  func fill(_ count: Int, _ featureBytes: Int) -> [Int] {
    NotificationCenter.default.post(
      name: UIApplication.didReceiveMemoryWarningNotification, object: nil)
    var run = ExactSceneMeasureRun()
    var paragraph = ExactSceneMeasureParagraph()
    let arena = [UInt8](repeating: 65, count: max(1, featureBytes))
    paragraph.strut.features_count = UInt32(featureBytes)
    for value in 0..<count {
      paragraph.indent = Float(value)
      var actual = ExactSceneMetrics()
      measure(&run, 0, &paragraph, arena, arena.count, .infinity, &actual)
    }
    let (bytes, entries) = held()
    return [entries, bytes]
  }
  return ["entries": fill(4_200, 0), "bytes": fill(800, 2_000)]
}
