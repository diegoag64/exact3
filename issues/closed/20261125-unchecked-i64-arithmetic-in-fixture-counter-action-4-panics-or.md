# Unchecked i64 arithmetic in Fixture::Counter action 4 panics or wraps after 20 steps

**Status:** Closed
**Systems:** exact-model Counter fixture and exact-explore CLI/random explorer
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Replaced unchecked `i64` arithmetic in `(Fixture::Counter, 3)` and `(Fixture::Counter, 4)` with `checked_add` and `checked_mul` returning `Err(Verdict::AppRefused)` on overflow, with unit tests covering both overflow paths.
**Severity:** P2
**Related:** LLP 1184 (Numeric narrowing, Unicode slicing and escaping)

Verification: verified by running.

At `9166f412`, `Fixture::propose` (`model/src/fixtures.rs:118-123`) performs unchecked `i64` arithmetic in two `Fixture::Counter` arms: `(Self::Counter, 3)` computes `value + 1` at line 120, and `(Self::Counter, 4)` computes `reads.get(0) * 10 + 2` at line 123.

**Trigger:**
- Action `4`: Run `exact-explore replay <file>` (`explore/src/main.rs:86-91`) on a valid `exact-schedule 2 0 0` schedule for `Fixture::Counter` containing setup (`create 0 Visit 1`, `create 1 Component 2`, `create 2 Argument 3`) followed by 20 repetitions of `call post 3 4` and `drain` (or hit 20 drains of action `4` during `exact-explore model --steps N`, where `explore/src/search.rs:977-985` places actions `3` and `4` in `Fixture::Counter`'s random alphabet).
- Action `3`: Run `exact-explore replay <file>` on a valid `exact-schedule 2 0 0` schedule using `restore-from` with a checkpoint setting `state[0] = 9223372036854775807` (`i64::MAX`), followed by `restore`, setup, `call post 3 3`, and `drain`.

**Actual vs. expected:**
- Actual: After 19 executions of action `4`, `state[0]` is `2_222_222_222_222_222_222_i64`; on the 20th execution, `reads.get(0) * 10 + 2` overflows `i64::MAX` (`9_223_372_036_854_775_807`). Likewise, action `3` with `state[0] == i64::MAX` overflows on `value + 1`. Debug builds panic with arithmetic overflow (aborting with exit code 101), and release builds silently wrap around to negative values.
- Expected: Every other arithmetic operation in `Fixture::propose` (`model/src/fixtures.rs:115, 153, 167, 187, 192, 197-205`, including `Self::Subscription`'s identical decimal-append formula `checked_mul(10).and_then(|v| v.checked_add(...))`) uses checked arithmetic and returns `Err(Verdict::AppRefused)` on overflow, consistent with `rules/RULES.md` P13 (fail loudly with a structured refusal rather than panicking or silently wrapping).

**Verification and siblings:** Verified by running a standalone Rust probe compiled against the workspace's prebuilt `exact_model` and `exact_explore` libraries:
- After 19 steps of action `4`, `state[0]` reached `2222222222222222222`.
- Replaying a valid 20-step `exact-schedule 2 0 0` schedule via `exact_explore::replay` panicked at `model/src/fixtures.rs:123:62: attempt to multiply with overflow` (exit 101).
- Replaying a valid `restore-from` schedule with `state[0] = i64::MAX` and action `3` panicked at `model/src/fixtures.rs:120:44: attempt to add with overflow` (exit 101).

Siblings checked: All other arithmetic arms in `model/src/fixtures.rs` (`lines 115, 153, 167, 187, 192, 197-205`) already use `checked_add`/`checked_mul` with `.ok_or(Verdict::AppRefused)?`. `explore-runner/apps/counter.contract:19-26` and `explore-runner/apps/subscription.contract:29, 39` use Contract floating-point numbers rather than `i64` so they do not panic on integer overflow. `model/src/checkpoint.rs:222` guards `session == u64::MAX` on restore.

**Fix and regression test:** Replace `value + 1` at `model/src/fixtures.rs:120` with `value.checked_add(1).ok_or(Verdict::AppRefused)?`, and replace `reads.get(0) * 10 + 2` at `model/src/fixtures.rs:123` with `reads.get(0).checked_mul(10).and_then(|v| v.checked_add(2)).ok_or(Verdict::AppRefused)?`. Add unit tests in `model/src/tests.rs` asserting that the 20th execution of `(Fixture::Counter, 4)` and `(Fixture::Counter, 3)` at `i64::MAX` both return `Verdict::AppRefused` and leave `state[0]` unchanged without panicking.

### Siblings checked

model/src/fixtures.rs:113-116, 151-154, 165-168, 185-206 (all other Fixture::propose arithmetic arms), explore-runner/apps/counter.contract:19-26, explore-runner/apps/subscription.contract:29, 39, model/src/checkpoint.rs:222
