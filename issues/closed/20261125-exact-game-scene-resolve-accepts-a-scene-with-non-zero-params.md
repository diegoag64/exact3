# exact_game_scene::resolve accepts a scene with non-zero params, causing World::spawn_scene to panic

**Status:** Closed
**Systems:** scene
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Reject non-prefab parts with non-zero `params` in `Resolving::part` with a malformed-bundle `E0709` error before installing `Scenes`.
**Severity:** P2
**Related:** LLP 1184 (Dropped plumbing)

Verification: verified by running.

At `9166f412`, `Resolving::part` (`game/scene/src/resolve.rs:254-273`) accepts any listed parameter record id in `part.params` without verifying `part.prefab`:

1. At `game/scene/src/resolve.rs:256-264`, `match part.params { 0 => None, id => ... }` looks up `id` in `types` and builds `probe` regardless of whether `part.prefab` is `true` or `false`, then populates `ResolvedPart.fields` with that record's field shapes (`266-273`).
2. Neither `node_of_rows` (`game/scene/src/resolve.rs:680-685`) nor `Resolving::source` (`game/scene/src/resolve.rs:536-563`) rejects `part.params != 0` or `Source::Param` on a scene (`!part.prefab`) — `source` explicitly rejects `Source::Root` when `!part.prefab` (`545`), but `Source::Param` (`549-560`) only checks `probe.as_ref()`.
3. When the game later spawns the scene via `World::spawn_scene(SceneId(part.id))` (`game/scene/src/spawn.rs:90-92`), `spawn_with` runs with `prefab = false` and `params = None`: line `167` matches `part.prefab == false`, line `172` skips the parameter type check because `params` is `None`, lines `213-221` leave `encoded` empty (`&[]`), and lines `222-227` iterate `scenes.fields(p)` and call `shape.skip(&mut r).expect("the record of the prefab's id")` on the empty `Reader`, panicking with `DecodeError::End`.

**Trigger:** Supply a crafted or corrupted `Bundle` (e.g., encoded bytes passed through `Content` + `Sim::new_with` or directly to `exact_game_scene::resolve::<Authored>`) containing a scene (`part.prefab == false`) whose `part.params` equals the id of any parameter record listed in `Authored` that has at least one non-zero-width field, then call `world.spawn_scene(SceneId(part.id))`.

**Actual vs. expected:**
- **Actual:** `exact_game_scene::resolve` (and `resolve_seeded`) returns `Ok(scenes)` and `World::spawn_scene` panics at `game/scene/src/spawn.rs:225` with `the record of the prefab's id: End { at: 0 }`.
- **Expected:** Per `game/scene/src/resolve.rs:1-9`, `game/scene/tests/hostile.rs:1-9` (every bundle invariant must be checked before installing `Scenes`), `game/scene/src/spawn.rs:73-75` (`spawn_scene` returns `Result<Spawned, SpawnRefused>`), and `rules/RULES.md` P13 (reject untrusted data loudly before acting), `resolve` must refuse any scene (`!part.prefab`) with `part.params != 0` (and any `Source::Param` hole in a scene) with a malformed-bundle `Fragment` error (`E0709`).

**Verification and siblings:**
- **Verified by running** a standalone probe that encoded a crafted `Bundle` containing a single scene with `prefab: false` and `params: fnv1a(MyParam::NAME.as_bytes())` (`struct MyParam { x: u32 }`), installed it via the real `Content::add(encode(&bundle))` + `Sim::new_with` entry point (running `Data::decode` and `exact_game_scene::resolve`), and called `w.spawn_scene(SceneId::named("bad_scene"))`: `Sim::new_with` succeeded with `Ok`, and `spawn_scene` panicked at `game/scene/src/spawn.rs:225:28` with `the record of the prefab's id: End { at: 0 }`. (Confirmed the same gap is also present in `resolve_current` on the current workspace checkout because all resolve entry points share `resolve_with`.)
- **Siblings checked:** `World::spawn_prefab` (`game/scene/src/spawn.rs:94-102,165-174`) always supplies `params = Some(...)` and checks `*given != wants` before reaching `scenes.fields(p)`. Valid bakes in `game/scene-text/src/bake.rs:189-231` always write `params = 0` for scenes (`PartKind::Scene`). Other scene/prefab cross-fields (`part.paths` on a scene, `node.key` on a prefab) are ignored by `spawn_with` (`spawn.rs:181-201`) and do not panic.

**Suggested fix and regression test:**
- In `Resolving::part` (`game/scene/src/resolve.rs:256`), reject `!part.prefab && part.params != 0` with `Err(no::malformed("a scene takes no parameters"))` (which also keeps `probe == None` for every scene, causing `Resolving::source` to reject `Source::Param` on scenes as well).
- Add a hostile-bundle regression test in `game/scene/tests/hostile.rs` setting `b.parts[at(&b, "s")].params = fnv1a(<a::Lit as Named>::NAME.as_bytes())` and asserting `resolved(b)` returns `Err` naming the malformed scene invariant.

### Siblings checked

Checked resolve_seeded and resolve_current (same resolve_with/Resolving::part path, same defect), World::spawn_prefab (always passes params = Some and validates type id before skipping fields), game/scene-text/src/bake.rs (always emits params = 0 for scenes), and other scene/prefab fields (part.paths on scenes and node.key on prefabs are ignored in spawn_with and do not panic).
