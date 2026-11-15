# exact-engine-interim

This interim implements `exact-engine-api::Engine` over the copied runner. The shell
retires it when it passes `apps/notes/slice.toml` (LLP 1177 §5).

A presenter starts with `engine/api/src/lib.rs`, then `tests/host.rs` and the host steps
in `apps/notes/slice.toml`. Construct with `Interim::from_plan`, a session identity,
`Box<dyn Platform>` and a positive finite `Viewport`. Open a URL, take a revision, present it,
and acknowledge its header. Nothing else can be taken while it is in flight. Changes
coalesce against the acknowledged revision and equal a fresh walk.

`Platform::measure` answers the kernel's synchronous text questions during host calls.
`resize` drains earlier posted input and lays out at the supplied viewport and font.
`Shown` preserves its wrapper as the turn's cause and resolves through
`exact_scene::Snapshot::resolve` against the last taken revision.

`Interim::new` compiles source and supplies `DEFAULT_VIEWPORT` and the kernel's test
measurer through the host interface. Source construction and token editing live in
`src/build.rs`; only `new` installs the edit function pointer. `from_plan` decodes bytes
and installs no source map or editor. `Site` and `SetToken` return `AppRefused`, and
`Sources` returns no files. The compiler is absent from a linked plan-only consumer.

Turns carry writes with assignment ranges when a source map exists, released work,
cancellations and the URL. The copied runner evaluates eagerly and keeps no account of
reads; the slice records that observation as awaited. No other slice step is awaited.

Acceptance: `cargo test -p exact-engine-interim -p exact-engine-slice`.
The retained seeds in `tests/notes_slice.rs` mutate the same acceptance path.
