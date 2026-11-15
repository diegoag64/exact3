# Single-source trial

This isolated workspace measures LLP 1177.009. It does not join the repository's
Cargo workspace. Run every command here, after installing the repository's Rust
pin, Bun 1.4.2 and the Lean version in `semantics/lean-toolchain`.

```sh
bun install --frozen-lockfile
bun run.mjs
```

The command generates every target, checks all nine implementations against the
copied Lean semantics, runs the source and reachability tests, measures bytes,
generation and compilation, runs the benchmarks, injects the same Back defect
into each source, and checks formatting and Clippy. All build products and raw
receipts stay in this workspace's `target/`. No command changes the copied
executors, the semantics, or the root workspace. The results block in
LLP 1177.009 is rendered from the receipts by `bun report.mjs`.

Individual commands:

```sh
bun compiler.mjs
bun check.mjs
bun test compiler.test.mjs boundaries.test.mjs
bun measure.mjs
bun bench.mjs
bun faults.mjs
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
bun report.mjs
```

A is `sources/table.json`: a closed expression table, with earlier-row
references, function parameters, guards and outputs. B is ordinary, executable
Rust in `sources/rules.rs`. C is executable Lean in `sources/rules.lean`; the
wrapper imports the value substrate and opens its namespace. Each source is
independent. Edit that source rather than generated files. All three lower to
the same expression representation and use the same target printers, primitive
substrate and reachability pass. This deliberately holds optimization equal.

The Rust subset admits functions taking and returning `V`, integer-valued number
literals, strings, booleans, immutable `let`, `if truth(...)`, pure calls, owned
clones, list construction and passing named functions to `fold`. Lean admits the
corresponding total definitions, applications, lists, `let` and `if`. Recursion,
macros other than list construction, traits, dependent types, I/O, mutable
bindings and unknown calls are refused. The table has exactly those operations.
List folding uses each target's ordinary structural list operation.

The substrate implements primitive value operations separately in Rust,
JavaScript and Lean. Floating-point operations, UTF-16 length and list operations
are explicit extraction boundaries. Lean uses the copied exact binary64 model.
These primitives are a trusted translation boundary checked by the differential
corpus; the experiment does not prove either translator correct. Generated
functions are total Lean definitions, with decidable equality on their value
type. The three small lemmas use only Lean's own `propext` axiom.

The router input contains resolved destinations, chains and roots. Resolution,
canonicalization and pattern matching belong to the supplied boundary and are
not compared as generated rules. The fixture has two tabs, a three-level chain,
fragments, a query and an unmatched URL. The six verbs preserve visit IDs and
fragments according to the copied Lean router. Refusals are observed as their
unchanged router value, as in that model's plan boundary; journal text is not
compared.

The resource input is the synchronous settlement projection: previous value,
previous arguments or absence, idle flag, new gate, arguments, refresh and an
oracle answer. The native adapter establishes the previous answer on a real
runner, closes its gate when necessary, and performs one action. The JavaScript
adapter executes the copied `res` body with synchronous memo, owner, overlay and
inspection substitutes. Those substitutes are explicit in `oracle-js.mjs`.
The copied Lean model has no asynchronous resource state machine. Delayed,
failed, reordered and cancelled completions therefore remain **unqualified**;
they are not counted as agreement. The research document is a partial reading,
not a selection of M1's source form.

Numbers cross the harness as decimal binary64 bits. Comparison canonicalizes
NaNs and preserves the sign of zero, following the semantics' observation
boundary. Strings preserve their Unicode scalar sequence, including supplementary
characters represented by surrogate pairs in JavaScript. Lone surrogates lie
outside Rust strings and are rejected by the copied JS shape boundary.

The copied code is read from this checkout. Its recorded reference is exact2
`9d95ed765`: `route/src/router.rs`, `runner/src/stdlib.rs`,
`runner/src/vm/list_call.rs`, `runner/src/runner/`, `host/web-js/router.js`,
`host/web-js/roster.js`, `host/web-js/budget.js`, `host/web-js/format.js`,
`host/web-js/resources.js`, and `semantics/Contract/`. No copied source is kept
in the trial's tracked tree. Generated oracle slices are selected by parsed
JavaScript declarations; dependency changes cause a missing-binding failure
rather than silently supplying a default implementation.
