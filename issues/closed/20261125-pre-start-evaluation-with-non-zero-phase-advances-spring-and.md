# Pre-start evaluation with non-zero phase advances Spring and Cursor past start and emits pre-start markers

**Status:** Closed
**Systems:** exact-game-clips (Spring evaluation and Cursor sampling/markers)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Guarded pre-start queries, negative elapsed time, and non-finite phases in `Spring::eval` and preserved `u128` travel and pre-start short-circuiting in `Cursor::at`, with regression tests in `game/clips/tests/edges.rs` and `game/clips/tests/world.rs`.
**Severity:** P2
**Related:** LLP 1184 (Boundaries)

Verification: verified by running.

At `ae43d6e8`, both `Spring::eval` (`game/clips/src/motion.rs:170-176`) and `Cursor::at` (`game/clips/src/sample.rs:117-123`) compute whole elapsed ticks via `saturating_sub(self.start.0)` and then add the fractional `phase` unconditionally:
1. In `Spring::eval` (`game/clips/src/motion.rs:170-176`), `let whole = now.0.saturating_sub(self.start.0); let part = f64::from(phase) - f64::from(self.phase);` only clamps when `whole == 0 && part < 0.0`. For any pre-start query `now < self.start` where `phase > self.phase` (for example `now = Tick(5)`, `phase = 0.5`, `self.start = Tick(10)`, `self.phase = 0.0`), `whole` saturates to `0` and `part = 0.5 >= 0.0`, so `t = 0.5 / hz > 0` instead of `0`. In addition, `Spring::check` (`motion.rs:118-121`) allows any finite `self.phase` and never validates `Spring::at`'s `phase` argument: when `now > self.start` (`whole > 0`) and `self.phase > whole + phase` (e.g., `self.phase = 2000.0`, `now = start + 1`, `phase = 0.0`), `whole == 0` is false so `t < 0` flows into `decay(-a * t)` (`motion.rs:41-44, 208, 217-222`), calling `exp` on a positive exponent and producing `inf`/`NaN`; passing `phase = f32::NAN` likewise silently yields `(NaN, NaN)`.
2. In `Cursor::at` (`game/clips/src/sample.rs:118-121`), `let ticks = tick.0.saturating_sub(self.start.0); let elapsed = ((ticks as u128) << 16) + fraction(phase) as u128;` advances `d` by `fraction(phase) * |rate| >> 16` for every `tick < self.start` whenever `phase > 0`. Consequently `Cursor::sample` evaluates past the start and `Cursor::markers` (`sample.rs:132-139`) sees `b > a` and emits opening markers repeatedly on every pre-start tick. Furthermore, `((elapsed * self.rate.unsigned_abs() as u128) >> 16) as u64` (`sample.rs:120`) silently truncates `u128` travel to `u64` once elapsed travel reaches `2^64` fixed-point units (`2^48` ticks at `ONE` rate), rewinding a finished `Mode::Once` clip back to its start and jumping phase in `Loop`/`PingPong`.

### Reachable trigger
- **Spring pre-start:** `let mut s = Spring::new(0.0, 100.0, 10.0, 1.0); s.start = Tick(10); s.target = 10.0; s.at(Tick(5), 0.5, 60);`
- **Spring negative `t` / `NaN`:** Set `s.phase = 2000.0;` (`s.check(60)` returns `Ok(())`) and call `s.at(Tick(11), 0.0, 60)`, or call `s.at(Tick(10), f32::NAN, 60)`.
- **Cursor pre-start & markers:** Build a 10-tick clip with a channel `0.0 -> 100.0` and a marker at tick `0`; create `let cursor = Cursor::new(Tick(10));` and call `cursor.sample(&clip, Tick(5), 0.5)` and `cursor.markers(&clip, (Tick(5), 0.0), (Tick(5), 0.5), &mut out)` (and again at `Tick(6)`).
- **Cursor truncation:** Create `Cursor { start: Tick(0), rate: ONE, mode: Mode::Once }` and call `sample` at `Tick((1u64 << 48) - 1)` vs `Tick(1u64 << 48)`.

