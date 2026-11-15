# exact-engine-interim

This interim implements `exact-engine-api::Engine` over the copied runner. The shell
retires it when it passes `apps/notes/slice.toml` (LLP 1177 §5).

A presenter starts with `engine/api/src/lib.rs`, then `tests/host.rs` and the host steps
in `apps/notes/slice.toml`. Construct with `Interim::from_plan`, a session identity,
`Box<dyn Platform>` and a positive finite `Viewport`. Open a URL, take a revision, present it,
and acknowledge its header. Nothing else can be taken while it is in flight. Changes
coalesce against the acknowledged revision and equal a fresh walk.

`Platform::measure` answers the kernel's synchronous text questions during host calls.
Its width is the widest allowed line: infinity is unwrapped and zero is the narrowest
wrapping, at every word boundary.
`resize` drains earlier posted input and lays out at the supplied viewport and font.
Layout collects requests, cancellations and route changes through the same path as a turn,
including layout during `take_revision`.
`Shown` preserves its wrapper as the turn's cause and resolves through
`exact_scene::Snapshot::resolve` against both the last taken revision and a fresh projection
of the current kernel. Removed, rebound, covered, plain and disabled targets are dropped.

`Reply::Failed` carries `kind: FailureKind` beside its message. The closed kinds are
`Network`, `Timeout`, `Refused`, `Status` and `Decode`. The first three map to the copied
runner's corresponding transport failures. Status and decode faults map to its general
`error` classification, as its declared-source parser does for those faults. The loader
preserves a transport's kind; its body ceiling and teardown produce `Refused`.

`Interim::new` compiles source and supplies `DEFAULT_VIEWPORT` and the kernel's test
measurer through the host interface. Source construction and token editing live in
`src/build.rs`; only `new` installs the edit function pointer. `from_plan` decodes bytes
and installs no source map or editor. `Site` and `SetToken` return `AppRefused`, and
`Sources` returns no files. The compiler is absent from a linked plan-only consumer.

Turns carry writes with assignment ranges when a source map exists, released work,
cancellations and the URL. The copied runner evaluates eagerly and keeps no account of
reads; the slice records that observation as awaited. No other slice step is awaited.

Acceptance: `cargo test -p exact-engine-interim -p exact-engine-slice`.
The retained seeds in `tests/notes_slice.rs`, `tests/regressions.rs` and
`tests/measurement.rs` mutate the same acceptance paths. The latter compares frames on
both notes screens and a shrinking flex row with the kernel using the same word metrics.
