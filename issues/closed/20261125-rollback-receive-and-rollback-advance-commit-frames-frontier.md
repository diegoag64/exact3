# `Rollback::receive` and `Rollback::advance` commit `frames`, `frontier`, `checkpoints`, and partial `Sim` inputs before `catch_up()` succeeds, corrupting and wedging the driver on `PressLimit`

**Status:** Closed
**Systems:** game/replay (rollback driver)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Restored `frames`, `frontier`, `checkpoints`, and `sim` atomically when `catch_up()` or restore fails in `Rollback::advance` and `Rollback::receive`, with regression tests in `game/replay/tests/acceptance.rs`.
**Severity:** P2
**Related:** LLP 1184 (Halfway failure)

Verification: verified by running.

At `9166f412`, `Rollback::validate` (`game/replay/src/rollback.rs:121-130`) only tests incoming `frames` against the checkpoint at `<= tick` and never checks later buffered frames in `tick + 1..self.frontier`. Both `Rollback::receive` (`game/replay/src/rollback.rs:266-282`) and `Rollback::advance` (`game/replay/src/rollback.rs:207-212`) then mutate driver and simulation state (`self.frames.insert`, `self.frontier = Tick(tick.0 + 1)`, `self.sim.restore`, `self.checkpoints.retain`) before calling `self.catch_up()?`. Inside `Rollback::step` (`game/replay/src/rollback.rs:131-159`), `Self::queue(&mut self.sim, &frames)?` calls `sim.input` event-by-event directly on `self.sim` with no rollback on failure, and `step()` only restores `checkpoints[&tick]` when `self.sim.is_paused()`.

### Triggering sequence
1. Construct `Rollback::new(sim)` at `Tick(0)` and call `advance([])` to reach `Tick(1)`.
2. Call `advance([Frame::Player { tick: Tick(1), ordinal: 0, player: Player(0), events: ... }])` with 128 distinct `InputKind::Pressed("a0".."a127")` events at `Tick(1)` (succeeds, reaching `Tick(2)` with 128 buffered presses).
3. Call `receive(Frame::Player { tick: Tick(0), ordinal: 0, player: Player(0), events: ... })` with 129 disjoint `InputKind::Pressed("b0".."b128")` events at `Tick(0)`.
4. Call `advance([])` repeatedly after the error.

### Actual vs. expected
- **Actual:** `validate(Tick(0), &merged)` passes on `checkpoints[Tick(0)]` (0 buffered presses). `receive` commits `self.frames[Tick(0)]`, rewinds `self.sim` to `Tick(0)`, and deletes `checkpoints[Tick(1)]` and `checkpoints[Tick(2)]`. During `catch_up()`, Tick 0 runs (buffering 129 presses in `pending.presses` for `PlayerInput::MAX_WINDOW = 60` ticks), then Tick 1's `Self::queue` pushes 127 events (`"a0".."a126"`) into `self.sim.input.pending.queue` before failing on `"a127"` with `Refused::PressLimit` (`129 + 127 == 256 >= PlayerInput::MAX_ACTIONS`). `receive` returns `Err`, leaving the refused frame committed in `self.frames[Tick(0)]`, `checkpoints[Tick(2)]` lost, `self.sim.tick() == Tick(1) < frontier`, `self.sim.hash()` mutated, `!is_paused()`, and 127 half-queued events stuck in `pending.queue`. Each subsequent `advance([])` commits another frontier tick (`self.frames.insert` + `self.frontier += 1`), skips checkpoint restore in `step()` because `!is_paused()`, re-queues 127 duplicate events on top of `pending.queue`, and fails again with `PressLimit` — permanently wedging the driver.
- **Expected:** Under `rules/RULES.md` P13 (*"Nothing is committed before the step that can refuse it"*) and the refusal-atomicity contract tested by `game/replay/tests/acceptance.rs:532-564`, a refused `receive` or `advance` leaves `self.frames`, `self.frontier`, `self.checkpoints`, and `self.sim` (including `sim().tick()` and `sim().hash()`) unchanged.

### Verification and siblings checked
Verified by compiling and running a standalone probe against the prebuilt `exact_game_core` and `exact_game_replay` crates:
- Before `receive`: `tick = Tick(2)`, `hash = 0x129b1de4b6f57160`.
- `receive` returned `Err(Error("player 0 action `a127` exceeds 256 buffered actions; consume presses or bind fewer actions"))`.
- After the refused `receive`: `tick` dropped to `Tick(1)`, `hash` changed to `0xdf92be1f9977236a`, `is_paused() == false`, and `sim().holding().len() == 256` (129 held actions + 127 half-queued presses).
- Two subsequent `advance([])` calls both returned the same `PressLimit` error while growing `sim().holding().len()` from `256` to `383` to `510` (+127 duplicate queued presses per call).

Siblings checked:
- `Rollback::advance` (`game/replay/src/rollback.rs:207-212`): shares the same halfway-commit pattern (`frames.insert` and `frontier` increment before `catch_up()?`), which also breaks if paused ticks accumulate frames across `Tick(0)` and `Tick(1)` whose combined presses exceed `MAX_ACTIONS` or if `catch_up` fails for any reason.
- `Rollback::confirm_content` (`game/replay/src/rollback.rs:297-344`): validates bounds, checkpoints, and `validate_content` before calling `sim.confirm` or `recorder.append` (clean).
- `Recorder::observe_content` (`game/replay/src/recorder.rs:63-142`): validates all events before `append` (clean).
- `Replay::open_options` (`game/replay/src/replay.rs:161-173`): validates frames on fresh `good.open()` probes before returning `Ok` (clean).

### Suggested fix and regression test
Stage resimulation before committing state: run `catch_up` on a cloned checkpoint (`self.checkpoints[&base].open()`) with the candidate `frames`/`frontier` and collect new boundary checkpoints in a local map, or keep the prior `sim` checkpoint, overwritten `frames` entry, `frontier`, and pruned `checkpoints` and restore them on `Err` (ensuring `Self::queue` never leaves partial inputs in `self.sim`). Add a regression test in `game/replay/tests/acceptance.rs` running the 128 + 129 `Pressed` sequence and asserting that `receive` returns `Err`, `sim().tick()` and `sim().hash()` are unchanged, and a subsequent `advance([])` succeeds.

### Siblings checked

Checked Rollback::advance (same halfway-commit before catch_up), Rollback::confirm_content (validates before mutating), Recorder::observe_content (validates before append), and Replay::open_options (probes on good.open() before committing).
