# Non-transactional Record decoder omits object-type and own-property checks; transactional field() uses prototype-traversing 'in'

**Status:** Closed
**Systems:** exact-static-web (sources, resource, mutation)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Added plain-object and Object.hasOwn validation across non-transactional release, development, zero-field, and transactional Record decoders, replacing the prototype-traversing `in` operator in mutation.js field().
**Severity:** P2
**Related:** LLP 1184 (Trust boundaries)

Verification: verified by running.

### Location
At `9166f412`:
- `web/src/sources.rs:30-52` (`extended`)
- `web/src/sources.rs:98-129` (`decode` for `Form::Record`)
- `web/src/sources.rs:150` (`$record` helper for comparison)
- `web/src/resource.rs:1282`, `web/src/resource.rs:1304`, `web/src/resource.rs:1359`
- `web/src/mutation.js:9` (`field` helper)

### Trigger
1. **Non-transactional `Form::Record` decoder (affects both release and development builds):** An ordinary read-only `resource` returning a `Record` or `List<Record>` with only `string`/`number` fields (no `bool`/`Option`, no mutations/routes/timers/controls/request headers/pointers, so `extended(plan) == false` and `transactional(plan) == false`):
   - `shape Span` with `length: number`, when the server responds with a JSON array `[1, 2, 3]` or JSON string `"error"`.
   - A zero-field `shape Empty`, when the server responds with `null`, a primitive, or an array (also affects transactional non-extended `List<Empty>`).
   Note that `web/src/sources.rs:113` checks only `transactional(plan)` (not `development`), so even `--dev` builds emit `[scalar(v["length"],'number')]` rather than calling `field(...)`.
2. **Transactional non-extended `field()` (`web/src/mutation.js:9`):** A transactional page with `extended(plan) == false` (e.g., a routed page with a `List<Record>` resource of `string`/`number` fields) where a record declares a field named after an `Object.prototype` property such as `toString: string` or `__proto__: Empty`, and the server returns `[{}]`.

### Actual vs. Expected
- **Actual:**
  1. For `shape Span { length: number }`, `sources::decode` emits `decode:v=>[scalar(v["length"],'number')]` with no object-type or own-property check; `[1, 2, 3]` silently decodes to `[3]` and `"error"` silently decodes to `[5]` instead of failing with a shape error. For zero-field `shape Empty`, `sources::decode` emits `decode:v=>[]` (and `array(v).map(v=>[])` for transactional `Empty[]`), silently accepting `null`, primitives, and arrays.
  2. In `web/src/mutation.js:9`, `if(!(name in value))` traverses the prototype chain:
     - For `shape Item { toString: string }` on `[{}]`, it skips the missing-field error and passes `Object.prototype.toString` into `scalar`, reporting `field \`toString\`: expected string, got function` instead of `field \`toString\` is missing` (surfaced to the app via `failure(res).message` at `web/src/mutation.js:23`).
     - For `shape Wrap { __proto__: Empty }` on `[{}]`, `decode` silently succeeds and returns `[[[]]]` because `'__proto__' in {}` is `true` and `({}).__proto__` is `Object.prototype`.
- **Expected:** Matching `$record` (`web/src/sources.rs:150`), the shared Rust JSON shape decoder (`js/value/src/lib.rs:191-223`), and `rules/RULES.md` P11/P13, every JSON `Record` decoder must verify that the value is a non-null non-array object (even for zero-field records) and verify field presence with `Object.hasOwn(value, name)`.

### Verification and Siblings Checked
- **Verified by running:** Built release and development publications with `exact_static_web` and executed the emitted `decode` expressions in Bun:
  - `shape Span { length: number }`: both release and development emitted `[scalar(v["length"],'number')]`; executing on `[1, 2, 3]` returned `[3]` and on `"error"` returned `[5]`.
  - `shape Empty`: release, development, and transactional `Empty[]` emitted `[]` / `array(v).map(v=>[])`.
  - Routed `List<Item>` (`toString: string`): emitted `array(v).map(v=>[field(v,"toString",v=>scalar(v,'string'))])`; executing on `[{}]` threw `field \`toString\`: expected string, got function`.
  - Routed `List<Wrap>` (`__proto__: Empty`): emitted `array(v).map(v=>[field(v,"__proto__",v=>[])])`; executing on `[{}]` returned `[[[]]]`.
- **Siblings checked:**
  - `web/src/sources.rs:150` (`$record` and `$pointer` on the `extended(plan)` path) properly validate plain non-array objects and use `Object.hasOwn`.
  - `web/src/mutation.js:7-8` (`scalar`, `array`) validate primitive/array types directly; `web/src/resource.rs:1304` emits `scalar`/`array` with no record helper at all.

### Suggested Fix and Regression Test
- Validate plain non-array objects and `Object.hasOwn` in all `Form::Record` decode paths (e.g., emit a small `record(v, fields)` helper or reuse `$record`'s checks for non-extended release and transactional builds, including zero-field records).
- Replace `if(!(name in value))` in `web/src/mutation.js:9` with `if(!Object.hasOwn(value,name))` (or unify on `$record`).
- Add tests covering: (a) a non-transactional `Record` with a `length: number` field rejecting `[1, 2, 3]` and `"error"` in both release and dev builds, (b) a zero-field `Record` rejecting `null`/`[]`/`"x"`, and (c) a transactional non-extended `List<Record>` with `toString: string` / `__proto__` rejecting `{}` with `field \`...\` is missing`.

### Siblings checked

Checked web/src/sources.rs:150 ($record and $pointer on the extended(plan) path, which properly check plain non-array objects and Object.hasOwn), web/src/mutation.js:7-9 (scalar, array, field), web/src/sources.rs:98-129 (found that zero-field Record also bypasses object validation in transactional non-extended mode, and non-transactional dev builds also bypass field()), and js/value/src/lib.rs:191-223 (Rust reference decoder).
