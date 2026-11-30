# AppSources::land queues target in self.landed before commit validation, emitting phantom Write records with rolled-back values on refused or failed deliveries

**Status:** Closed
**Systems:** engine/calls (app-source call delivery and turn write recording)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Passed the turn verdict into `Answering::wrote`, always drained `landed` and cleared `landing`, and suppressed `Write` emission for non-accepted verdicts or failed resources rolled back by `release_failed_as_asked`.
**Severity:** P3
**Related:** LLP 1184 (Halfway failure)

Verification: verified by running.

At `9166f412`, `AppSources::land` (`engine/calls/src/source.rs:124-149`) appends `target` to `self.landed` at `engine/calls/src/source.rs:133` as soon as the reply bytes conform to `row.ty`, before `Interim::land_reply` (`engine/interim/src/replies.rs:151-183`) invokes `runner.fulfill(ticket, outcome)` (`:171`) and `runner.land_then()` (`:172`). Afterward, `Interim::finish_turn` (`engine/interim/src/lib.rs:560-564`) unconditionally invokes `S::wrote(runner, &mut writes)` regardless of `verdict` or whether the resource answer actually committed. Both `AppSources::wrote` (`engine/calls/src/source.rs:172-175`) and `CapturedAppSources::wrote` (`engine/calls/src/captured.rs:89-92`) pass `self.landed` to `write_landed` (`engine/calls/src/source.rs:185-196`), which reads `runner.resource(&target)` and emits a `Write { slot: target, value, source: None }` whenever `runner.resource(&target)` is `Some(_)`.

**Reachable trigger:**
Through `Engine::deliver` on `Calling<AppSources>` or `Calling<CapturedAppSources<CLOCK, SHOWN>>` with a resource backed by an app source that already holds a value (an `else empty(...)` placeholder or an earlier accepted reply) and a mounted view that traps on a type-conforming reply:
1. **Refused commit (`Verdict::CommitRefused`):** A resource `r` has placeholder `empty(n=1)`, a view contains `for i in range(10 / r.n)` and `if failed(r) { for j in range(1 / (r.n - 1)) ... }`. Delivering `Reply::Called(Ok([0.0]))` conforms to the shape (`self.landed.push("r")`), traps in `fulfill_inner`, rolls back `r` to `[1]`, traps again in `release_failed_as_asked`'s `commit_again`, and returns `Err` (`Verdict::CommitRefused`).
2. **Rolled-back reply released as failed (`Verdict::Accepted`):** Even without a trap on `failed(r)`, delivering `Reply::Called(Ok([0.0]))` traps in `fulfill_inner`, rolls back `r` to its placeholder `[1]` (or prior accepted value `[5]`), and commits the failure release via `Runner::release_failed_as_asked` (`runner/src/runner/reply.rs:178-182`, `runner/src/runner/admission.rs:330-389`), leaving `r` failed with its old value unchanged.
3. **Follow-up task refusal (`Verdict::CommitRefused`):** A `task ... key=r.n { change(boom) }` traps inside `runner.land_then()`, returning `Verdict::CommitRefused` while `write_landed` still emits a `Write`. (Likewise, an admitted `Ok(None)` / `Verdict::Cancelled` delivery leaves `target` in `self.landed`.)

**Actual vs. expected:**
- **Actual:** `turns(from)[0].writes` contains a phantom `Write { slot: "r", value: "[1]", source: None }` (or `"[5]"` after a rolled-back refresh) carrying the unchanged rolled-back value, including on turns whose verdict is `Verdict::CommitRefused`.
- **Expected:** A delivery whose answer did not commit to the resource (whether `Verdict::CommitRefused`, `Verdict::Cancelled`, or a rolled-back reply released as failed in `release_failed_as_asked`) must record no phantom resource `Write` in `Turn::writes`. Established by `rules/RULES.md` P13 ("Nothing is committed before the step that can refuse it") and `engine/calls/tests/caltrain.rs:253-269` (`wrong_type_refused`, asserting `writes.is_empty()` on refused deliveries).

**Verification and sibling sweep:**
Verified by running a standalone Rust probe compiled against `9166f412` (`exact-engine-calls` + `exact-engine-interim`):
- `Calling<AppSources>` and `Calling<CapturedAppSources<false, false>>` on case 1 returned `Verdict::CommitRefused` with `writes=[Write { slot: "r", value: "[1]", source: None }]`.
- Both types on case 2 (and on a refresh over prior accepted value `[5]`) rolled back `0.0` to `[1]` / `[5]` and still emitted `writes=[Write { slot: "r", value: "[1]", source: None }]` / `"[5]"`.
- Case 3 (`land_then` error) returned `Verdict::CommitRefused` with `writes=[Write { slot: "r", value: "[2]", source: None }]`.
- Siblings checked across all `impl Answering` types in `engine/`: `AppSources` (`engine/calls/src/source.rs:100-176`, also included into `exact-engine-interim` at `engine/interim/src/lib.rs:1089`) and `CapturedAppSources` (`engine/calls/src/captured.rs:68-93`) are both affected; `Declared` (`engine/interim/src/lib.rs:80-99`), `CapturedInputs` (`engine/interim/src/input.rs:1281-1291`), and test-only `Answering` stubs have `CALLS = false` and no-op `wrote`.

**Suggested fix and regression test:**
1. Always drain `self.landed` at turn end (so a refused turn cannot leak targets into a later turn), and only emit `Write` entries when the delivery actually committed the landed value: pass `verdict` (or discard `self.landed` whenever `verdict != Verdict::Accepted`), and record `(target, value)` or check that `target` did not fail in `runner.failed_resources()` (or compare against the pre-turn/landed resource state so a `release_failed_as_asked` rollback never emits a phantom write of the unchanged value).
2. Add tests in `engine/calls/tests/` covering both `AppSources` and `CapturedAppSources` for: (a) a type-conforming reply that traps in a view and fails in `release_failed_as_asked` (`Verdict::CommitRefused`, `writes.is_empty()`), (b) a type-conforming reply that traps and rolls back to a placeholder or prior accepted value while marking the resource failed (`writes.is_empty()`), and (c) a subsequent valid delivery confirming no stale entry leaked from the refused turn.

### Siblings checked

engine/calls/src/source.rs (AppSources, affected; also included into exact-engine-interim at engine/interim/src/lib.rs:1089); engine/calls/src/captured.rs (CapturedAppSources, affected); engine/interim/src/lib.rs (Declared, no-op wrote); engine/interim/src/input.rs (CapturedInputs, no-op wrote); test stubs in slot_tests.rs, drawing_tests.rs, wake_tests.rs (no-op wrote).
