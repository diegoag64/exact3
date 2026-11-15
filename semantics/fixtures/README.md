# Module observation fixtures

These local packages declare the module behaviour used by the differential
harness. Install them with `bun install --frozen-lockfile` in `semantics/`.
Each package exports its own `exact.json`, using the compiler's package
resolution rather than relying on standard modules.

- `@fixture/location` has a prompt status and a permission-gated read that
  remains unanswered. The corpus checks a boot answer held as a host fact,
  a module source kept distinct from an app source, and an unanswered read
  kept out of the facts.
- `@fixture/motion` has a sampled, polled source. The observation test grants
  its read and advances the clock, checking that movement is classified as
  outside the synchronous semantics.

The declarations contain only the fields these cases need. They use the
runner's generic substitutes and provide no platform implementation.
