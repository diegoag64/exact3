# checked_subject skips all 24 model laws on any schedule containing Sync(Press), masking Subject PressMode desync

**Status:** Closed
**Systems:** exact-explore-engine test gate and Subject harness
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Stored `PressMode` on `Subject` so `Sync(Press)` only invokes `host.barrier_turns()` and projects waited turns in `PressMode::Synchronous`, guarded `Command::Resume` in `press_differs` on active suspension, and removed the `has_press_barrier` bypass in `checked_subject` so all 24 model laws run on every schedule.
**Severity:** P2
**Related:** LLP 1184 (Vacuous or bypassed tests)

Verification: verified by running.

At `9166f412`, `explore-engine/tests/support/findings.rs:148-159` skips `exact_explore::replay` whenever a schedule contains `Command::Call { call: Call::Sync(SyncCall::Press), .. }` at any position:

```rust
let has_press_barrier = schedule.commands.iter().any(|command| {
    matches!(command, Command::Call { call: Call::Sync(SyncCall::Press), .. })
});
if failure.is_none() && !has_press_barrier {
    failure = replay(&|mode| Laws(harness.subject(mode), vec![]), schedule);
}
```

In parallel, `Subject::open` (`explore-engine/src/lib.rs:36-37`) passes `mode` (`PressMode::Posted`) into `Model::new(harness.app, 100, mode)` without storing `mode`, while `Subject::drive` (`explore-engine/src/lib.rs:218-227`) checks only `call == Call::Posted` and invokes `host.barrier()` synchronously on `Call::Sync(SyncCall::Press)`, clearing `self.queue` and advancing `self.host` while `self.model` (`model/src/engine.rs:831-841, 1026-1027`) merely queues the press under `PressMode::Posted`.

### Trigger
1. Run `cargo test -p exact-explore-engine --test search ten_counterparts_at_runner_bounds` (`explore-engine/tests/search.rs:19-103` -> `explore-engine/tests/search/support.rs:43-155`). `Fixture::Counter`'s alphabet (`explore/src/search.rs:985-989`) emits `Command::Call { call: Call::Sync(SyncCall::Press), owner: argument, action: 0 }`.
2. Drive `harness.subject(PressMode::Posted)` on `Fixture::Counter` with `setup`, `Command::RefuseNext`, `Command::Call { call: Call::Sync(SyncCall::Press), owner: 3, action: 0 }`, then `Command::Call { call: Call::Posted, owner: 3, action: 0 }` and `Command::Drain`.

### Actual vs. Expected
- **Actual:**
  - When `has_press_barrier` is true, `checked_subject` checks only `subject.problems()` (which tracks effect-release pairing and is always empty for effect-free `Fixture::Counter`) and skips all 24 model laws in `exact_explore::replay` (`Later`, `CommitVerdict`, `NoopRevision`, `RefusedCheckpoint`, `RecordReplay`, `RetiredOwner`, `SynchronousOrder`, `FreshEvaluation`, etc.).
  - In `Corpus::enumerate` (`BOUND = 2`), **99 of 1,093** `Fixture::Counter` transitions contain `Sync(Press)` and bypass `replay`.
  - In `Corpus::seeded` (`SEED = 4660`, `STEPS = 80`), `Sync(Press)` is sampled at step 10 (the 11th step) and remains in `schedule.commands` permanently because `checked_subject` returns `Ok((None, reached))`, so **70 of 80 seeded steps** skip all model law checks.
  - Because `Subject::drive` ignores `PressMode`, `RefuseNext` followed by `Sync(Press)` returns `Verdict::CommitRefused` from `host.barrier()` with `queued = []` and `waited.len() = 0`, yet leaves `observation.refuse_next == true` from the unexecuted `self.model`; the subsequent `Posted` + `Drain` then fires the refusal a second time (`Verdict::CommitRefused`, `state = {0: 0, 1: 0, 2: 0}`). Likewise, after 9 `Sync(Press)` calls (`state[0] = 9`, `queued = []`), `self.model.queue` still holds 8 unexecuted items, so a subsequent `Drain` returns `Verdict::Idle` with a stale `proposal` carrying 1 write.
- **Expected:** Per `explore-engine/tests/support/findings.rs:110` and `explore-engine/tests/search.rs:18-103`, `checked_subject` must enforce the non-`PressEquivalence` model laws across the full bounded and seeded search corpora, and `Subject` must keep its witness `Model` synchronized with `Host` for its configured `PressMode`.

### Verification & Siblings Checked
- **Verified by running** `cargo test -p exact-explore-engine --test search ten_counterparts_at_runner_bounds -- --nocapture` and a standalone probe against `exact-explore-engine` confirming the exact desync outputs (`RefuseNext + Sync(Press)` firing twice, stale `Model` queue after 9 presses) and exact bypass counts (`70/80` seeded steps starting at step 10; `99/1093` exhaustive edges on `Fixture::Counter`).
- **Siblings checked:**
  - `explore-runner/src/adapter.rs:229-232` (`RunnerSubject::can_step`): rejects `Call::Sync(SyncCall::Press)` upfront ("the shared press-equivalence probe requires an unavailable resume input"), so `explore-runner/src/checked.rs:61` never skips `exact_explore::replay`.
  - `explore/src/lib.rs:16` (`WireDoor`) and `model/src/engine.rs:1023` (`Model`): both honor `PressMode` and support `Resume`.

### Suggested Fix & Regression Test
- Store `mode: PressMode` on `Subject` in `explore-engine/src/lib.rs` so `Subject::drive` only invokes `host.barrier()` when `call != Call::Posted && (call != Call::Sync(SyncCall::Press) || self.mode == PressMode::Synchronous)` (and projects `host.barrier()`'s verdicts/states onto `response.waited` when running synchronously), keeping `self.model` and `self.host` in lockstep.
- In `explore-engine/tests/support/findings.rs`, stop bypassing all model laws when `has_press_barrier` is true: either run `exact_explore`'s per-step law checks and record-replay check without `press_differs` (since `Engine` lacks `Resume`), or reject `Sync(Press)` in `Subject::can_step` under `PressMode::Posted` (matching `RunnerSubject`) and keep barrier tests on `PressMode::Synchronous`.
- Add regression tests asserting that (1) `RefuseNext` + `Sync(Press)` does not leave `refuse_next == true` or fire twice on a subsequent `Posted` + `Drain`, and (2) `checked_subject` detects a seeded verdict/state fault on a schedule containing `Sync(Press)`.

### Siblings checked

Checked explore-runner/src/adapter.rs:229-232 and explore-runner/src/checked.rs:61 (RunnerSubject rejects Sync(Press) in can_step and never skips replay), explore/src/lib.rs:16 (WireDoor), and model/src/engine.rs:1023 (Model). Only explore-engine skips replay on Sync(Press) and ignores PressMode in Subject::drive.
