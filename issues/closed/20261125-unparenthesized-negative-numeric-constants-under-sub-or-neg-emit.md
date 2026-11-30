# Unparenthesized negative numeric constants under Sub or Neg emit invalid JavaScript (x--1) / (--1) SyntaxError

**Status:** Closed
**Systems:** exact-static-web (expr, lowering)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Parenthesized sign-negative finite numeric literals (including -0.0) in both expr.rs and lowering.rs so subtraction and negation emit valid JavaScript.
**Severity:** P2
**Related:** LLP 1184 (Numeric narrowing, Unicode slicing and escaping)

Verification: verified by running.

### Location
At `9166f412`:
- `web/src/expr.rs:51` (`O::Sub => Lowered("({0}-{1})")`), `web/src/expr.rs:55` (`O::Neg => Lowered("(-{0})")`), `web/src/expr.rs:491` (`literal`), `web/src/expr.rs:773`, `web/src/expr.rs:1069-1070`, `web/src/expr.rs:1266-1270`
- Latent sibling: `web/src/lowering.rs:41`, `web/src/lowering.rs:46`, `web/src/lowering.rs:48`, `web/src/lowering.rs:81-87`

### Trigger
Any live expression lowered by `web/src/expr.rs` that subtracts or negates a constant-folded negative numeric value (or a negative `Opcode::Number` literal), for example:
- `it.n - "abc".indexOf("z")`
- `-"abc".indexOf("z")`
- `it.n - cos(3)`

`web/src/expr.rs:1266-1270` constant-folds stdlib calls with constant arguments through `exact_runner::stdlib::call` -> `known(...)` -> `literal(...)`. Because `literal` (`web/src/expr.rs:491`) emits `n.to_string()` (`"-1"`, `"-0.9899924966004454"`, or `"-0"` for `-0.0`) with no parentheses, `print` (`web/src/expr.rs:1070`) substitutes it directly into `({0}-{1})` or `(-{0})`.

### Actual vs. Expected
- **Actual:** `expr.rs` emits `(v[0]--1)`, `(--1)`, and `(v[0]--0.9899924966004454)`. JavaScript lexes `--` as the decrement operator, throwing a fatal parse-time `SyntaxError` that prevents the entire page `<script>` from running.
- **Expected:** Under ECMAScript lexical rules and exact3's expression lowering contract (`web/src/expr_tests.rs:1-13`), every lowered expression must emit syntactically valid JavaScript matching the runner's result, e.g. `(v[0]-(-1))` and `(-(-1))`.

### Verification and Siblings Checked
- **Verified by running:** Built two release apps via `exact_static_web` containing `it.n - "abc".indexOf("z")`, `-"abc".indexOf("z")`, and `it.n - cos(3)`, extracted the emitted `<script>` from `index.html`, and parsed it with `new Function(script)` in Bun:
  - Emitted `String((v[0]--1))` and `String((--1))` -> `SyntaxError: Unexpected number '1'. Expected ')' to end a compound expression.`
  - Emitted `String((v[0]--0.9899924966004454))` -> `SyntaxError: Unexpected number '0.9899924966004454'. Expected ')' to end a compound expression.`
- **Siblings checked:**
  - `web/src/lowering.rs:41, 46, 48` has the exact same unparenthesized pattern (`Self::Number(n) => n.to_string()`, `(-{})`, `({}{}{})`). Verified by running an `active.rs` build that current Contract expression syntax parses `-1` inside expressions/props as `Unary(Neg, Number(1))` (emitting `(s0-(-1))`), so `lowering.rs` is latent unless a plan carries a negative `Opcode::Number` (e.g. from compiler folding or constructed plans), and should be fixed together with `expr.rs`.
  - `web/src/expr.rs:50` (`O::Add => "({0}+{1})"`) is unaffected because `f64::to_string` never produces a leading `+`. `web/src/sources.rs:846` and `web/src/viewport_topology.rs` do not interpolate numeric literals adjacent to `-`.

### Suggested Fix and Regression Test
- Parenthesize any sign-negative `f64` (including `-0.0`, checked via `n.is_sign_negative()`) in `web/src/expr.rs:491` (`if n.is_sign_negative() { format!("({n})") } else { n.to_string() }`) and in `web/src/lowering.rs:41`.
- Add cases to `web/src/expr_tests.rs` for `r.n - "abc".indexOf("z")`, `-"abc".indexOf("z")`, and `r.n - cos(3)` (plus a unit test in `lowering.rs` with negative `Opcode::Number` under `Sub` and `Neg`, including `-0.0`).

### Siblings checked

Checked web/src/lowering.rs:41,46,48 (same unparenthesized formatting, latent for negative Opcode::Number), web/src/expr.rs:50 (Add, safe since f64::to_string never starts with '+'), web/src/sources.rs:846, and web/src/viewport_topology.rs.
