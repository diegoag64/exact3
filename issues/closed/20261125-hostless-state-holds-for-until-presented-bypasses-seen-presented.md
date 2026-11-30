# Hostless State::holds for Until::Presented bypasses seen.presented and between-turn journaling, reporting unacknowledged revisions as presented

**Status:** Closed
**Systems:** hostless session state / presentation tracking / selection staleness / replay journal
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Updated State::holds for Until::Presented to skip draining while an external revision is unacknowledged or refused, journal drained TakeRevision and Acknowledge transitions into between, update seen.presented, and evaluate against seen.presented.
**Severity:** P2
**Related:** LLP 1184 (Back doors)

Verification: verified by reading.

At `9166f412`, `State::holds` (`session/src/state.rs:1204-1226`) handles `Until::Presented(wanted)` by manipulating `self.engine` directly outside `State::handle` (`session/src/state.rs:442-468`), introducing three coupled defects:

1. **False-positive satisfaction on unacknowledged in-flight revisions (and silent auto-acknowledgement after `Op::Refuse`):** When a client drives the session via `Client`'s `Engine` methods (`session/src/client.rs:148-158`) and calls `Op::TakeRevision` (setting `self.seen.engine = R` while `self.seen.presented` stays `0`, and leaving revision `R` in flight on `self.engine`), `self.engine.take_revision()` returns `Ok(None)` (`engine/interim/src/lib.rs:957-960`). `State::holds` then reads `let revision = self.seen.engine;` (`state.rs:1218`) and calls `condition::presented(revision, revision, revision, wanted.unwrap_or(revision), true)` (`state.rs:1219-1225`), passing `self.seen.engine` as the `presented` argument and falsely returning `Ok(Answer::Held(...))` for an unacknowledged revision. Furthermore, if the client explicitly sent `Op::Refuse(ack)` (`scene/src/producer.rs:145-150` clears `in_flight` and `acknowledged`), `State::holds`'s `while let Some(revision) = self.engine.take_revision()` loop silently takes the replacement whole revision `R + 1` and calls `self.engine.acknowledge(ack)` behind the client's back, overriding the refusal while still leaving `self.seen.presented == 0`.
2. **`self.seen.presented` is never updated (`session/src/state.rs:1216`):** When `State::holds` drains and acknowledges revisions in normal hostless CLI use, it updates only `self.seen.engine = h.revision;` and never updates `self.seen.presented`. As a result:
   - `State::selected_node` (`session/src/selection.rs:227`) always stamps `presented_revision = 0` even after `exact wait --presented` presented revisions `1, 2, ...`.
   - `State::read_selected` (`session/src/selection.rs:271-277`: `if self.seen.presented != expected.presented`) fails to detect that revisions were presented across an intervening `exact wait --presented`.
   - `State::absorb` (`session/src/state.rs:590`) stores `self.seen` into `self.revisions`, so `exact record` (`session/src/record.rs:157`, `session/api/src/record.rs:221-222`) prints `revisions engine 1 applied absent presented 0`, contradicting `wait --presented`'s own answer (`presented 1`).
3. **Unjournaled presentation transitions lost on replay (`self.between`):** Unlike `State::handle` (`session/src/state.rs:461-467`), `State::holds` never records the `Op::TakeRevision` and `Op::Acknowledge` operations it executes in `self.between`. When `Op::Reopen` or `Op::SetStyle` runs `State::rebuild` -> `State::replay` (`session/src/state.rs:1067, 1076-1178`), those acknowledgements are absent from `self.between`, resetting `self.seen.engine` and the rebuilt engine's scene producer back to `0` so a subsequent `exact wait <R> --presented` misses even though revision `R` was already presented before the reopen/edit.

