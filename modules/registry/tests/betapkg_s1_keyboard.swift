// Runs the keyboard adapter's overlap rule (`exactKeyboardOverlap` in `ExactKeyboard.swift`)
// over fixed end frames in a 390 x 844 window and reports every answer that differs.
// `--seed-raw-height` answers the end frame's own height instead (the seed).
// Prints `ran <n> mismatches <m>` and exits nonzero on any mismatch.

import CoreGraphics
import Foundation

let seedRawHeight = CommandLine.arguments.contains("--seed-raw-height")
let window = CGRect(x: 0, y: 0, width: 390, height: 844)
let cases: [(name: String, frame: CGRect, expected: Int64)] = [
  ("offscreen hide frame", CGRect(x: 0, y: 844, width: 390, height: 336), 0),
  ("docked keyboard", CGRect(x: 0, y: 508, width: 390, height: 336), 336),
  ("partly below the window", CGRect(x: 0, y: 700, width: 390, height: 336), 144),
  ("beside the window", CGRect(x: 400, y: 508, width: 390, height: 336), 0),
  ("empty frame", CGRect(x: 0, y: 600, width: 390, height: 0), 0),
  ("covers the whole window", CGRect(x: 0, y: -100, width: 390, height: 1200), 844),
]

var mismatches = 0
for item in cases {
  let answer =
    seedRawHeight
    ? Int64(item.frame.height)
    : exactKeyboardOverlap(keyboardFrame: item.frame, windowBounds: window)
  if answer != item.expected {
    mismatches += 1
    print("\(item.name): answered \(answer), expected \(item.expected)")
  }
}
print("ran \(cases.count) mismatches \(mismatches)")
exit(mismatches == 0 ? 0 : 1)
