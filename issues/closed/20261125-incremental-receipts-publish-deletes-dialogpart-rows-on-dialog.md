# Incremental Receipts::publish deletes DialogPart rows on dialog-child updates and leaves cross-node Dialog, Chrome, SnapArea, and Invocation rows stale

**Status:** Closed
**Systems:** scene incremental receipt publication (`exact_native`)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Keyed `DialogPart` subset and install ownership by dialog owner and propagated incremental invalidation in `Receipts::publish` for dialog descendants, route header descendants, `Chrome` pushed-state transitions, `SnapPort`-owned `SnapArea`s, and `Invocation` targets, with differential tests against whole-tree `walk()`.
**Severity:** P1
**Related:** LLP 1184 (Two sources of truth)

Verification: verified by running.

At `9166f412`, incremental receipt publication in `Receipts::publish` (`scene/src/receipts.rs:81-106, 541-588, 600-618`) violates equivalence with whole-tree `walk()` (`scene/src/walk.rs:408-439`) for cross-node native side tables, most severely by actively deleting live `DialogPart` rows whenever a dialog child updates:

1. **`DialogPart` active deletion and orphaned rows (`scene/src/native_dialogs.rs:67-163`, `scene/src/receipts.rs:541-588, 600-618`):** `scene/tables/scene.json:2000-2033` declares `DialogPart` with `"key": ["node"]` (`BY_NODE = true`), while `native_dialogs::record` emits `DialogPart` rows keyed by descendant child nodes only when visiting the enclosing dialog node (`if !dialog(n) { return Ok(()); }`). When a commit touches a child button or text node inside a dialog without dirtying the dialog ancestor (`dirty_commit` at `receipts.rs:600-618` only walks ancestors for `PropId::NavigationScroll`), `walk::record_selected` on the child emits zero `DialogPart` rows. `Subset` (`receipts.rs:551-556`) copies the child's retained `DialogPart` into `old`, `Diff` (`scene/src/sides.rs:80-82`) emits `Removal { key: child, table: Table::DialogPart as u32 }`, and `Install` (`receipts.rs:579-582`) deletes it from `self.snapshot.sides`. Conversely, clearing dialog status on the dialog node leaves orphaned `DialogPart` rows on untouched children. `apple/swift/Dialogs.swift:189-196, 317, 353-355, 493, 594, 605` reads `snapshot.row(id, .dialogpart)` for alert messages, action lists, and activation (and refuses when an open alert's action list changes).
2. **Stale `Dialog.title` (`scene/src/native_dialogs.rs:122-127, 146-159`):** Updating text inside a dialog without resizing the dialog node never dirties the dialog ancestor, leaving `Dialog.title` stale (while deleting the child's `DialogPart`).
3. **Stale `Chrome` (`scene/src/native_navigation.rs:55-107`):** Updating heading text inside a route's `<header>` (without `NavigationScroll` and without resizing the route) leaves `Chrome.title` stale; changing `facts.visits` or `facts.presented` so a route's `pushed` status flips leaves `Chrome.bar` stale.
4. **Stale `SnapArea` (`scene/src/native_effects.rs:58-98`):** Resizing a `SnapPort` (`ScrollView`) when a fixed-size child's frame does not change leaves descendant `SnapArea` snap offsets stale; changing `scroll-snap-type` on the `SnapPort` leaves descendant `SnapArea` rows stale or unremoved (`scroll_snap_type` is neither `inherited` nor `layout` in `kernel/tables/schema.json:3713-3717`).
5. **Additional sibling — stale `Invocation` (`scene/src/native_dialogs.rs:27-66`):** Moving `PropId::Id` (or changing target `popover`/`role`) on the target node without touching a `commandfor` / `popovertarget` button leaves `Invocation.target` pointing at the old node.

### Triggering sequence
Compile a native app (`cfg(exact_native)`, `Interim` with `RECEIPTS`, the default in `Host::new` and used by production hosts) with a `<dialog id="confirm" role="alertdialog">` containing a text node and an action `<button press=... commandfor="confirm" command="close" disabled=busy>`, open `/`, publish and acknowledge revision 1, then toggle `busy` and publish revision 2.

### Actual vs. expected
- **Actual:** `Interim(RECEIPTS)` emits `Removal { key: button_id, table: 16 }` (`Table::DialogPart`) and deletes the button's `DialogPart` row from its snapshot, whereas `Interim(WALK)` emits no `DialogPart` removals and retains the row. In the cross-node kernel scenarios, `Producer::publish` diverges from `walk()` on `Dialog.title` (`"Old title"` vs `"New title"`), orphaned `DialogPart` after clearing `SemanticTag` (`Some(...)` vs `None`), `Chrome.title` (`"Old"` vs `"New"`), `Chrome.bar` (`2` vs `1` after `facts.visits` marks the route pushed), `SnapArea` (`y_from/y_to = -75.0` vs `-175.0` on port resize; still `Some(...)` vs `None` when `scroll-snap-type` becomes `none`), and `Invocation.target` (`3` vs `4` after moving `id="target"`).
- **Expected:** Incremental `Receipts::publish` produces revisions and snapshots identical to whole-tree `walk()` after every kernel turn (`scene/tests/receipts.rs:1`, `engine/host/src/lib.rs:39-42`), matching the projection-ownership pattern already implemented for `Table::Covered` / `Table::Chrome` (`scene/src/receipts.rs:542-550, 570-578, 592-597`).

### Verification and siblings checked
Verified by running standalone probes compiled with `--cfg exact_native --cfg exact_typography` against `9166f412`:
- End-to-end Contract app on `Interim(RECEIPTS)` vs `Interim(WALK)`: toggling `disabled` on dialog action button `7` emitted `[Removal { key: 7, table: 16 }]` under `RECEIPTS` vs `[]` under `WALK`.
- Kernel `Producer::publish` vs `walk()` reproduced `DialogPart` deletion on text child edit, stale `Dialog.title`, orphaned `DialogPart` on dialog tag removal, stale `Chrome.title` on heading edit, stale `Chrome.bar` on `facts.visits` change, stale `SnapArea` on `SnapPort` resize and `scroll-snap-type: none`, and stale `Invocation.target` on `id` move.

Siblings checked across `scene/src/`:
- `exact-scene-images` (`scene/src/images.rs:24-25`) compiles the same `scene/src/receipts.rs` and shares all of the above defects.
- `Table::Covered` (`scene/src/receipts.rs:543-550, 571-578, 592-597`) already handles cross-node ownership via `projected_headers` (though `Chrome` itself still goes stale when header descendants or `facts.visits` change).
- `navigation_binding` (`scene/src/receipts.rs:287-304`) already rescans retained navigation nodes on publish.
- `native_fields.rs` and `vector.rs` read only the node's own properties/styles and inherited `text_color`.

### Suggested fix and regression test
In `scene/src/receipts.rs`:
1. Mirror the `Table::Covered` ownership pattern for `Table::DialogPart`: in `Subset` and `Install`, key `DialogPart` invalidation/replacement by the dialog owners in `self.ids` (rather than by child `self.ids`), and in `dirty_commit` dirty the enclosing dialog ancestor whenever any node inside a dialog changes (checking a cheap presence flag or retained dialog set so dialog-free apps pay nothing).
2. Dirty enclosing navigation route ancestors (`NavigationKey` / `NavigationBar` / `NavigationScroll`) when descendants of a route header change, and dirty routes whose `pushed` / `presented` state changes across `facts.visits` / `facts.presented`.
3. When a `SnapPort` node is dirtied (via commit or layout), dirty all retained `SnapArea` nodes whose `owner` is that port (or descendants with `scroll-snap-align`).
4. Track active `Invocation` nodes (or re-dirty invokers) when a commit changes `Id`, `Popover`, or `AccessibilityRole` on any node.
5. Add differential `Producer::publish` vs `walk()` tests under `cfg(exact_native)` in `scene/tests/receipts.rs` covering dialog child edits, dialog removal, header/visits updates, snap port resize/snap-type edits, and invoker target changes.

### Siblings checked

scene/src/images.rs:24-25 (exact-scene-images shares receipts.rs, affected); scene/src/native_dialogs.rs:27-66 (Invocation target changes also stale, verified by running); scene/src/receipts.rs:543-550,571-578,592-597 (Covered/Chrome projection ownership pattern); scene/src/receipts.rs:287-304 (navigation_binding rescans known); scene/src/native_fields.rs and scene/src/vector.rs (node-local/inherited only)
