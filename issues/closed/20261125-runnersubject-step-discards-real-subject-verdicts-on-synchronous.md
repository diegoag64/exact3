# RunnerSubject::step discards real subject verdicts on synchronous-wait drained turns

**Status:** Closed
**Systems:** exact-explore-runner RunnerSubject conformance adapter
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Projected each real subject's `settle_action` outcome onto `waited.verdict` and synchronized `waited.records.last_mut().verdict` after `self.releases` in `RunnerSubject::step`, with regression tests for waited no-op, refused, trapping, and release-mismatch turns.
**Severity:** P2
**Related:** LLP 1184 (Vacuous or bypassed tests)

Verification: verified by running.

At `9166f412`, `RunnerSubject::step` (`explore-runner/src/adapter.rs:440-446`) discards the boolean result of `self.settle_action(...)` for every queued turn drained during a synchronous wait (`response.waited`) and never updates `waited.records.last_mut().verdict`:

```rust
for (index, waited) in response.waited.iter_mut().enumerate() {
    let (_, action) = before.queued[index];
    let old = self.observation.state.clone();
    let _accepted = self.settle_action(action, waited.verdict == Verdict::CommitRefused);
    self.releases(waited, &self.observation.clone());
    self.project(waited, &old);
}
```

By contrast, non-waited `Command::Drain` and `Command::Call { call: Call::Sync(_), .. }` turns at `explore-runner/src/adapter.rs:469-477` and `577-586` project `accepted` onto `response.verdict` and copy `response.verdict` onto `record.verdict`.

### Trigger
Replay a schedule through `replay_checked` or `replay_checked_on` (`explore-runner/src/checked.rs:8-21`) in which a queued no-op or trapping action is drained by an admitted synchronous call (such as `Call::Sync(SyncCall::Agent)` on `Fixture::Counter`):
- `call post 3 2` -> `call Agent 3 0` against a `Subject` whose `action(2, false)` erroneously returns `false`.
- `refuse` -> `call post 3 2` -> `call Agent 3 0` against a `Subject` whose `action(2, true)` erroneously returns `true`.
- `call post 3 1` -> `call Agent 3 2` against a `Subject` whose `action(1, false)` erroneously returns `true`.
- Or `call post 3 0` -> `call Agent 3 2` on `Fixture::RefusedCommit` against a `Subject` that drops requests, triggering `self.releases(waited, ...)` to set `waited.verdict = Verdict::AppRefused`.

### Actual vs. Expected
- **Actual:** Because `_accepted` is discarded, `waited.verdict` and `waited.records[0].verdict` retain the reference `Model` (`self.ledger`) verdict rather than the real subject's outcome. `exact_explore::check` (`explore/src/search.rs:133-142, 480-491, 533-535`) validates each `waited` response against `self.ledger`'s own verdict and returns `Ok(None)` for all three broken subjects above, whereas draining the exact same queued actions with `Command::Drain` fails `Law::CommitVerdict` or `Law::FreshEvaluation`. In addition, when `self.releases` overrides `waited.verdict = Verdict::AppRefused` (`adapter.rs:414-416`), `waited.records[0].verdict` and `response.records[0].waited[0].verdict` remain `Verdict::Accepted`.
- **Expected:** Per `explore-runner/src/adapter.rs:8-9, 438-439, 469-477` ("The reference model is a carrier ledger and proposal witness only... every runnable action still executes real code") and `explore/src/search.rs:133-142, 480-491, 533-535`, `RunnerSubject::step` must project the real subject's `accepted` outcome onto `waited.verdict` and synchronize `waited.records.last_mut().verdict` (including after `self.releases`), matching the non-waited path.

### Verification & Siblings Checked
- **Verified by running** a standalone probe wrapping `Runner<Carrier>` in `Subject` adapters (`FlipA2`, `FlipA1`, `DropRequests`) through `replay_checked_on` and `RunnerSubject::step`:
  - Valid `a2` returning `false`: `drain` -> `Ok(Some((CommitVerdict, ...)))`; `call Agent 3 0` -> `Ok(None)`.
  - Refused `a2` returning `true`: `drain` -> `Ok(Some((CommitVerdict, ...)))`; `call Agent 3 0` -> `Ok(None)`.
  - Trapping `a1` returning `true`: `drain` -> `Ok(Some((FreshEvaluation, ...)))`; `call Agent 3 2` -> `Ok(None)`.
  - Release mismatch during `waited`: `waited[0].verdict == AppRefused`, while `waited[0].records[0].verdict == Accepted` and `record.waited[0].verdict == Accepted`.
- **Siblings checked:** Checked all other `DoorSubject` implementations (`explore-engine/src/lib.rs`, `explore-engine/tests/support/findings.rs`, `explore/src/lib.rs`, `model/src/engine.rs`). `RunnerSubject::step` is the only adapter with a `response.waited` loop; its own non-waited action path (`adapter.rs:469-477, 577-581`) already performs this verdict projection and record update.

### Suggested Fix & Regression Test
- In `explore-runner/src/adapter.rs:440-446`, apply the same verdict projection as lines 470-476 and update the waited record verdict after `self.releases`:
  ```rust
  let accepted = self.settle_action(action, waited.verdict == Verdict::CommitRefused);
  if accepted && waited.verdict != Verdict::Accepted {
      waited.verdict = Verdict::Accepted;
  }
  if !accepted && waited.verdict == Verdict::Accepted {
      waited.verdict = Verdict::AppRefused;
  }
  self.releases(waited, &self.observation.clone());
  self.project(waited, &old);
  waited.records.last_mut().expect("waited witness record").verdict = waited.verdict;
  ```
- Add regression tests in `explore-runner/tests/regression/adapter.rs` verifying that `replay_checked_on` rejects a `Subject` returning the wrong acceptance boolean during a `Call::Sync(SyncCall::Agent)` wait (for valid no-op, refused no-op, and trapping actions) and keeps `waited.records[0].verdict` equal to `waited.verdict` on a release mismatch.

### Siblings checked

Checked all DoorSubject implementations (explore-runner/src/adapter.rs non-waited path at lines 469-477 and 577-581, explore-engine/src/lib.rs, explore-engine/tests/support/findings.rs, explore/src/lib.rs, model/src/engine.rs). Only RunnerSubject::step's response.waited loop discards _accepted and omits updating waited.records[0].verdict.
