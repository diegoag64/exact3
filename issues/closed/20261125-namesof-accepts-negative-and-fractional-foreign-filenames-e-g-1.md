# namesOf accepts negative and fractional foreign filenames (e.g. "-1", "0.5", "p0.5"), bypassing NotAByteStore validation and inflating directory entry counts

**Status:** Closed
**Systems:** store/web-host (OPFS file layer)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Required `index >>> 0 === index` in `namesOf` (`store/web-host/file-layer.mjs`) so negative, fractional, and non-finite foreign filenames are refused as `NotAByteStore`.
**Severity:** P3
**Related:** LLP 1184 (Fail-open defaults)

Verification: verified by running.

At `9166f412`, `namesOf` in `store/web-host/file-layer.mjs:60-68` validates OPFS directory entries using `fixed(index)` (`store/web-host/file-layer.mjs:58`) without checking that `index` is a non-negative integer:

- `store/web-host/file-layer.mjs:58`: `const fixed = index => index < 2 ? String(index) : \`p${index - 2}\`;`
- `store/web-host/file-layer.mjs:63-65`: computes `const index = name[0] === 'p' ? Number(name.slice(1)) + 2 : Number(name);` and rejects only when `file.kind !== 'file' || !(index < 2 + await pool) || fixed(index) !== name`, then inserts `found.set(index, file)`.

### Trigger
Call `open` or `destroy` through the worker (`store/web-host/session.mjs:63-97`) on an OPFS directory containing a foreign file named `"-1"`, `"0.5"`, `"1.5"`, `"-Infinity"`, `"p0.5"`, or `"p11.5"` (either alone or alongside store files). For each of these names, `index < 2 + await pool` (`14`) is `true` and `fixed(index) === name` holds because `fixed` formats any `index < 2` via `String(index)` and any `index >= 2` via `` `p${index - 2}` ``.

### Actual vs. expected
- **Actual:**
  1. A foreign directory holding only `"-1"`, `"0.5"`, `"1.5"`, `"-Infinity"`, `"p0.5"`, or `"p11.5"` bypasses `NotAByteStore` and fails at `store/web-host/file-layer.mjs:146` with `CannotRecover` (`"manifest file 0 is missing"`).
  2. A valid store directory (`0`, `1`, `p0`..`p11`) containing such a foreign file is silently opened or destroyed instead of refused as `NotAByteStore`.
  3. Because accepted foreign names are inserted into `found` (`store/web-host/file-layer.mjs:65`), `found.size` is inflated: a directory missing `p11` but containing `"-1"` has `found.size === 14`, so `store/web-host/file-layer.mjs:152` (`found.size < 2 + pool`) skips the under-lease re-listing; and a directory holding only empty `0` plus `"-1"` hits `found.size > 1` at line 157 and reports `CannotRecover("manifest file 1 is missing")`.
- **Expected:** Per `store/web-host/INTERFACE.md:50` ("The files"), only `0`, `1`, and `p0`..`p11` are valid store filenames; a directory holding any other name must be refused as `NotAByteStore`.

### Verification and siblings
Verified by running a Bun probe importing `fileSystem` from `store/web-host/file-layer.mjs` against a mock OPFS scope:
- Alone (`"-1"`, `"0.5"`, `"1.5"`, `"-Infinity"`, `"p0.5"`, `"p11.5"`): all rejected with `{"kind":"CannotRecover","reason":"manifest file 0 is missing"}`.
- Alongside valid `0`, `1`, `p0`..`p11` (`"-1"`, `"0.5"`, `"p0.5"`, `"-Infinity"`): `load` succeeded (`handles.size === 14, made === 0`).
- Missing `p11` plus `"-1"`: `directory.entries()` was called only once (`listCalls === 1`), skipping the under-lease re-listing at line 152.

Siblings checked: `store/sqlite/src/native.rs:243-299` (checks explicit filename constants and SQLite headers), `store/web/src/` (operates on typed `FileNumber = u32` via `FileLayer`/`FileInventory`), and `store/web-host/tests/calibration-page.mjs:95` (test helper using an explicit array of fixed names). No other numeric filename parser exists in `store/`.

### Suggested fix and regression test
Require `Number.isInteger(index) && index >= 0` in `namesOf` (`store/web-host/file-layer.mjs:64`):
```js
if (file.kind !== 'file' || !Number.isInteger(index) || index < 0 || !(index < 2 + await pool) || fixed(index) !== name) refuse('NotAByteStore');
```
Add regression cases in `store/web-host/tests/browser-cases.mjs` (`rejections`, around line 492) verifying that `open` and `destroy` refuse directories containing `"-1"`, `"0.5"`, `"1.5"`, `"-Infinity"`, and `"p0.5"` (both alone and alongside a valid store) with `{kind: 'NotAByteStore'}`.

### Siblings checked

store/sqlite/src/native.rs, store/web/src/, store/web-host/tests/calibration-page.mjs
