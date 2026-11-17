# Vectors on UIKit

A trial (LLP 1177.019). The product owns the lowering and the view; this trial holds their browser and hand-built oracles. It builds the two
parts of vector drawing that do not depend on how a catalogue attaches to
the scene and the session:

- **The record** (`../../vector/src/record.rs`): what a host needs to draw one `svg`
  subtree, lowered from a compiled plan at build (`../../vector/src/lower.rs`) with the
  kernel's own path, colour and transform readers, so the device links no SVG
  parser. What is not built is refused by name.
- **The drawing** (`../../apple/vectors/swift/VectorView.swift`, `../../apple/vectors/swift/VectorRecord.swift`): a
  UIKit view that draws a record with Core Animation shape layers.
  `swift/Harness.swift` is the trial's app: it lays out the corpus with the
  view or with a hand-built view, and measures first draw, footprint and a
  colour change.

`corpus/` is the parity corpus: 78 `svg`s and 103 shapes (fifteen stroke
icons, the tree's icons, and hand cases for every command, lowering, rule,
cap, join, dash and `preserveAspectRatio`).

```sh
CARGO_TARGET_DIR="$PWD/target" cargo test --locked      # lowering, refusals, arc bound
bun test geometry.test.mjs                               # the record against Chrome, and its seeds
target/debug/vectors-trial census ../../apps             # the tree's svg sites, static and bound
bun simulator.mjs           # the view against Chrome and a hand-built view, 2x and 3x, light and dark, and its seeds
bun simulator.mjs measure   # first draw, footprint and a colour change: 15 and 200 icons, layers and drawing
```

`simulator.mjs` creates its own simulators (an iPhone SE at 2x, an iPhone 17
at 3x) and deletes them after; its results are in `target/pixels.json`, and a
failing cell is kept as `target/diff/*.png` (view, Chrome, difference).
