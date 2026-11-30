# exact_canvas_wake skips draining queued inputs, sets ran=true prematurely, and causes fatal OwnerGone refusals on concurrent input

**Status:** Closed
**Systems:** apple/inputs, apple/canvas, apple/src (Canvas timer wake & run loop)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Drained earlier queued inputs before posting the deadline in exact_canvas_wake, setting *ran only when turns record and accepting OwnerGone, WrongSession, and StaleGeneration verdicts without refusal.
**Severity:** P1
**Related:** LLP 1184 (Out of order)

Verification: verified by running.

At `9166f412`, `exact_canvas_wake` in `apple/inputs/entries.rs:150-172` does not drain earlier queued inputs before posting the deadline wake, sets `*ran = true` unconditionally before executing a turn, and calls `exact_session_run` (`apple/src/lib.rs:281-293`) only once:

- `apple/inputs/entries.rs:158-165`: posts `e.engine.post_deadline(*token, now)`, and on `Verdict::Queued` sets `*ran = true` and calls `exact_session_run(raw)` once.
- `apple/src/lib.rs:281-293`: `exact_session_run` runs one queued event (`e.run()`) and rejects any verdict outside `Accepted | Idle | Dropped`.
- `apple/canvas/session.rs:713-733`: `exact_canvas_run_native` runs one queued event and rejects any verdict outside `Dropped | WrongSession | StaleGeneration | Accepted | Idle` (it does not accept `OwnerGone`).

### Trigger
In a Canvas iOS app with timers (where `apple/tool/src/build/canvas.rs:22-28,78,88` enables `exact_canvas_seek`, sets `-D CAPTURED_CLOCK`, and aliases `exact_session_wake = exact_canvas_wake`):
1. A timer is armed via `Wake.rearm` (`apple/swift/Wake.swift:21-57`).
2. A user taps a button or edits a field (`apple/swift/Applier.swift:1326-1343`, `1353-1377`), queueing a shown/native input in `engine.core.at.queue` and scheduling `DispatchQueue.main.async` to call `exact_canvas_run_native` (or `exact_session_run`).
3. Before that async block executes, the `DispatchSourceTimer` fires on `.main` and invokes `Wake.fire` -> `exact_canvas_wake` (`apple/swift/Wake.swift:43,68`).

### Actual vs. expected
- **Actual:** Because `exact_canvas_wake` does not drain the queue first, `post_deadline` queues the `Event::Clock` wake behind the earlier input (the earlier input has not run yet, so `clock.owner()` still matches `*token`). `exact_canvas_wake` then sets `*ran = true` and calls `exact_session_run(raw)` once, which pops and runs only the earlier input and leaves the wake stranded in the queue:
  1. When the earlier input is accepted (`Verdict::Accepted`), `Interim::record_turn` (`engine/interim/src/record.rs:170`) retires `clock.owner()` via `retire_after_commit(true)` (`engine/interim/src/input.rs:943-949`), regardless of whether the input cancelled the timer or whether a live clock is installed. When the scheduled `DispatchQueue.main.async` next executes `exact_canvas_run_native` (`apple/swift/Applier.swift:1357`) or `exact_session_run` (`apple/swift/Applier.swift:1385`), the stranded wake pops and calls `fire_deadline` -> `check_wake` (`engine/interim/src/input.rs:1112-1129`), returning `Verdict::OwnerGone`. Neither `exact_canvas_run_native` nor `exact_session_run` accepts `OwnerGone`, so the call records `"turn OwnerGone; inspect the engine record"` and returns `false`, causing `Applier.swift:1361` (or `1385`) to call `self.refuse(self.sessionError())` and display a fatal refusal overlay.
  2. If the earlier queued input itself returns `WrongSession` or `StaleGeneration`, `exact_session_run` immediately fails with `"turn WrongSession/StaleGeneration; inspect the engine record"`, and `*ran` was already set to `true` even though no turn was recorded.
  3. If the earlier queued input is `Dropped`, `*ran = true` is still reported to `Wake.fire` even though no turn was recorded and the wake has not yet run.
- **Expected:** Per `rules/RULES.md` P14 and the sibling implementations `exact_clock_shown_wake` (`apple/inputs/captured.rs:167-215,358-371`) and `exact_images_wake` (`apple/images/src/entries.rs:247-260`), `exact_canvas_wake` should drain earlier queued inputs first (accepting `Accepted | Dropped | WrongSession | StaleGeneration | OwnerGone`), then post and run the wake itself while setting `*ran` only when a turn actually records and silently accepting `WrongSession | StaleGeneration | OwnerGone` without triggering a fatal refusal.

### Verification and siblings
Verified by running a standalone Rust probe compiled with the Canvas flags (`--cfg exact_typography --cfg exact_native --cfg exact_scene_admission --cfg exact_canvas_draw --cfg exact_apple_canvas --cfg exact_canvas_seek --cfg exact_canvas_field_events`, `exact-apple-session` feature `canvas-draw`) calling `exact_apple_session::canvas::create`, `exact_canvas_post_press`, `exact_canvas_deadline`, `exact_canvas_wake`, and then `exact_canvas_run_native` / `exact_session_run`:
- `live_clock=true` + follow-up `exact_canvas_run_native`: `exact_canvas_wake` returned `ok=true, ran=true, err=""`; follow-up `exact_canvas_run_native` returned `ok=false, ran=false, err="turn OwnerGone; inspect the engine record"`.
- `live_clock=true` + follow-up `exact_session_run`: `exact_canvas_wake` returned `ok=true, ran=true, err=""`; follow-up `exact_session_run` returned `ok=false, err="turn OwnerGone; inspect the engine record"`.
- `live_clock=false` (seek clock) + follow-up `exact_canvas_run_native`: `exact_canvas_wake` returned `ok=true, ran=true, err=""`; follow-up `exact_canvas_run_native` returned `ok=false, ran=false, err="turn OwnerGone; inspect the engine record"`.

Siblings checked:
- `apple/inputs/captured.rs:167-215,358-371` (`exact_clock_shown_wake`): drains first, sets `*ran |= recorded`, and accepts `OwnerGone`.
- `apple/images/src/entries.rs:247-260` (`exact_images_wake`): drains first via `ImageSession::drain`, then delegates to `captured::run_wake`.
- `apple/inputs/entries.rs:104-118` (`exact_session_wake` under `#[cfg(all(exact_apple_canvas, not(exact_canvas_seek)))]`): never selected when a Canvas plan has timers because `apple/tool/src/build/canvas.rs:78,88` always sets `exact_canvas_seek` whenever `selection::clock(plan)` is true (and omits `Wake.swift` otherwise).

### Suggested fix and regression test
Mirror `captured::drain` and `captured::run_wake` in `exact_canvas_wake` (`apple/inputs/entries.rs:150-172`): loop `engine.run()` until `Verdict::Idle` (recording `*ran |= recorded` via turn count delta, running `settle` when a turn records, and accepting `Accepted | Dropped | WrongSession | StaleGeneration | OwnerGone`), then call `post_deadline(*token, now)`, run the queued wake once if `Verdict::Queued`, update `*ran |= recorded`, and return `true` on `WrongSession | StaleGeneration | OwnerGone`. Add a unit test in `apple/canvas/session_inputs_tests.rs` (or `apple/inputs/tests.rs` under Canvas cfgs) that queues a press, invokes `exact_canvas_wake`, then runs `exact_canvas_run_native`, asserting no refusal and proper re-arming/firing of the timer.

### Siblings checked

apple/inputs/captured.rs:167-215,358-371; apple/images/src/entries.rs:247-260; apple/inputs/entries.rs:104-118
