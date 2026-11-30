# conform() fails open by discarding refused/unreached steps and accepting platform hosts without a witness

**Status:** Closed
**Systems:** session/host/tests/conformance
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Made conform() refuse platform hosts without a witness and report refused verbs and unreached steps as failures, and updated the web conformance test and iOS control seed to assert empty refused and unreached reports.
**Severity:** P2
**Related:** LLP 1184 (Fail-open defaults)

Verification: verified by reading.

At `ae43d6e8`, `session/host/tests/conformance/src/lib.rs:769-771` defines:

```rust
pub fn conform<H: Host>(host: &mut H, app: &Path, scratch: &Path) -> Result<Vec<Failure>, String> {
    conform_with(host, app, scratch, None).map(|report| report.failures)
}
```

This wrapper silently discards `report.refused`, `report.unreached`, and `report.edits`, and passes `witness = None` even when `host.about().platform.is_some()`. Both callers of `conform()` in the repository — `session/web/tests/conformance.rs:21-23` (which passes `Web`, a host declaring `platform: Some("web")` at `session/web/src/lib.rs:194`) and `session/host/tests/conformance/tests/notes.rs:54-55` (the blocking-gate `the_interim_host_conforms` test) — assert only `assert_eq!(failures, [])`.

### Trigger
1. **Vacuous pass via declared refusal:** Call `exact_session_host_conformance::conform(&mut host, &app, scratch)` (as in `session/host/tests/conformance/tests/notes.rs:54` or `session/web/tests/conformance.rs:21`) on a host that adds a core verb such as `"open"` (or `"press"`, `"show"`, `"requests"`, `"set-token"`, `"set-style"`, `"reopen"`) to `about().refuses` and returns `about.refusal(verb)`. In `conform_with` (`lib.rs:521-527, 825-859`, `round_trip.rs:45-59`, `typed.rs:64-75`), declared refusals are recorded in `report.refused` and dependent steps in `report.unreached` without pushing to `report.failures`; if `open` is refused, `relaunch` replays an empty `journal` against the unchanged launch state and returns `report.failures == []`. `conform()` drops `refused`/`unreached` and returns `Ok(vec![])`.
2. **Unwitnessed platform host:** Run `cargo test -p exact-session-web --test conformance` (`session/web/tests/conformance.rs:6-23`). Because `conform()` does not reject hosts with `platform.is_some()`, `Through::Platform` claims on `Web` are never checked against a platform witness in that test.

### Actual vs. Expected
- **Actual:** `conform()` returns `Ok(vec![])` when verbs are refused and steps go unreached, and silently accepts platform hosts without a witness.
- **Expected:** `session/host/tests/conformance/src/lib.rs:26-31, 767-768` states that every host with a platform supplies a witness via `conform_with` because platform claims are otherwise unchecked, and `conform()`'s doc claims "none means the host conforms." Under `rules/RULES.md` P13 ("Check before acting, fail loudly. ... No default body, flag default or exit status hides a failure"), `conform()` should refuse platform hosts without a witness and fail when `report.refused` or `report.unreached` is non-empty, or be removed in favour of `conform_with` so callers must inspect the full `Report` and supply a witness for platform hosts.

### Verification & Siblings Checked
Verified by reading `session/host/tests/conformance/src/lib.rs:26-38, 510-527, 765-927`, `session/host/tests/conformance/src/round_trip.rs:45-59`, `session/host/tests/conformance/src/typed.rs:64-75`, `session/host/tests/conformance/tests/notes.rs:49-61, 451-469`, `session/web/tests/conformance.rs:1-37`, and `session/web/src/lib.rs:191-196`.

Siblings checked:
- `session/web/tests/support/carrier.rs:397-414` (`the_web_host_conforms_with_browser_witness`): clean — passes `Some(&mut witness)` to `conform_with` and asserts `report.unreached == []` and `report.refused == []` (this runs alongside `--test conformance` when `--lib` is included in `session-web-conformance-lib.toml`, but not when `--test conformance` runs standalone).
- `session/ios/tests/notes.rs:29-41`, `session/host/tests/conformance/tests/notes.rs:459-469`, `session/host/tests/conformance/tests/replayed.rs:153-166`: clean — assert full `Report` equality (empty `failures`, `refused`, `unreached`).
- `session/ios/tests/support/seeds.rs:131-143, 183-187`: **same pattern** — calls `conform_with` with a witness, but only collects `report.failures` and never asserts `report.refused.is_empty()` / `report.unreached.is_empty()` on the `Seed::None` control run.
- `session/host/tests/conformance/src/inputs.rs:7-145` (`conform_inputs`): **related pattern** — returns only `Vec<Failure>` and treats any verb in `about().refuses` that returns a named refusal as passing without reporting refused/unreached records to the caller.
- `session/ios/tests/support/navigation_forms.rs:9-171`: clean — checks witness counts and fails on any refused record.

### Suggested Fix & Regression Test
- Either remove `conform()` and migrate `session/host/tests/conformance/tests/notes.rs:54` and `session/web/tests/conformance.rs:21` to `conform_with` (supplying a witness or asserting full `Report` with empty `refused`/`unreached`), or have `conform()` return `Err` when `host.about().platform.is_some()` and convert non-empty `report.refused` / `report.unreached` into failures. Also assert `report.refused.is_empty() && report.unreached.is_empty()` for the `Seed::None` control in `session/ios/tests/support/seeds.rs:138-187`.
- Add unit tests in `session/host/tests/conformance/tests/notes.rs` asserting that `conform()` refuses (a) a host declaring `platform: Some(...)` and (b) a host declaring `refuses: ["open"]` (or `["press"]`) and returning the named refusal. (Keep `hourly_a_declared_platform_claim_is_unchecked_without_a_witness` calling `conform_with(..., None)` directly.)

### Siblings checked

Checked session/web/tests/support/carrier.rs:397-414, session/ios/tests/notes.rs:29-41, session/host/tests/conformance/tests/notes.rs:459-469, replayed.rs:153-166, and session/ios/tests/support/navigation_forms.rs (all check full Report or fail on refusal). Found related gaps in session/ios/tests/support/seeds.rs:131-143,183-187 (ignores report.refused/unreached on Seed::None control) and session/host/tests/conformance/src/inputs.rs:7-145 (returns Vec<Failure> with no refused/unreached reporting).
