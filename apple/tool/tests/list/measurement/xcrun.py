#!/usr/bin/env python3
"""Attach a test-only UIKit oracle and count actual sizing operations."""
import os
from pathlib import Path
import sys

args = sys.argv[1:]


def run_xcrun():
    os.execvpe("xcrun", ["xcrun", *args], {
        **os.environ, "PATH": os.environ["EXACT_TEXT_MEASUREMENT_TOOL_PATH"],
    })


if args[2:3] != ["swiftc"] or "-o" not in args:
    run_xcrun()

fixtures = Path(os.environ["EXACT_TEXT_MEASUREMENT_FIXTURES"])
original = {Path(arg).name: Path(arg) for arg in args if arg.endswith(".swift")}
if "Links.swift" not in original:
    run_xcrun()

staged = Path(args[args.index("-o") + 1]).parent.parent / "measurement-probe"
staged.mkdir(exist_ok=True)
seed = os.environ.get("EXACT_TEXT_MEASUREMENT_SEED", "")


def edit(name, changes):
    source = original[name]
    text = source.read_text()
    for anchor, replacement in changes:
        count = text.count(anchor)
        if count != 1:
            sys.exit(f"{name}: expected one measurement probe anchor {anchor!r}, found {count}")
        text = text.replace(anchor, replacement)
    copy = staged / name
    copy.write_text(text)
    args[args.index(str(source))] = str(copy)


links = original["Links.swift"].read_text()
hook = "func attachAcceptanceSuites() {"
if links.count(hook) != 1:
    sys.exit("expected one acceptance attachment in Links.swift")
edit("Links.swift", [(hook, hook + "\n    attachMeasurementProbe(self)\n")])
args.append(str(fixtures / "Probe.swift"))
if "TextMeasurement.swift" in original:
    args.extend(str(fixtures / name) for name in ["Oracle.swift", "Corpus.swift"])
    start_session = "for i in 0..<count {"
    begin = "\n      let endMeasurement = measurementProbe.beginSession()\n      defer { endMeasurement() }"
    if seed == "session-cache":
        begin += """
      if i == 1 {
        NotificationCenter.default.post(name: UIApplication.didReceiveMemoryWarningNotification, object: nil)
      }
"""
    edit("App.swift", [(start_session, start_session + begin)])
    anchor = "output.pointee = StyledTextMeasurer.shared.measure(styles, paragraph.pointee, arena, width)"
    edits = [
        ("func makeSizingLabel() -> UILabel { UILabel() }",
         "func makeSizingLabel() -> UILabel { MeasuredSizingLabel() }"),
        ("var byteCount: Int { cache?.byteCount ?? 0 }",
         "var byteCount: Int { cache?.byteCount ?? 0 }\n"
         "  var resultCount: Int { cache?.count ?? 0 }\n"
         "  var styleCounts: (Int, Int) { (fonts.count, resources.styleCount) }"),
        ("private var count = 0", "private(set) var count = 0"),
        (
            anchor,
            anchor
            + r"""
      var reference = ExactSceneMetrics()
      referenceStyledText(runs, count, paragraph, bytes, byteCount, width, &reference)
      measurementProbe.compared += 1
      if !equalMetrics(output.pointee, reference) {
        measurementProbe.mismatchCount += 1
        if measurementProbe.differences.count < 12 {
          measurementProbe.differences.append("offer \(width): \(output.pointee) vs \(reference)")
        }
      }
""",
        ),
    ]
    if seed == "exact-offers":
        edits.append(
            (
                "let width: Float = offer == 0 ? .infinity : offer",
                "return measureUncached(runs, paragraph, bytes, offer)\n    let width = offer",
            )
        )
    if seed == "stale-content":
        edits.append(
            (
                "key.baseAddress!.advanced(by: end).copyMemory(\n        from: bytes.baseAddress!.advanced(by: Int(offset)), byteCount: length)",
                "_ = key.baseAddress!.advanced(by: end).initializeMemory(as: UInt8.self, repeating: 0, count: length)",
            )
        )
    if seed == "wide-reuse":
        edits.append(
            (
                "natural.width <= width, canReuseNatural(runs, paragraph, bytes)",
                "natural.width <= width",
            )
        )
    elif seed in ("stale-category", "stale-language", "stale-alignment"):
        field, value, availability = {
            "stale-category": ("preferredContentSizeCategory", ".unspecified", "17.0"),
            "stale-language": ("typesettingLanguage", "nil", "17.0"),
            "stale-alignment": ("resolvesNaturalAlignmentWithBaseWritingDirection", "false", "26.0"),
        }[seed]
        edits.append((
            "let current = UITraitCollection.current",
            f"var current = UITraitCollection.current\n    if #available(iOS {availability}, *) {{\n"
            f"      current = current.modifyingTraits {{ $0.{field} = {value} }}\n    }}",
        ))
    elif seed == "appearance-eviction":
        edits.append((
            "if generation != change || measurementTraitsChanged(current) { clearMeasurements() }",
            "if generation != change || traits?.isEqual(current) != true { clearMeasurements() }",
        ))
    elif seed == "miss-memory-warning":
        edits.append(("forName: UIApplication.didReceiveMemoryWarningNotification",
                      'forName: Notification.Name("omitted-memory-warning")'))
    elif seed == "whole-arena":
        edits.append(("let runSize = MemoryLayout<ExactSceneMeasureRun>.stride",
                      "guard bytes.count <= key.count else { return nil }\n    let runSize = MemoryLayout<ExactSceneMeasureRun>.stride"))
    elif seed == "unbounded-entries":
        edits.append(("private static let capacity = 4_096", "private static let capacity = 8_192"))
    elif seed == "unbounded-bytes":
        edits.append(("private static let byteLimit = 1_024 * 1_024", "private static let byteLimit = 2_048 * 1_024"))
    elif seed == "unbounded-styles":
        edits.append(("if fonts.count == 64", "if fonts.count == 128"))
    edit("TextMeasurement.swift", edits)
    typography = "TextMeasureTypography.swift"
    if typography in original:
        anchor = "private var configured: TypographyLabel?"
        edits = [(anchor, "var styleCount: Int { attributes.count }\n  " + anchor)]
        if seed == "unbounded-styles":
            edits.append(("if attributes.count == 64", "if attributes.count == 128"))
        if seed == "duplicate-sizing":
            anchor = "measuring.attributedText = nil"
            edits.append((
                anchor,
                "_ = label.sizeThatFits(CGSize(width: CGFloat(width), "
                "height: .greatestFiniteMagnitude))\n    " + anchor,
            ))
        edit(typography, edits)
        sizing = "sizeThatFits(size, projection: "
        edit("Typography.swift", [
            (sizing + "UILabel(frame: bounds)", sizing + "MeasuredSizingLabel(frame: bounds)"),
        ])
    else:
        anchor = "private var paragraphs ="
        edit("TextMeasureLabel.swift", [(anchor,
             "var styleCount: Int { paragraphs.compactMap { $0 }.count }\n  " + anchor)])
elif seed:
    sys.exit("measurement seed requires a styled app")
run_xcrun()
