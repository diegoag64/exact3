# f64::max and f64::min silently swallow NaN in quat and pos agreement checks

**Status:** Closed
**Systems:** game/trials/compare
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Reject non-finite values while parsing agreement lines and use NaN-propagating `max`/`min` helpers in `agree::compare` and `report::report`.
**Severity:** P2
**Related:** LLP 1184 (Boundaries)

Verification: verified by running.

1. **Location.** At `ae43d6e8`:
   - `game/trials/compare/src/agree.rs:128` parses floats with `s.parse::<f64>()` (which accepts `"NaN"`, `"-NaN"`, `"inf"`, `"-inf"`).
   - `game/trials/compare/src/agree.rs:172-178` (`quat`) folds component differences with `.fold(0.0, f64::max)` and combines signs with `apart(1.0).min(apart(-1.0))`; lines `182-186` (`pos`) likewise fold with `.fold(0.0, f64::max)`.
   - `game/trials/compare/src/agree.rs:194-198` checks `if difference > bound || difference.is_nan()`.
   - Sibling site: `game/trials/compare/src/report.rs:337-338` formats the forest count-law maximums with `.fold(0.0, f64::max)` over values that default to `f64::NAN` at lines `253-257`.

2. **Reachable trigger.**
   - Call `exact_game_compare::agree::compare("pos p 1 2 3\n", "pos p NaN NaN NaN\n")` or `agree::compare("quat q 0 0 0 1\n", "quat q NaN 0 0 1\n")` (or pass `inf` on both sides so `(inf - inf).abs()` produces `NaN`).
   - Through the CLI (`game/trials/compare/src/main.rs:133`), run `exact-game-compare report <dir>` where `agree-exact2-cubes-1000.txt` has `NaN` in `pos camera` or `quat cube0`, and where `count-forest-1000-day.txt` / `count-forest-5000-day.txt` omit the second (max) column so `max(...)` produces `f64::NAN`.

3. **Actual vs. expected result.**
   - *Actual:* In Rust, `f64::max` and `f64::min` implement IEEE 754 `maxNum`/`minNum` and return the non-`NaN` operand (`0.0`) whenever the other operand is `NaN`. Thus `.fold(0.0, f64::max)` reduces any `NaN` component difference to `0.0` (or the max of the finite components), defeating the `difference.is_nan()` guard at `agree.rs:194`. `agree::compare` returns `Ok` with `0.0e0` rotation/position error and `exact-game-compare report` exits `0` printing timings. In `report.rs:331-338`, missing count maximums (`f64::NAN`) mark the count-law verdict `**missed**` (`NaN <= bound` is `false`), yet lines `337-338` print `largest 0 / 0 (bound 64 / 24)`.
   - *Expected:* Any `NaN` (or non-finite) value in `quat` or `pos` must cause `agree::compare` to return `Err(...)` and `report` to exit nonzero before printing timings, as established by the explicit `difference.is_nan()` check at `game/trials/compare/src/agree.rs:194` and the module contract at `game/trials/compare/src/report.rs:2-3` ("Agreement is checked first: a cell whose ports disagree prints no timing"). In `report.rs:337-338`, a `NaN` maximum must propagate as `NaN` rather than printing `0`.

4. **Verification and siblings.** Verified by running the prebuilt `game/target/release/exact-game-compare report <tempdir>` on `ae43d6e8` with `agree-exact2-cubes-1000.txt` mutated to `pos camera NaN NaN NaN` and `quat cube0 NaN NaN NaN NaN`, plus two forest count files omitting the max column: the binary exited with code `0`, printed `| cubes-1000 | 4007 | 0.0e0 | 0.0e0 | 0.0e0 |`, and printed `| forest count law, day, 2 sizes | **missed** | ...; largest 0 / 0 (bound 64 / 24) |`.
   - Siblings checked: `game/trials/compare/src/agree.rs:190` (`scalar` branch) does not fold from `0.0`, so `NaN` propagates to line `194` and is rejected; `game/trials/compare/src/frame/table.rs:125-163, 228-261` compares integer counts and checks `two.is_finite() && three.is_finite()` at line `238`; `game/trials/compare/src/stats.rs:7-17` sorts with `f64::total_cmp`; `game/clips/src/clip.rs:424` folds with `f64::max` only after `is_finite()` validation at line `348`; `game/bench/src/lib.rs:33` folds `Instant::elapsed().as_nanos() as f64` (always finite).

5. **Suggested fix and regression test.**
   - In `game/trials/compare/src/agree.rs:128`, reject non-finite values in `values()` (`filter(|v| v.is_finite())`), and replace `.fold(0.0, f64::max)` / `.min(...)` with NaN-propagating helpers (`f64::maximum` / `f64::minimum` or explicit `if a.is_nan() || b.is_nan() { f64::NAN } else { a.max(b) }`) in both `agree.rs:172-186` and `report.rs:337-338`.
   - Add unit tests in `game/trials/compare/tests/agree.rs` verifying that `compare` returns `Err` for `NaN` and `inf` in `pos`, `quat`, and `scalar` lines, and a test covering `report.rs`'s count-law maximum formatting when a reading is `NaN`.

### Siblings checked

Checked game/trials/compare/src/agree.rs:190 (scalar propagates NaN), game/trials/compare/src/frame/table.rs:238 (checks is_finite), game/trials/compare/src/stats.rs:10 (total_cmp), game/clips/src/clip.rs:424 (validated is_finite at line 348), and game/bench/src/lib.rs:33 (elapsed nanos, always finite).
