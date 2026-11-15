# Recorded semantic gate

`cargo run -p contract-difftest -- gate` runs the twelve programs selected
in `difftest/src/gate.rs`, including every scripted variant (sixteen cases).
It compares fresh compiler/runner observations with the Lean observations
in `expectations.json`, using the differential harness's unchanged comparison
and expectation checks. Every case must agree; unsupported cases also fail.
Lake and Lean are not invoked by this command.

The recording includes a SHA-256 digest of the Lean sources and configuration,
the harness sources, and the selected programs and their property sidecars.
Each case also records the digest of its generated Lean program, oracle and
event replay. Missing, changed or malformed inputs refuse with a refresh
command. A runner or compiler change is always exercised afresh.
`expectations.sha256` covers every byte of `expectations.json`, including the
Lean observations. The gate checks it before preparing any replay.

The hourly lane re-derives the recording with:

```
cargo run -p contract-difftest -- gate --record
```

This requires the pinned Lean installation, bypasses the observation cache,
checks runner agreement and authored expectations, then requires byte-for-byte
equality with the committed recording. It never rewrites either file.

For an intentional corpus or semantics change, explicitly regenerate with:

```
cargo run -p contract-difftest -- gate --refresh
```

This performs the same uncached Lean derivation and agreement checks before
writing the recording and its digest. Review and commit both files with the
input change that requires them; do not edit generated observations.
Neither a digest nor a passing recorded run replaces the hourly re-derivation.
