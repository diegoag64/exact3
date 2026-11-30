# `Receipts::publish` and `Host::walk` clobber kept IME composition text when kernel value clears to empty and emit spurious empty `Text` rows when starting empty

**Status:** Closed
**Systems:** scene receipt publication / IME composition retention
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Updated `Receipts::publish` and `Host::walk` to insert non-empty retained composition text and remove `Table::Text` rows when retained composition text is empty, scoping receipt overrides to dirty composing nodes, with regression tests in `engine/interim/tests/presenter.rs`.
**Severity:** P2
**Related:** LLP 1184 (Asymmetric pairs)

Verification: verified by running.

At `9166f412`, `scene/src/walk.rs:297-301, 348-350` represents an empty `Kind::Field` value by omitting its `Table::Text` side-table row, whereas `scene/src/receipts.rs:206-212` (`Receipts::publish`) only mutates an existing entry in `sides.texts` via `sides.texts.get_mut(&u64::from(id))`. The sibling loop in `engine/host/src/lib.rs:304-313` (`Host::walk`) has the same `get_mut` asymmetry.

### Trigger
From `exact_engine_interim::Interim` (using `Host` / `Producer::publish_keeping` and `Host::walk`), mount an `input value=draft` field and begin IME composition (`Event::Observed` with `Observed::Composition`, `Phase::Began`), then mutate `draft` via app logic while composition remains active:

1. **Non-empty → empty:** Start with `draft = "hello"`, begin composition (`Host::observed` at `engine/host/src/lib.rs:584-590` stores `held = "hello"`), then set `draft = ""` via an action.
2. **Empty → non-empty:** Start with `draft = ""` (no `Text` row in the snapshot; `held = ""`), begin composition, then set `draft = "draft"` via an action.

### Actual vs. Expected
- **Case 1 (actual):** `walk::record_selected` omits the `Text` row when `PropId::Value` is `""`. `sides.texts.get_mut(&u64::from(id))` returns `None`, so `sides::Diff` (`scene/src/sides.rs:80-82`) emits `Removal { key: id, table: Table::Text as u32 }`. Applying the revision erases `"hello"` from the consumer's snapshot (`snap.row::<Text>(field)` becomes `None`), clobbering the retained composition value. `Host::walk` similarly drops `texts[field]` to `None`.
- **Case 2 (actual):** `walk::record_selected` emits `(Text::new(id), "draft")`, and `get_mut` overwrites `"draft"` in place with `""`, leaving a non-canonical empty `Text` row `(Text { node: id, text_offset: 0, text_count: 0 }, "")` in `delta.sides.texts`. Because the acknowledged snapshot had no `Text` row for `id`, `Diff` publishes a spurious revision carrying that empty `Text` row. `Host::walk` produces the same non-canonical empty row.
- **Expected:** Per `scene/src/producer.rs:48` ("Publish while retaining platform composition values for the named generations"), `llp/1172.023.000-the-scene.spec.md:285` ("at `completed` or `cancelled`; until then no revision changes that field's text"), `scene/src/walk.rs:348-350` (empty text encoded as row absence), and `rules/RULES.md` P1 (a no-op produces no revision), retaining a composing field's text must preserve a non-empty `held` string even when the kernel value becomes `""`, and omit the `Text` row when `held` is `""` so no spurious revision or empty `Text` row is emitted.

### Verification & Siblings
Verified by reading and by running a standalone probe against the compiled `exact_engine_interim`, `exact_engine_api`, `exact_scene`, and `contract` crates at `9166f412`:
- Case 1 produced `Some(([], [Removal { key: 2, table: 1 }]))`, clearing the applied snapshot's `Text` row from `Some("hello")` to `None` and yielding `Host::walk` `texts[field] = None`.
- Case 2 published a spurious revision with `texts = [Text { node: 2, text_offset: 0, text_count: 0 }]` and yielded `Host::walk` `texts[field2] = Some((Text { .. }, ""))`.

Sibling sites checked:
- `engine/host/src/lib.rs:304-313` (`Host::walk`, used by `WALK`, `Host::current`, and `Host::counted_input_oracle`): same bug (`tables.sides.texts.get_mut`).
- `scene/src/images.rs:24-25`: includes `scene/src/receipts.rs` directly, so `exact-scene-images` shares the bug and will pick up the fix automatically.
- `web/src/control/emission.rs:50`: guards DOM value writes with `!n.composing` directly and has no empty-row encoding asymmetry.
- `apple/swift/Field.swift:234-248`: reads `snapshot.text(id)` against `fieldValues[id]`, so the spurious `Removal` in Case 1 mutates `fieldValues[id]` and triggers `atAssignment` tracking mid-composition.

### Suggested Fix & Regression Test
In `scene/src/receipts.rs:206-212`, only adjust `sides.texts` for composing nodes that are in `dirty` (so unrelated turns do not insert rows absent from `old`/`candidates`), and mirror `walk.rs:348-350`:
```rust
for (&id, (g, _, text)) in composing {
    if dirty.contains(&id) && kernel.node(id).is_some_and(|n| n.key.generation == *g) {
        if text.is_empty() {
            sides.texts.remove(&u64::from(id));
        } else {
            sides.texts.insert(u64::from(id), (Text::new(id), text.clone()));
        }
    }
}
```
Apply the matching insert/remove logic in `engine/host/src/lib.rs:304-313` (`Host::walk`) for nodes present in `tables.items` with matching generation (or attached with matching generation).

Add regression tests in `engine/interim/tests/presenter.rs` covering both (1) non-empty `"hello"` → `""` mid-composition (asserting no `Table::Text` removal in the delta and unchanged `Host::walk` text) and (2) empty `""` → `"draft"` mid-composition (asserting `take_revision()` returns `None` and `Host::walk` has no `Text` row for the field), plus an unrelated node edit while composing to verify no spurious upsert is emitted.

### Siblings checked

Checked engine/host/src/lib.rs:304-313 (Host::walk — confirmed same bug), scene/src/images.rs:24-25 (shares scene/src/receipts.rs), web/src/control/emission.rs:50 (safe), apple/swift/Field.swift:234-248 (consumer affected by the spurious removal).
