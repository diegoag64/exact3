# paintChecks silently skips rounded-corner pixel verification when any border side has width zero

**Status:** Closed
**Systems:** apple/tests
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Excluded zero-width border sides from the opaque-border alpha gate in paintChecks so borderless and partially bordered rounded boxes run corner pixel verification.
**Severity:** P2
**Related:** LLP 1184 (Vacuous or bypassed tests)

Verification: verified by reading.

At `ae43d6e8`, `apple/tests/swift/SceneChecks.swift:207` gates the entire rounded-corner pixel check (lines 208–270) on:

```swift
let sides = ["top", "right", "bottom", "left"]
if background[3]==255 && sides.allSatisfy({expected($0+(dark ? "_dark":"_light"))[3]==255}) {
```

It checks all four border colour slots without excluding sides whose border width is zero (`number($0) <= 0`).

### Trigger
Run `comparePresentation` -> `sceneChecks` -> `paintChecks` (`apple/tests/swift/Comparison.swift:70`, `apple/tests/swift/SceneChecks.swift:80,131`) on any node with a `Paint` row whose background is opaque (`alpha == 255`), whose corner radii are non-zero, and where at least one border side has width `0` (for example, any borderless rounded box or partially bordered rounded box emitted by `scene/src/paint.rs:87-112`, or any `Paint { background_light: ..., ..Default::default() }` fixture).

`scene/src/paint.rs:87-96` initializes `let mut colours = [(0, 0); 4];` and only populates `colours[i]` when `widths[i] != 0.`. `apple/src/observation.rs:34` serializes `tables.sides` verbatim into the JSON read by `paintChecks`.

### Actual vs. Expected
- **Actual:** For every zero-width side, `expected($0 + (dark ? "_dark" : "_light"))[3]` is `0`, so `sides.allSatisfy(...)` evaluates to `false`. Lines 208–270 are silently skipped and `paintChecks` reports zero corner failures even if corners are flattened or misrendered.
- **Expected:** `paintChecks` should verify rounded-corner pixel alpha whenever the background fill and all *active* border sides (`number($0) > 0`) are opaque, skipping only when an actually painted fill or border is semi-transparent. This intent is established in the same function: `SceneChecks.swift:186-187` guards border probes with `guard width > 0 else { continue }`, `SceneChecks.swift:214` explicitly filters active borders via `sides.filter { number($0) > 0 }`, and `SceneChecks.swift:217-252` explicitly constructs the reference `CALayer` / even-odd ring for both `widths == [0, 0, 0, 0]` and unequal/partial border widths (mirroring `apple/swift/Style.swift:150-172,195-207`).

### Verification & Siblings Checked
Verified by reading `apple/tests/swift/SceneChecks.swift:131-272`, `apple/tests/swift/Comparison.swift:56-81`, `apple/swift/Style.swift:131-225`, `scene/src/paint.rs:87-113`, and `apple/src/observation.rs:9-37`.

Siblings checked:
- `apple/tests/swift/SceneChecks.swift:186-187` and `214`: both properly gate on `width > 0` / `number($0) > 0`.
- `apple/swift/Style.swift:150,154,218`: properly excludes zero-width sides (`widths.indices.filter { widths[$0] > 0 }`, `for i in 0..<4 where widths[i] > 0`).
- `apple/tests/swift/Drawing.swift:66-73`: full-surface pixel comparison only, no border-alpha gate.
- `apple/tool/tests/canvas/ResidentPixels.swift:606-616`: reads mask path or `cornerRadius`/`maskedCorners` directly, no border-alpha gate.

### Suggested Fix & Regression Test
- Guard inactive sides at `apple/tests/swift/SceneChecks.swift:207`:
  ```swift
  if background[3]==255 && sides.allSatisfy({ number($0) <= 0 || expected($0+(dark ? "_dark":"_light"))[3]==255 }) {
  ```
- Add a borderless rounded-box fixture and a single-sided bordered rounded-box fixture (leaving zero-width side colours at `0`, matching `scene/src/paint.rs`) to `apple/tool/tests/simulator/schema.rs` alongside `applier_schema_refuses_rounded_border_mutations`, and assert that `flattens-corners` / `changes-rounded-border-radius` is refused with `native-pixel alpha differs`.

### Siblings checked

Checked SceneChecks.swift:186-187,214, Style.swift:150,154,218, Drawing.swift:66-73, and apple/tool/tests/canvas/ResidentPixels.swift:606-616; none share the unguarded border-side alpha gate.
