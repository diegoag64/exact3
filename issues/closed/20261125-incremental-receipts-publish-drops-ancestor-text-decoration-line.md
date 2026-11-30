# Incremental Receipts::publish drops ancestor text-decoration-line updates for descendant TextStyle rows

**Status:** Closed
**Systems:** scene incremental receipt publication (`exact_typography`)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Retained effective per-node `text-decoration-line` masks in `Receipts` and propagated changes to descendant `Text` and `Field` nodes across style edits and reparenting, with differential tests against `walk()`.
**Severity:** P2
**Related:** LLP 1184 (Two sources of truth)

Verification: verified by running.

At `9166f412`, `scene/src/walk.rs:343, 440-451` computes `TextStyle.decoration` under `cfg(exact_typography)` by walking upward from each `Text` or `Field` node through `parent` and bitwise-ORing each ancestor's `style.text_decoration_line`:

```rust
fn text_decoration(kernel: &Kernel, node: u32) -> u32 {
    let mut at = Some(node);
    let mut lines = 0;
    while let Some(id) = at {
        lines |=
            kernel.node(id).expect("decoration node is live").style.text_decoration_line as u32;
        at = kernel.node(id).expect("decoration node is live").parent;
    }
    lines
}
```

In `kernel/tables/schema.json:3623-3630`, `text_decoration_line` is declared without `"inherited": true`, `"text": true`, or `"layout": true` (matching CSS, where `text-decoration-line` is not formally inherited as a computed style even though decorations propagate visually to descendants). Consequently, `Op::SetStyle` and `Op::ClearStyle` (`kernel/src/txn.rs:852-859, 874-880`) pass `changed` to `propagate_inherited` (`kernel/src/txn/inherited.rs:17`), which filters by `StyleMask::INHERITED` and returns immediately without touching descendants. `Receipts::publish` (`scene/src/receipts.rs:81-106, 600-618`) seeds `dirty` only from `receipt.created`, `receipt.touched`, and `layouts_since`, so descendant `Text` and `Field` nodes are never re-recorded when an ancestor's `text-decoration-line` changes.

### Triggering sequence
With `cfg(exact_typography)` enabled, build a tree `View(1) -> View(2) -> Text(3, "hello")`, lay out, publish and acknowledge revision 1 through `Producer::publish`, then apply `Op::SetStyle` setting `StyleId::TextDecorationLine` to `"underline"` on parent `View(2)` (or start with `"underline"` on `View(2)` and apply `Op::ClearStyle` for `StyleId::TextDecorationLine`) and call `Producer::publish` again.

### Actual vs. expected
- **Actual:** `kernel.apply` records `receipt.touched = [2]` only. `Producer::publish` re-records `View(2)` (which emits no `TextStyle` row), never visits `Text(3)`, and returns `Ok(None)`, leaving `TextStyle(3).decoration` stale at `0` after `SetStyle("underline")` (or `1` after `ClearStyle`).
- **Expected:** `Producer::publish` publishes an updated `TextStyle(3)` row matching `walk()` (`decoration == 1` after `SetStyle("underline")`, `decoration == 0` after `ClearStyle`), upholding the `Receipts::publish` == `walk()` equivalence invariant (`scene/tests/receipts.rs:1`) and the ancestor decoration propagation implemented by `scene/src/walk.rs:440-451`.

### Verification and siblings checked
Verified by running a standalone probe compiled with `--cfg exact_typography` against `9166f412` on both `exact-scene` and `exact-scene-images`:
- `exact-scene` `SetStyle("underline")` on parent `2`: `receipt.touched = [2]`, `Producer::publish` returned `None`, snapshot `decoration = Some(0)` vs `walk()` `decoration = Some(1)`.
- `exact-scene` `ClearStyle` on parent `2`: `Producer::publish` returned `None`, snapshot `decoration = Some(1)` vs `walk()` `decoration = Some(0)`.
- `exact-scene-images` (`scene/src/images.rs:24-25, 30-31`, which compiles the same `receipts.rs` and `walk.rs`) reproduced identically: `Producer::publish` returned `None`, snapshot `decoration = Some(0)` vs `walk()` `decoration = Some(1)`.

Other ancestor style reads in `scene/src/` checked:
- `scene/src/walk.rs:196-207` (`text_authors`) reads `TextColor`, `FontSize`, `FontWeight`, `TextAlign`, and `Direction`; all five are `"inherited": true` in `kernel/tables/schema.json`, so `propagate_inherited` touches descendants.
- `scene/src/canvas_colour.rs:8` (`scoped_tint`) reads `AccentColor`, which is `"inherited": true` (`kernel/tables/schema.json:4189-4195`), and `ColorScheme` is also `"inherited": true` (`4554-4559`).
- `scene/src/native_effects.rs:67` reads non-inherited ancestor `ScrollSnapType` (covered separately in C011).

### Suggested fix and regression test
Keep `text_decoration_line` non-inherited in `kernel/tables/schema.json` (preserving CSS computed-style semantics), and propagate invalidation for `StyleId::TextDecorationLine` either by recording affected descendants (or a `decoration_changed` list on `CommitReceipt`) in `kernel/src/txn.rs`, or by retaining each published node's `text_decoration_line` in `Receipts` and dirtying descendant `Text` and `TextInput` nodes whenever a node's `text_decoration_line` changes. Add a differential `Producer::publish` vs `walk()` test under `cfg(exact_typography)` in `scene/tests/receipts.rs` covering `Op::SetStyle` and `Op::ClearStyle` of `StyleId::TextDecorationLine` on an ancestor of `Text` and `TextInput`.

### Siblings checked

scene/src/images.rs:24-25,30-31 (exact-scene-images shares receipts.rs/walk.rs, verified by running as affected); scene/src/walk.rs:196-207 (text_authors: TextColor, FontSize, FontWeight, TextAlign, Direction are all inherited in schema.json); scene/src/canvas_colour.rs:8 (AccentColor and ColorScheme are inherited in schema.json); scene/src/native_effects.rs:67 (ScrollSnapType, tracked in C011)
