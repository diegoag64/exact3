# Rust app data for static publication

The publisher runs `exact-web-bake plan APP PACKAGE` and writes the compiled
plan's bytes to standard input. After acceptance the part writes its Wasm
digest as a JSON string on one line, then the specialised plan's bytes.
A refusal is one JSON line, with `id`, `detail` and optionally `source`, and
an unsuccessful exit. The publisher uses the returned plan after the part exits.

The evaluator checks one plan Value per reply against the selected source's
type. Argument and reply encodings are bounded at 16 MiB. A development
evaluator with `EXACT_WEB_BAKE_TRACE=1` records work counts, timings and tuple
sizes on standard error. The publisher treats standard output as the
operation's result.