### Actual vs. expected
- **Actual:**
  - `s.at(Tick(5), 0.5, 60)` returns `(0.033758033, 7.986309)` — identical to `s.at(Tick(10), 0.5, 60)` — instead of `(0.0, 0.0)`.
  - With `s.phase = 2000.0`, `s.check(60)` succeeds and `s.at(Tick(11), 0.0, 60)` returns `(NaN, NaN)`; `s.at(Tick(10), f32::NAN, 60)` returns `(NaN, NaN)`.
  - `cursor.sample(&clip, Tick(5), 0.5)` returns `Some(5.0)` instead of `Some(0.0)`, and `cursor.markers` emits `[0]` at `Tick(5)` and emits `[0]` again at `Tick(6)`.
  - `once.sample(&clip, Tick((1u64 << 48) - 1), 0.0)` returns `Some(100.0)`, while `once.sample(&clip, Tick(1u64 << 48), 0.0)` wraps and returns `Some(0.0)`.
- **Expected:** Any query before `(start, self.phase)` returns `(self.value, self.velocity)` for `Spring::at` and travel `0` (start pose, no markers) for `Cursor::sample`/`Cursor::markers`; `Spring` rejects or guards non-finite/out-of-range phases so `t >= 0` always holds and checked springs remain finite; `Cursor::at` preserves travel without `u128 -> u64` wraparound. Established by `game/clips/src/motion.rs:146-147` ("The value and the velocity a second at a tick and a phase, at `hz` ticks a second; at the start before it"), `game/clips/src/motion.rs:107-111` (checked springs stay within `f32::MAX`), `game/clips/src/sample.rs:94-97, 130-131`, and sibling `Track::sample` (`game/core/src/looks.rs:857-858`).

### Verification and sibling sweep
Verified by running a standalone Rust probe compiled against `exact_game_clips` at `ae43d6e8`:
- `C067_SPRING_PRESTART pre_0=(0.0, 0.0) pre_0.5=(0.033758033, 7.986309) start_0.5=(0.033758033, 7.986309)`
- `C067_SPRING_NEG_T check_ok=true at_11=(NaN, NaN)`
- `C067_SPRING_NAN_PHASE out=(NaN, NaN)`
- `C067_CURSOR_PRESTART sample_0=Some(0.0) sample_0.5=Some(5.0) markers_t5=[0] markers_t6=[0]`
- `C067_CURSOR_TRUNC once_before_2p48=Some(100.0) once_at_2p48=Some(0.0)`

(Note: the existing golden table test at `game/clips/tests/common/table.rs:227-230` queried `tick = 0` before `start = 12` at `phase = 0.25` after `retarget(..., 0.5, ...)`, which only masked the bug because `0.25 < 0.5`.)

Sibling sites checked:
- `Track::sample` (`game/core/src/looks.rs:856-869`): explicitly checks `if tick < self.start { return self.value; }` first, so it does not exhibit the pre-start bug.
- `sample` / `sample_seeded` (`game/clips/src/sample.rs:82-92`), `Playing::ahead` (`game/clips/src/play.rs:301-305`), `Blending::sample` (`game/clips/src/blend.rs:356`): take relative offsets or advance from current phase without `start: Tick`.

### Suggested fix and regression test
- In `Spring::eval` (`game/clips/src/motion.rs:166-176`): validate/clamp `phase` (reject non-finite `phase` or clamp to `[0.0, 1.0]` and bound `self.phase` or guard `t <= 0.0`), and return `(self.value, self.velocity)` immediately when `now < self.start` or when the signed elapsed time `((now.0 as i128 - self.start.0 as i128) as f64) + (f64::from(phase) - f64::from(self.phase)) <= 0.0`.
- In `Cursor::at` (`game/clips/src/sample.rs:117-123`): return `(0, start)` immediately when `tick < self.start`, compute travel `d` in `u128`, and reduce `d` in `u128` (saturating to `clip.end()` for `Mode::Once`, reducing modulo `clip.end()` or `2 * clip.end()` for `Loop`/`PingPong`, and subtracting `b - a` in `u128` in `Cursor::markers`).
- Add regression tests in `game/clips/tests/edges.rs` and `game/clips/tests/world.rs` covering pre-start queries with `phase = 0.5` for both `Spring` and `Cursor` (sampling and markers), non-unit/non-finite `Spring` phases, and `Cursor` at `Tick(1u64 << 48)` in `Mode::Once`.

### Siblings checked

Checked sibling Track::sample in game/core/src/looks.rs:856-869 (properly guards tick < self.start first), plus sample/Playing::ahead/Blending::sample in game/clips/src/{sample,play,blend}.rs (no start: Tick subtraction).
