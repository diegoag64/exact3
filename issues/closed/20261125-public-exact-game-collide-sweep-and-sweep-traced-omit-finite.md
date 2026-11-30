# Public exact_game_collide::sweep and sweep_traced omit finite-motion validation, returning NaN Touch or None for overlapping shapes

**Status:** Closed
**Systems:** exact-game-collide (pure pair sweep)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Added shared finite-motion validation via `check_motion` (`E0306`) in `exact_game_collide::sweep`, `sweep_traced`, and `Colliders::sweep_hits`, with regression tests in `game/collide/tests/collide/edges.rs` and `game/collide/tests/delivery_refusals.rs`.
**Severity:** P2
**Related:** LLP 1184 (Boundaries)

Verification: verified by reading.

At `ae43d6e8`, the public pure sweep functions `exact_game_collide::sweep` (`game/collide/src/pair.rs:119-121`) and `#[doc(hidden)] pub sweep_traced` (`game/collide/src/pair.rs:126-130`) do not check that `motion` is finite before passing `W::of(motion)` to `search` (`game/collide/src/pair.rs:136-202`).

### Trigger
Place two valid shapes with `Placed::new` (for example, two unit spheres at the origin, or two separated spheres at `(0, 0, 0)` and `(10, 0, 0)`) and call `exact_game_collide::sweep(&a, motion, &b)` (or `sweep_traced(&a, motion, &b, STEPS)`) with:
1. `motion = Vec3::splat(f32::NAN)` on concentric overlapping shapes (`first.d == 0.0`, `r == 2.0`),
2. `motion = Vec3::new(f32::NAN, 1.0, 0.0)` (one `NaN` component) on either overlapping or separated shapes, or
3. `motion = Vec3::new(f32::INFINITY, 0.0, 0.0)` on overlapping shapes (`first.d == 0.0`, `r == 2.0`).

### Actual vs. Expected
- **Actual:**
  1. For `Vec3::splat(f32::NAN)` on concentric shapes: `tolerance` (`pair.rs:70-75`) returns `NaN`, `length` (`pair.rs:140`) is `NaN`, and `dir` (`pair.rs:141`) falls back to `W::ZERO` (`wide.rs:79`). Both `first.d - r <= tol` (`pair.rs:151`) and `length == 0.0` (`pair.rs:170`) evaluate `false`. In the search loop (`pair.rs:176-196`), `normal = (0, 0, 0) * (1.0 / 0.0) = NaN`, `closing = NaN`, `next = NaN`, and `at` becomes `NaN`. All shape pairs (sphere, capsule, box) propagate `NaN` through `near()` without panicking (note: `clamp_f64` in `game/data/src/refusal.rs:269-280` only panics on `NaN`/inverted bounds `lo`/`hi`, not a `NaN` input `x`), exhaust all 64 iterations, and return `Some(Touch { distance: NaN, point: Vec3(NaN), normal: Vec3(NaN), depth: 0.0, exact: false })`.
  2. For `Vec3::new(f32::NAN, 1.0, 0.0)` even on separated shapes: `W::most()` (`wide.rs:59-61`) uses `f64::max` which discards `NaN` and returns `1.0`, so `W::unit()` (`wide.rs:77-84`) passes `!big.is_finite()` and returns `Some(W(NaN, NaN, NaN))`. `closing = -dir.dot(normal)` becomes `NaN`, bypassing `closing <= 0.0` (`pair.rs:179`), running all 64 iterations, and returning a spurious `Some(Touch)` with `NaN` `distance`, `point`, and `normal`.
  3. For `Vec3::new(f32::INFINITY, 0.0, 0.0)` on concentric overlapping shapes (`first.d = 0.0, r = 2.0`): `tol` becomes `+inf`, `dir` becomes `W::ZERO`, `first.d - r <= tol` (`pair.rs:151`) is `true`, `deep = 2.0`, and `if deep <= tol && -dir.dot(n) <= 0.0` (`2.0 <= +inf && 0.0 <= 0.0`, `pair.rs:161`) evaluates `true`, silently returning `None` (no collision) for overlapping shapes.
- **Expected:** Per `rules/RULES.md` P13 ("Check before acting, fail loudly"), `game/collide/src/pair.rs:113-115` ("A sweep that starts with the two inside each other reports distance zero, how deep they are, the direction that moves `a` out the shortest way, whatever the motion"), and sibling `Colliders::sweep_hits` (`game/collide/src/world.rs:515-518`) / `exact_game_collide::ray` (`game/collide/src/pair.rs:223-247`), `sweep` and `sweep_traced` should refuse non-finite `motion` at entry with `refusal::sweep_motion` (`E0306`).

### Verification and Siblings Checked
Verified by reading `game/collide/src/pair.rs:70-247`, `game/collide/src/wide.rs:54-84`, `game/collide/src/near.rs:139-160,214-276`, `game/data/src/refusal.rs:269-280`, and `game/collide/src/world.rs:508-537` at `ae43d6e8`. Sibling sites checked:
- `game/collide/src/pair.rs:126-130` (`sweep_traced`): **same defect**, omits finite-motion check.
- `game/collide/src/world.rs:515-518` (`Colliders::sweep_hits`): checks `m.x.is_finite() && m.y.is_finite() && m.z.is_finite()` and calls `refusal::sweep_motion` (`E0306`) — safe.
- `game/collide/src/pair.rs:223-247` (`ray`, `ray_direction`): validates via `check_ray` (`E0308`/`E0309`/`E0310`) — safe.
- `game/collide/src/pair.rs:65-67` (`overlaps`): takes validated `Placed` values — safe.
- `game/tiles/src/query.rs:57-64,191-192,209-222` (`Layer::sweep`, `sweep_box`, `sweep_work`): checks finite motion via `motion_check` / `candidates` — safe.
- `game/kinematic/src/character.rs:239-241` (`walk`, `walk_against`): checks finite motion — safe.

### Suggested Fix and Regression Test
Extract a `#[track_caller] pub(crate) fn check_motion(m: Vec3) -> W` helper in `game/collide/src/pair.rs` that validates `m.x.is_finite() && m.y.is_finite() && m.z.is_finite()`, raises `crate::refusal::sweep_motion(m.x, m.y, m.z)` (`E0306`) on failure, and returns `W::of(m)`. Call it in `pair::sweep`, `pair::sweep_traced`, and `world::Colliders::sweep_hits` (mirroring `check_ray`), and document `# Panics` on `pair::sweep`. Add unit tests in `game/collide/tests/collide/edges.rs` (and `game/collide/tests/delivery_refusals.rs`) asserting `sweep` refuses `NaN`, partial-`NaN`, and `INFINITY` motions with `E0306`.

### Siblings checked

game/collide/src/pair.rs:126-130 (sweep_traced: same defect), game/collide/src/world.rs:515-518 (safe), game/collide/src/pair.rs:223-247 (safe), game/collide/src/pair.rs:65-67 (safe), game/tiles/src/query.rs:57-64,191-222 (safe), game/kinematic/src/character.rs:239-241 (safe)
