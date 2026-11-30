# Tiles::layers (and sibling Meshes::tinted) ignore Records::view() scope, corrupting multi-scope diffs and view teardown

**Status:** Closed
**Systems:** tiles, mesh
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Key `Tiles::layers` and `Meshes::tinted` by `(Records::view(), Owner)` so world and view scopes keep independent diffs, teardown, and duplicate-tint checks.
**Severity:** P2
**Related:** LLP 1184 (Two sources of truth)

Verification: verified by running.

At `9166f412`, `Tiles::layers` (`game/tiles/src/picture.rs:46`) and sibling `Meshes::tinted` (`game/mesh/src/lib.rs:151`) key retained per-owner state solely by `Owner` without incorporating `out.view()` (`Option<ViewId>`), even though `Store` isolates records by `(Scope, Owner, u32)` (`game/render-core/src/records.rs:4-6,220`) and exposes the active scope via `Records::view()` (`game/render-core/src/producer.rs:673-676`).

1. **`Tiles::layers` (`game/tiles/src/picture.rs:46,115-166,219-221`):**
   - `Tiles::sync` removes `self.layers.remove(owner)` (`117`) and writes `self.layers.insert(owner.clone(), cache)` (`220`) without `out.view()`.
   - When scope B (e.g., a second `View` running the same `Game::view` callback, or a view overlay sharing an `Owner` name with the world's `present`) syncs a `TileLayer` under the same `Owner` with matching `layer`/`order`/`blend`, `Tiles::sync` diffs scope B's `Layer` against scope A's cached `TileLayer` (`155-160`). Any chunk matching scope A is silently skipped and never drawn in scope B (for a shared `Layer` resource drawn in two views, the second view draws zero tiles).
   - When scope B removes its `TileLayer` or `Renderer::forget(view_b)` runs, line `117` deletes `owner` from `self.layers`, wiping scope A's cache. On scope A's next update, `before` is `None`, `cache.next` resets to `0`, and if scope A now has fewer chunks, records and payloads from the higher chunk bases (and their `ReportIndex` entries) are never removed and remain permanently orphaned as stale drawn tiles in scope A.
2. **Sibling `Meshes::tinted` (`game/mesh/src/lib.rs:151,309-335`):**
   - `tinted: OrderedMap<(u32, u32), Owner>` tracks which `Owner` holds each model part's global `PartTint`, omitting `out.view()`.
   - When scope B declares `PartTint` under the same `Owner` (e.g., `v.instance("wash")` in two views, or world + view) for a different part, `self.tinted.iter().find(|(_, by)| *by == owner)` (`310`) matches scope A's entry and clears scope A's live tint (`318-321`).
   - When scope B declares `PartTint` for the **same** part under the same `Owner`, `assert!(by == owner, ...)` (`327-332`) is bypassed instead of refusing two `PartTint` looks for one part; subsequently removing or forgetting scope B clears the part's tint back to default while scope A's `PartTint` look is still live.

**Trigger:** Declare a `TileLayer` (or `PartTint`) under the same `Owner` (such as `v.instance("map")` or `v.instance("wash")`) in two render scopes (two views' overlays, or world `present` + a view overlay), then sync, update, remove, or call `Renderer::forget` on one view.

**Actual vs. expected:**
- **Actual:** In `Tiles`, view 1 draws `0` tiles when sharing a 2-chunk `Layer` with view 0 under `v.instance("map")`; forgetting view 1 and shrinking the `Layer` to 1 chunk leaves `2` tiles reported in view 0 (1 orphaned ghost chunk). In `Meshes`, view 1 tinting part `1` under `v.instance("wash")` reverts view 0's live tint on part `0` to the model default; two views tinting part `0` under `v.instance("wash")` bypass the duplicate-tint refusal and forgetting view 1 resets part `0`'s tint despite view 0 still holding its `PartTint`.
- **Expected:** Per `game/render-core/src/records.rs:4-6`, `game/render-core/src/producer.rs:673-676`, and `game/mesh/src/lib.rs:64-66` ("One look tints a part; a second for the same part is refused"), per-owner state in `Tiles::layers` and `Meshes::tinted` must include `out.view()` so scopes never corrupt one another's diffs, caches, teardown, or duplicate-owner checks.

**Verification and siblings:**
- **Verified by running** a standalone probe against `exact-game-tiles` and `exact-game-mesh`:
  - `Tiles`: two views declaring `v.instance("map").look(TileLayer::new(&layer))` over a 2-chunk `Layer` reported `v0.seen = 2`, `v1.seen = 0`; after `renderer.forget(ViewId(1))` and shrinking `Layer` to 1 chunk, `v0.seen` remained `2` (orphaned chunk `[1, 0]`).
  - `Meshes`: view 0 tinting part `0` red and view 1 tinting part `1` blue under `v.instance("wash")` produced `[(0, [10, 20, 30, 255]), (1, [0, 0, 255, 255])]` (part `0` reverted to default); both views tinting part `0` under `v.instance("wash")` did not panic and `renderer.forget(ViewId(1))` reset part `0` to `[10, 20, 30, 255]` while view 0's `PartTint` remained active.
- **Siblings checked:** Audited all other `Producer` implementations in `exact3`: `Sprites` (`game/2d/src/lib.rs`), `ShapesState` (`game/2d/src/shapes.rs`), `NumbersState` (`game/2d/src/numbers.rs`), `TextState` (`game/2d/src/text.rs`), and `Mesh` handling in `Meshes` (`game/mesh/src/lib.rs:336-367`) all store per-owner state via scoped `Records` APIs or unique `PayloadId` keys (`DebugState::y_owners` is debug-only for `Fault2d::FullResort`). `Post` (`game/post/src/lib.rs:562-576`) explicitly keys `ViewState` by `out.view()`.

**Suggested fix and regression test:**
- Key `Tiles::layers` as `OrderedMap<(Option<ViewId>, Owner), Cached>` using `(out.view(), owner.clone())` (or equivalent borrow key) in `Tiles::sync`.
- Store `(Option<ViewId>, Owner)` in `Meshes::tinted` (`OrderedMap<(u32, u32), (Option<ViewId>, Owner)>`) and compare against `(out.view(), owner)` in `Meshes::sync`.
- Add multi-view regression tests in `game/tiles/tests/picture.rs` (two views sharing an `Owner` name + forgetting one view and shrinking chunks) and `game/mesh/tests/meshes.rs` (two views declaring `PartTint` under the same `Owner` for different parts and for the same part).

### Siblings checked

Checked all other Producer implementations in exact3: Sprites (game/2d/src/lib.rs), ShapesState (game/2d/src/shapes.rs), NumbersState (game/2d/src/numbers.rs), TextState (game/2d/src/text.rs), Mesh handling in Meshes (game/mesh/src/lib.rs:336-367), and Post (game/post/src/lib.rs:562-576). All other production producers scope via Records or out.view() or unique PayloadIds; Tiles::layers and Meshes::tinted are the only two with unscoped Owner keys.
