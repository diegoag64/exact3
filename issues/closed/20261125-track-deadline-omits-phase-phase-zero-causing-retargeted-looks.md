# `Track::deadline` omits `phase != Phase::ZERO`, causing retargeted looks to report finished one tick early in `Looks::until`, `Looks::running`, and `Sim::why_awake`

**Status:** Closed
**Systems:** game/core, game/derive (looks and tracks)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Included `u64::from(self.phase != Phase::ZERO)` via checked addition in `Track::deadline` and saturated `Track::ends`, with regression tests in `game/core/tests/track_deadline.rs` and `game/core/tests/tools.rs`.
**Severity:** P2
**Related:** LLP 1184 (Asymmetric pairs)

Verification: verified by running.

At `9166f412`, `Track::ends` (`game/core/src/looks.rs:830-832`) accounts for a non-zero starting phase via `Tick(self.start.0 + self.ticks as u64 + u64::from(self.phase != Phase::ZERO))`, whereas `Track::deadline` (`game/core/src/looks.rs:835-837`) computes `self.start.0.checked_add(u64::from(self.ticks)).map(Tick)` and omits `+ u64::from(self.phase != Phase::ZERO)`. `components! { tracks: [...] }` (`game/derive/src/list.rs:227-230`) generates `Look::until()` by calling `Track::deadline`, which populates `Looks::tracks` (`game/core/src/looks.rs:503-511`), `Looks::until()` and `Looks::running()` (`game/core/src/looks.rs:289-304`), and `Sim::why_awake()` (`game/core/src/why.rs:105-112`).

### Triggering sequence
1. Declare a tracked look via `components! { tracks: [Fade(alpha)] }` and emit `Fade { alpha: Track::constant(0.0).retarget(Tick(10), Phase::from_bits(32_768), 1.0, 5) }` in `Game::present`.
2. Advance the simulation to `Tick(15)` and query `track.deadline()`, `Fade::until()`, `sim.looks().until()`, `sim.looks().running(Tick(15))`, and `sim.why_awake()`.
3. For the upper `u64` boundary, construct `Track { start: Tick(u64::MAX - 1), phase: Phase::from_bits(1), ticks: 1, ..Track::constant(0.0) }` and call `deadline()` and `ends()`.

### Actual vs. expected
- **Actual:** `track.ends()` returns `Tick(16)` and `track.at(Tick(15), 0.0)` returns `0.9` (the track does not reach `target = 1.0` until `(Tick(15), 0.5)`), yet `track.deadline()`, `Fade::until()`, and `sim.looks().until()` return `Some(Tick(15))`. Because `Looks::running(now)` filters on `*end > now`, `sim.looks().running(Tick(15))` is empty and `sim.why_awake().tracks` is empty while the look is still animating across tick 15. At `start = Tick(u64::MAX - 1)`, `ticks = 1`, `phase = Phase::from_bits(1)`, `deadline()` returns `Some(Tick(u64::MAX))` instead of `None`, while `ends()` panics in debug (wraps in release) on overflow.
- **Expected:** `Track::deadline()` includes `+ u64::from(self.phase != Phase::ZERO)` via checked addition so it agrees with `Track::sample` (`game/core/src/looks.rs:856-901`, including `ticks == 0` with `phase != Phase::ZERO`), `Track::ends()`, and `Awake::tracks` (`game/core/src/why.rs:51`: *"The looks whose tracks run past the tick that runs next"*), returning `Some(Tick(16))` in the example and `None` on overflow.

### Verification and siblings checked
Verified by compiling and running a standalone probe against the prebuilt `exact_game_core` crate:
- `track.ends()` returned `Tick(16)`, `track.at(Tick(15), 0.0)` returned `0.9`, and `track.at(Tick(15), 0.5)` returned `1.0`.
- `track.deadline()`, `Fade::until()`, and `sim.looks().until()` all returned `Some(Tick(15))`.
- At `sim.tick() == Tick(15)`, `sim.looks().running(Tick(15)).count() == 0` and `sim.why_awake().tracks == []`.
- For `start = Tick(u64::MAX - 1)`, `ticks = 1`, `phase = Phase::from_bits(1)`: `edge.deadline()` returned `Some(Tick(u64::MAX))` and `edge.ends()` panicked at `game/core/src/looks.rs:831` with `attempt to add with overflow`.

Siblings checked:
- `Track::ends` (`game/core/src/looks.rs:830-832`): includes `phase != Phase::ZERO` but uses unchecked `+` (overflows at `u64::MAX - 1` with `ticks = 1, phase != ZERO`).
- `Track::sample` (`game/core/src/looks.rs:856-901`): exact for all phases, including `ticks == 0` with `phase != Phase::ZERO` (where the value transitions during `start`, so `start + 1` is still the exact finite end).
- `components! { tracks: [...] }` (`game/derive/src/list.rs:227-230`): delegates solely to `Track::deadline`.
- `audio::Voice` (`game/audio/src/lib.rs:206-209`): registered under `looks:` (not `tracks:`), so it does not generate `Look::until`, and `audio::wire` (`game/audio/src/wire.rs:197-199`) preserves `track.phase`.

### Suggested fix and regression test
Change `Track::deadline` to:
```rust
pub fn deadline(&self) -> Option<Tick> {
    self.start
        .0
        .checked_add(u64::from(self.ticks))
        .and_then(|end| end.checked_add(u64::from(self.phase != Phase::ZERO)))
        .map(Tick)
}
```
And consider saturating or documenting `Track::ends` against overflow at `u64::MAX`. Add regression tests in `game/core/tests/track_deadline.rs` and `game/core/tests/tools.rs` covering a mid-tick retarget (`Phase::from_bits(32_768)`), `ticks == 0` with non-zero phase, `Sim::why_awake()` at `start + ticks`, and the `u64::MAX - 1` overflow boundary.

### Siblings checked

Checked Track::ends (includes phase != ZERO but overflows unchecked), Track::sample (exact for non-zero phase including ticks == 0), components! tracks: expansion in game/derive/src/list.rs (delegates to Track::deadline), and audio::Voice in game/audio/src/lib.rs (uses looks:, not tracks:, and wire.rs preserves phase).