### Triggering sequences
- **Unacknowledged revision (via `Client` / session protocol):** Send `Op::Open("/")`, then `Op::TakeRevision` (receiving revision `1`, unacknowledged), then `Op::Wait { until: Until::Presented(Some(1)), within_ms: 0, host: None }`. It returns `Ok(Answer::Held("revisions engine 1 applied 1 presented 1; wanted 1; ..."))`.
- **Stale `seen.presented` and lost replay state (via CLI):**
  1. `exact open /`
  2. `exact select <test_id>` (records `presented_revision: 0`)
  3. `exact wait --presented --within 0` (acknowledges revision `1`, leaves `self.seen.presented == 0`, appends nothing to `self.between`)
  4. `exact type <field> --text "hi"` -> `exact record` reports `revisions engine 1 applied absent presented 0`; `exact wait --presented --within 0` acknowledges revision `2` (`self.seen.engine = 2`, `self.seen.presented` still `0`).
  5. `Op::Selected { expected (from step 2), .. }` bypasses `selection.rs:271`; or running `exact set-style ...` / `exact reopen <checkpoint>` resets `self.seen.engine` from `2` back to `0`, causing `exact wait 2 --presented --within 0` to fail with `session.wait-missed`.

### Actual vs. expected
- **Actual:** `State::holds` reports unacknowledged in-flight revisions as presented, leaves `self.seen.presented` stale at `0`, and omits its `TakeRevision`/`Acknowledge` transitions from `self.between`.
- **Expected:** `State::handle` (`session/src/state.rs:442-467`) tracks `self.seen.engine` and `self.seen.presented` separately and records accepted presentation calls in `self.between`; `State::read_selected` (`session/src/selection.rs:271-277`) requires `self.seen.presented` to advance when revisions are presented; and `Until::Presented` checks `presented >= wanted` (matching `Running::observe_condition` at `session/src/hosts.rs:1318-1327` and `session/src/condition_tests.rs:33-44`).

### Verification and sibling check
Verified by reading `session/src/state.rs`, `session/src/selection.rs`, `session/src/condition.rs`, `session/src/condition_tests.rs`, `session/src/record.rs`, `session/api/src/record.rs`, `session/src/client.rs`, `session/src/hosts.rs`, `session/host/interim/src/lib.rs`, `engine/interim/src/lib.rs`, and `scene/src/producer.rs` at `9166f412`.

Sibling paths checked:
- Hosted `Running::admit_wait` and `Running::observe_condition` (`session/src/hosts.rs:1255-1270, 1318-1327`): freeze `Until::Presented(None)` to `at.applied` at admission and compare `at.presented` separately from `at.applied` (not affected).
- `Interim::present` (`session/host/interim/src/lib.rs:390-404`): invokes `Op::TakeRevision` and `Op::Acknowledge` through `self.call(...)` (i.e. `State::handle`), keeping `seen.engine`, `seen.presented`, and `self.between` consistent (not affected).

### Suggested fix and regression test
- In `State::holds` for `Until::Presented(wanted)` (`session/src/state.rs:1204-1226`):
  - Only drain/auto-acknowledge when no external client has an unacknowledged or refused revision pending (or update both `self.seen.engine = h.revision` and `self.seen.presented = h.revision`, and record each executed `Op::TakeRevision` and `Op::Acknowledge(ack)` in `self.between` as `State::handle` does).
  - Evaluate `crate::condition::presented(self.seen.engine, self.seen.engine, self.seen.presented, wanted.unwrap_or(self.seen.engine), true)` using `self.seen.presented` instead of `self.seen.engine`.
- Add unit tests in `session/src/state_tests.rs` verifying that: (1) after `Op::TakeRevision` without `Op::Acknowledge`, `State::holds(&Until::Presented(Some(1)))` returns `Err`; (2) after `State::holds(&Until::Presented(None))` drains a revision, `self.seen.presented` advances, `State::read_selected` rejects a pre-wait `PresentedNode`, and `Op::Reopen` / `Op::SetStyle` preserves `self.seen.engine` and `self.seen.presented`.

### Siblings checked

Checked Running::admit_wait and Running::observe_condition (session/src/hosts.rs:1255-1270, 1318-1327), which pass at.presented separately from at.applied, and Interim::present (session/host/interim/src/lib.rs:390-404), which routes Op::TakeRevision and Op::Acknowledge through State::handle.
