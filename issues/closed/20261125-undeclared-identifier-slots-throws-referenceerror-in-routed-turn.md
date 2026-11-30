# Undeclared identifier `slots` throws ReferenceError in routed-turn-differential diagnosis()

**Status:** Closed
**Systems:** web/tests/routed-turn-differential
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Replaced the undeclared slots.includes('own') check in diagnosis() with an explicit comparison of answer.state?.own and actual.state?.own, exported diagnosis(), and added a unit regression test.
**Severity:** P2
**Related:** LLP 1184 (Vacuous or bypassed tests)

Verification: verified by running.

At `ae43d6e8`, `web/tests/routed-turn-differential/run.mjs:255` evaluates `!slots.includes('own')` inside `diagnosis(trace, answers)`:

```js
} else if (cause === 'router visit parameters'
    || cause === 'visit bindings' && wrongParameters && !slots.includes('own') && actual.url === answer.url) {
  reason = 'cold stack binds wrong visit parameters';
}
```

The identifier `slots` is never declared, imported, or passed as a parameter anywhere in `diagnosis()` (`run.mjs:236-263`) or in `web/tests/routed-turn-differential/run.mjs` (the earlier `const slots = Object.keys(answer.state).filter(...)` binding was deleted when reload-loss tracking was removed, leaving this reference behind).

### Trigger
Run `web/tests/routed-turn-differential-browser.test.mjs:21-35` -> `run()` (`web/tests/routed-turn-differential/run.mjs:309`) when any browser checkpoint disagrees with the runner on `'visit bindings'` (`visit-label` or `state-own` in `web/tests/routed-turn-differential/compare.mjs:18,23-33,66`, or `'cold rebuild / visit bindings'` in `compare.mjs:107-109`) at a step where `patternAtTop` is `false` and `wrongParameters` is `true` (e.g., a regression where a visit renders the wrong route parameter in `visit-label` while its URL has no literal `:id` marker). `run.mjs:359-360` invokes `diagnoses.get(traceKey(row))[row.step](row)` on every disagreement row.

### Actual vs. Expected
- **Actual:** `run()` throws an uncaught `ReferenceError: slots is not defined` at `run.mjs:255` (called from line 360), crashing before `audit()` (`run.mjs:370`) and before writing the markdown and JSON diagnostic reports (`run.mjs:403-413`).
- **Expected:** `diagnosis()` should check whether the visit's `own` state slot differs between `answer.state` and `actual.state` (e.g. `answer.state?.own === actual.state?.own`), classify non-`own` parameter-induced `'visit bindings'` mismatches as `'cold stack binds wrong visit parameters'`, complete the ledger audit, and emit the diagnostic reports as designed (`run.mjs:236-263, 359-370, 403-413`).

### Verification & Siblings Checked
Verified by running at `ae43d6e8`: executed `diagnosis()` extracted directly from `web/tests/routed-turn-differential/run.mjs` against a `'visit bindings'` row with `wrongParameters === true`, `patternAtTop === false`, and matching `actual.url === answer.url`; it threw `ReferenceError: slots is not defined`.

Siblings checked:
- `web/tests/routed-turn-differential/compare.mjs`: no undeclared identifiers.
- `web/tests/control-differential/compare.mjs`, `web/tests/control-differential-browser.test.mjs`, `web/tests/reply-differential-browser.test.mjs`, `web/tests/support/differential.mjs`: none define a `diagnosis()` mapper or reference an undeclared `slots` variable.

### Suggested Fix & Regression Test
- In `web/tests/routed-turn-differential/run.mjs:240-256`, compute the changed-`own` condition from `answer.state` and `actual.state` (e.g., `const ownChanged = answer.state?.own !== actual.state?.own;` and replace `!slots.includes('own')` with `!ownChanged`).
- Export `diagnosis` and add a unit test in `web/tests/routed-turn-differential-browser.test.mjs` passing a `'visit bindings'` row with `wrongParameters === true` and `actual.url === answer.url`, asserting classification to `'cold stack binds wrong visit parameters'` when `own` matches and preservation of `'visit bindings'` when `own` differs.

### Siblings checked

Checked web/tests/routed-turn-differential/compare.mjs, web/tests/control-differential/compare.mjs, web/tests/control-differential-browser.test.mjs, web/tests/reply-differential-browser.test.mjs, and web/tests/support/differential.mjs; none have a diagnosis() mapper or undeclared slots reference.
