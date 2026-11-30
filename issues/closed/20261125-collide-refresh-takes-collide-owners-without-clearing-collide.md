# collide::refresh takes Collide::owners without clearing Collide::since, breaking incremental removal cleanup after a caught refusal

**Status:** Closed
**Systems:** exact-game-collide (Collide capability refresh lifecycle)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Cleared `Collide::since` immediately when taking `Collide::owners` in `collide::refresh` so a caught refusal triggers a full rebuild on the next refresh, with a regression test in `game/collide/tests/collide/extents.rs`.
**Severity:** P2
**Related:** LLP 1184 (Implicit state machines)

Verification: verified by reading.

At `ae43d6e8`, `collide::refresh` in `game/collide/src/lib.rs:430-492` moves `me.owners` out of the `Collide` capability while leaving `me.since` set to `Some(prev_rev)`.

### Trigger
From a real entry point (`Sim::edit` or `Game::tick`, using the same caught-refusal pattern exercised in `game/kinematic/tests/kinematic/pairs.rs:204-210`):
1. Spawn entity `A` with `Transform` and a valid `Collider`, call `w.propagate()`, and call `collide::of(w)` (or `collide::refresh(w)`). `Collide` now holds `since = Some(r1)` and `owners = [Some(A)]`.
2. Spawn entity `B` with an invalid collider (for example `Shape::Sphere { radius: -1.0 }`) or a shearing parent/child transform (`WorldMatrix`), call `w.propagate()`, and catch the resulting refusal (`refusal::collider_unplaced` at `game/collide/src/lib.rs:541` or `refusal::shear` at `game/collide/src/lib.rs:538`) from `collide::refresh(w)`.
3. Despawn or repair `B`, then call `collide::refresh(w)`.
4. Remove `A`'s collider via `w.remove::<Collider>(A)` (or remove `A`'s `Extent`/`Layers`/`Transform`), and call `collide::refresh(w)`.

### Actual vs. Expected
- **Actual:** At `game/collide/src/lib.rs:432`, `me.since` is copied without being cleared; lines 439-443 then move `me.owners` out via `std::mem::take(&mut me.owners)`, leaving `me.owners` empty on the capability. When `derive()` panics at line 486 (via lines 538 or 541), lines 488-491 never run, leaving `Collide` in the broken state `(since: Some(r1), owners: [])`. On the next `collide::refresh(w)` after `B` is repaired/despawned, `since` is still `Some(r1)`, so `match since.filter(|_| !every)` takes the incremental `Some(since)` branch (`game/collide/src/lib.rs:463-480`) instead of rescanning and rebuilding `owners`, and advances `me.since` to `Some(r2)`. Any unchanged pre-existing entity like `A` is missing from `owners`. When `A`'s `Collider` is later removed, `marks.marked::<Collider>(r2)` yields `A.index`, but `owners.get(i as usize).copied().flatten()` (`game/collide/src/lib.rs:469`) returns `None`, so `A` is never visited by `derive()`. `A`'s `Extent`, `Layers`, and `Derived` remain permanently stranded in `World` and the spatial index (and removing `A`'s `Extent`/`Layers` directly is never restored either), breaking save/load equivalence because a reload starts with `since: None` and cleans `A` up.
- **Expected:** `game/collide/src/lib.rs:62-65` specifies that an entity with the `Derived` mark and no collider or world pose loses `Extent`, `Layers`, and `Derived` (and that removed `Extent`/`Layers` on a collider are restored), and `game/collide/src/lib.rs:227-231` states the `Collide::owners` invariant (every entity with a collider or `Derived` as of `since`). An unwind during `derive()` must leave `Collide` in a state where the next refresh rebuilds `owners`.

### Verification and Siblings Checked
Verified by reading `game/collide/src/lib.rs:430-545` at `ae43d6e8` and tracing all `Capability` implementations in `game/`:
- `game/spatial/src/lib.rs:284-290` (`spatial::of`): replaces `spatial.index` with a fresh `Index::new(...)` (`since: None`) before `index.refresh` — unwind-safe.
- `game/scene/src/keys.rs:158-164` (`keys::refreshed`): moves out the whole `Index` via `std::mem::take` (`since: None`) before `index.refresh` — unwind-safe.
- `game/kinematic/src/touching.rs:151,266-272` (`touching::update`): moves out `me.derived` (leaving `by_high: None` and `me.since` aligned with unmodified `Touching`) and resets `d.by_high = None` before `refuse()` — unwind-safe.
- `game/kinematic/src/character.rs:250-263` (`walk_with`): moves out only pure scratch vectors (`hits`, `sort`) — unwind-safe.

### Suggested Fix and Regression Test
In `game/collide/src/lib.rs:438-443`, clear `me.since = None;` immediately when taking `me.owners` (after the `if since == Some(now) { return; }` fast path at line 435); line 491 already sets `since = Some(now)` after `me.owners` is restored at line 489. Add a test in `game/collide/tests/collide/extents.rs` mirroring `game/kinematic/tests/kinematic/pairs.rs:204-210`: spawn valid `A`, refresh, spawn invalid `B`, catch `collide::refresh(w)` inside `sim.edit`, despawn `B`, refresh, call `w.remove::<Collider>(A)`, refresh again, and assert `A` has neither `Extent`, `Layers`, nor `Derived` and matches a save/load round-trip.

### Siblings checked

game/spatial/src/lib.rs:284-290 (safe), game/scene/src/keys.rs:158-164 (safe), game/kinematic/src/touching.rs:151,266-272 (safe), game/kinematic/src/character.rs:250-263 (safe)
