# Tiles never reclaims chunk part slots, panicking with E0234 after 1,024 distinct chunks and growing style rebuilds with history

**Status:** Closed
**Systems:** tiles, render-core
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Reclaim empty and removed chunk 64-part blocks via a per-layer free list in `Tiles` and refuse more than 1,024 simultaneously live chunks with `E0406` before mutating records.
**Severity:** P2
**Related:** LLP 1184 (Quadratic work, stack depth and allocation)

Verification: verified by running.

At `ae43d6e8`, `Tiles` allocates 64 sequential `part` indices per chunk coordinate (`Cached { look, slots: OrderedMap<[i32; 2], u32>, next: u32 }` at `game/tiles/src/picture.rs:32-36`) via `cache.next = base.checked_add(64).expect("E0406")` (`game/tiles/src/picture.rs:167-176`) and never removes dead chunk keys from `cache.slots` or reclaims freed `base` offsets. When a chunk disappears from `layer.cells.chunks`, `Tiles::sync` removes its 64 sprite parts via `sprite_part(..., None, ...)` (`game/tiles/src/picture.rs:179-217`), leaving `key -> base` permanently in `cache.slots`. On any style change (`layer`, `order`, or `blend`), the rebuild path iterates every dead historical key in `old.slots.keys()` not present in `layer.cells.chunks` (`game/tiles/src/picture.rs:146-153`), re-running 64 part removals per retired chunk. Because `exact_game_render_core::Records::set` enforces `u16::try_from(part)` (`game/render-core/src/producer.rs:781-784`, `game/render-core/src/records.rs:701-704`, panicking with `E0234` at `part >= 65536`), the 1,025th distinct chunk coordinate ever drawn on a persistent `TileLayer` owner assigns `base = 65536` (passing the `u32` `checked_add(64)` check) and immediately panics inside `Records::set` with `E0234` even when only one chunk is live at a time.

### Reachable trigger
On a persistent `TileLayer` owner (`out.instance("tiles").look(TileLayer::new(&layer))`, matching `game/tiles/tests/picture.rs:32-41` and `148-154`), stream chunks or swap levels/rooms by replacing the `Layer` resource with a single non-empty chunk at `[k * CHUNK, 0]` for `k = 0..=1024`, presenting and syncing `Renderer::sync` after each swap. Alternatively, swap through `N` distinct single-chunk layers and then change `TileLayer.layer`, `order`, or `blend` once.

### Actual vs. expected
- **Actual:** After 101 single-chunk swaps, changing `TileLayer.layer` triggers `work = 101` chunk rebuilds instead of `1` (re-clearing 64 parts for each of the 100 retired chunks). At the 1,025th distinct chunk (`k = 1024`, with only 1 chunk live), `Renderer::sync` panics at `render-core/src/refusal.rs:72` with `E0234` (`record part exceeds u16: use at most 65536 parts per owner`). Even if more than 1,024 chunks were live simultaneously, `checked_add(64)` on `u32` fails to trip `E0406` before `Records::set` trips `E0234`.
- **Expected:** Removing a chunk (or clearing all 64 of its cells to empty) should erase its key from `cache.slots` and return its 64-part `base` to a free list for reuse, bounding `cache.slots`, part IDs, and style-rebuild work to live chunks; exceeding 1,024 simultaneously live chunks (65,536 parts) should fail with `E0406` before invoking `Records::set`. This expectation is established by `game/tiles/src/picture.rs:172` and `game/GUIDE.md:996` (documenting `E0406` as the tile layer draw-part exhaustion refusal) and `game/tiles/tests/picture.rs:148-159` (replacing `Layer` on a persistent `"tiles"` instance is a first-class usage pattern).

### Verification and sibling sweep
Verified by running a standalone Rust probe compiled against the workspace crates at `ae43d6e8`:
- Swapping 101 distinct single-chunk layers then changing `TileLayer.layer` reported `work = 101` with `live_chunks = 1`.
- Swapping single-chunk layers panicked on distinct chunk `1025` (`live = 1`) with `record part exceeds u16: use at most 65536 parts per owner`.

Sibling `Producer` implementations checked:
- `Sprites` (`game/2d/src/lib.rs:206-210`, `game/2d/src/shapes.rs`, `game/2d/src/numbers.rs:42-50, 113-148`, `game/2d/src/text.rs:504, 582-598, 643-733`): uses fixed part constants (`PART_SPRITE = 0`, `PART_SHAPE = 1`, `PART_RIM = 2`, `PART_NUMBER_BASE = 3`, `PART_TEXT_META = 1023`, text glyphs `1024 + line * 256 + stable` bounded to `<= 33663` by `TEXT_BYTES = 128`) and reclaims retired parts.
- `Meshes` (`game/mesh/src/lib.rs:202, 340-365`): parts are `0..model.parts.len()` capped at 256 per model, removing old parts on model change.
- `Post` (`game/post/src/lib.rs:626-654`): part is the registered effect index `active.entry as u32`, removed on deactivation.
Only `Tiles` dynamically allocates sequential part blocks without reclamation.

### Suggested fix and regression test
Add a `free: Vec<u32>` free list to `Cached` (`game/tiles/src/picture.rs:32-36`). When `layer.cells.chunks.get(&key)` is `None` (or all 64 cells have `tile == 0`), clear any existing parts and reports, remove `key` from `cache.slots`, and push `base` onto `cache.free`. When allocating a new chunk slot, pop from `cache.free` first; otherwise check `base <= u16::MAX as u32 - 63` (i.e., `next <= 65536`) and refuse with `E0406` before mutating records. Add a regression test in `game/tiles/tests/picture.rs` that cycles more than 1,024 distinct single-chunk coordinates on one persistent `"tiles"` instance without panicking and verifies that a subsequent style change only rebuilds the live chunk count (`work == 1`).

### Siblings checked

Checked sibling Producers in game/2d (Sprites, Shapes, Numbers, Text), game/mesh (Meshes), and game/post (Post); none leak part indices across updates.
