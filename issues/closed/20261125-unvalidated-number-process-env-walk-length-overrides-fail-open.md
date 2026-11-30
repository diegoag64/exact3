# Unvalidated Number(process.env...) walk/length overrides fail open to zero generated cases and exit 0

**Status:** Closed
**Systems:** web/tests/routes/model, web/tests/controls/model
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Validated EXACT_ROUTE_MODEL_LENGTH, EXACT_ROUTE_DELIVERY_COUNT, EXACT_CONTROL_MODEL_WALKS, and EXACT_CONTROL_WALKS up front in all five model runners, throwing a RangeError on empty, non-integer, or out-of-range values.
**Severity:** P3
**Related:** LLP 1184 (Fail-open defaults)

Verification: verified by running.

At `ae43d6e8`, four model-checking runners parse numeric override environment variables with unvalidated `Number(process.env...)`:

1. `web/tests/routes/model/check.mjs:195`: `const length = Number(process.env.EXACT_ROUTE_MODEL_LENGTH ?? (blocking ? 3 : 4));` — gates `prefix.length < length` (line 223), skips the `length >= 2` coverage assertion (line 229), leaves `0 < 0.9 * 0` false (line 232), and under `--blocking` skips the round-trip loop (line 380).
2. `web/tests/routes/model/emitted.mjs:1206`: `const length = Number(process.env.EXACT_ROUTE_MODEL_LENGTH ?? 2);` — gates `compareOwnerWords` (line 780), `if (length >= 3)` `compareTrips` (line 1209), and the emitted word walk `prefix.length < length` (line 1228).
3. `web/tests/controls/model/check.mjs:149`: `const WALKS = Number(process.env.EXACT_CONTROL_MODEL_WALKS ?? 20000);` — gates `for (let seed = 0; seed < WALKS; seed++)` (line 151).
4. `web/tests/controls/model/emitted.mjs:410`: `Array.from({ length: Number(process.env.EXACT_CONTROL_WALKS ?? 4) }, (_, seed) => pageWalk(seed))` — produces `[]` (0 browser walks), and the ratchet at lines 461–462 checks only `driven` pairs.

### Trigger
Pass an empty string (`""`, which `??` does not replace and `Number("")` coerces to `0`), non-numeric text (`NaN`), `0`, or a negative number in the environment variable:
- `EXACT_ROUTE_MODEL_LENGTH="" bun web/tests/routes/model/check.mjs --blocking` (or `=abc`)
- `EXACT_ROUTE_MODEL_LENGTH=abc bun web/tests/routes/model/emitted.mjs --compare <dir>` (or `=""`)
- `EXACT_CONTROL_MODEL_WALKS="" bun web/tests/controls/model/check.mjs` (or `=abc`)
- `EXACT_CONTROL_WALKS=invalid bun web/tests/controls/model/emitted.mjs` (or `=""`)

### Actual vs. Expected
- **Actual:** All generated word/walk loops execute zero iterations and the runners exit `0` (note: in `web/tests/routes/model/check.mjs` without `--blocking`, all word walks still run 0 words, though line 409 fails `round trips` because `0 >= 0`; under `--blocking` it exits `0` with `words: 0, failures: 0`).
- **Expected:** Each runner should validate that the parsed override is a safe positive integer (or meets the runner's minimum bound) and throw/exit non-zero on empty, `NaN`, non-integer, or out-of-range values. This is established by `rules/RULES.md` P13 ("Check before acting, fail loudly. ... No default body, flag default or exit status hides a failure") and by sibling runners in `web/tests/` that explicitly assert integer and bound validity.

### Verification & Siblings Checked
Verified by running at `ae43d6e8`:
- `EXACT_ROUTE_MODEL_LENGTH="" bun web/tests/routes/model/check.mjs --blocking` and `EXACT_ROUTE_MODEL_LENGTH=abc bun web/tests/routes/model/check.mjs --blocking` both printed `"words":0,...,"failures":0` and exited `0`.
- `EXACT_CONTROL_MODEL_WALKS="" bun web/tests/controls/model/check.mjs` and `EXACT_CONTROL_MODEL_WALKS=abc bun web/tests/controls/model/check.mjs` both printed `"walks":0,...,"failures":0` and exited `0`.
- `web/tests/routes/model/emitted.mjs` and `web/tests/controls/model/emitted.mjs` were verified by reading at `ae43d6e8`.

Siblings checked:
- `web/tests/routes/model/delivery.mjs:328`: **same defect** — parses `EXACT_ROUTE_MODEL_LENGTH` with unvalidated `Number(...)` right above lines 329–330 where `EXACT_ROUTE_DELIVERY_COUNT` *is* validated (`assert.ok(Number.isInteger(count) && count >= 24)`). Invalid/empty `EXACT_ROUTE_MODEL_LENGTH` silently causes `length >= 3` to be `false`, downgrading `count` from 2000 to 24 and skipping the `length >= 3` page-script walks (line 341).
- `store/web-host/tests/browser.test.mjs:460,515` (`EXACT_STORE_OWNER_CLOCK`, `EXACT_STORE_OWNER_SEED`) and `store/web-host/tests/owner-explorer.test.mjs:273` (`EXACT_STORE_OWNER_SEED`): **same unvalidated `Number(process.env...)` pattern**.
- Clean siblings validating env overrides: `web/tests/routes/model/delivery.mjs:329-330`, `web/tests/routed-turn-differential-browser.test.mjs:25-26`, `web/tests/control-differential-browser.test.mjs:385-386`, and `web/tests/paint-preparation.mjs:306-307,318-322`.

### Suggested Fix & Regression Test
- Parse overrides via a small helper (or inline assertion) that rejects empty strings and requires `Number.isSafeInteger(value)` within the runner's minimum bound (e.g., `>= 1` or `>= 2` for `EXACT_ROUTE_MODEL_LENGTH`, `>= 1` for `EXACT_CONTROL_MODEL_WALKS` / `EXACT_CONTROL_WALKS`, and the same check in `delivery.mjs:328`), throwing immediately on invalid input.
- Add a fast test invoking each model runner with `""`, `"abc"`, `"0"`, and `"-1"` and asserting a non-zero exit code.

### Siblings checked

Checked all Number(process.env.*) sites in exact3. Clean validated siblings: web/tests/routes/model/delivery.mjs:329-330 (count), web/tests/routed-turn-differential-browser.test.mjs:25-26, web/tests/control-differential-browser.test.mjs:385-386, web/tests/paint-preparation.mjs:306-307,318-322. Found additional unvalidated siblings: web/tests/routes/model/delivery.mjs:328 (EXACT_ROUTE_MODEL_LENGTH), store/web-host/tests/browser.test.mjs:460,515, and store/web-host/tests/owner-explorer.test.mjs:273.
